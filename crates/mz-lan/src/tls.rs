//! 直连网关 TLS 身份（自签名证书持久化）与客户端证书指纹固定校验（TOFU，T1.7/T1.8）。

use crate::gateway::{detect_lan_ip, loopback_ip};
use anyhow::{bail, Context, Result};
use rcgen::{generate_simple_self_signed, CertifiedKey};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as RustlsError, SignatureScheme};
use rustls_pki_types::pem::PemObject;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const CERT_FILE_NAME: &str = "direct-cert.pem";
pub const KEY_FILE_NAME: &str = "direct-key.pem";

/// 直连网关 TLS 身份：自签名证书 PEM 与 SHA-256 指纹。
#[derive(Clone, Debug)]
pub struct DirectTlsIdentity {
    pub cert_pem: String,
    pub key_pem: String,
    pub cert_der: Vec<u8>,
    /// 证书 DER 的 SHA-256（64 位小写十六进制）。
    pub fingerprint_sha256: String,
}

impl DirectTlsIdentity {
    /// 从目录加载已有证书/私钥；不存在时生成自签名证书并持久化（重启后指纹保持不变）。
    pub fn load_or_generate(dir: &Path, extra_sans: &[String]) -> Result<Self> {
        fs::create_dir_all(dir)
            .with_context(|| format!("创建 TLS 证书目录失败: {}", dir.display()))?;
        let cert_path = dir.join(CERT_FILE_NAME);
        let key_path = dir.join(KEY_FILE_NAME);
        if cert_path.exists() && key_path.exists() {
            let cert_pem = fs::read_to_string(&cert_path)
                .with_context(|| format!("读取证书失败: {}", cert_path.display()))?;
            let key_pem = fs::read_to_string(&key_path)
                .with_context(|| format!("读取私钥失败: {}", key_path.display()))?;
            return Self::from_pem(cert_pem, key_pem);
        }

        let sans = default_subject_alt_names(extra_sans);
        let CertifiedKey { cert, signing_key } =
            generate_simple_self_signed(sans).context("生成自签名 TLS 证书失败")?;
        let cert_pem = cert.pem();
        let key_pem = signing_key.serialize_pem();
        let cert_der = cert.der().to_vec();
        fs::write(&cert_path, &cert_pem)
            .with_context(|| format!("写入证书失败: {}", cert_path.display()))?;
        fs::write(&key_path, &key_pem)
            .with_context(|| format!("写入私钥失败: {}", key_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
        }
        Self::from_parts(cert_pem, key_pem, cert_der)
    }

    pub fn from_pem(cert_pem: String, key_pem: String) -> Result<Self> {
        let cert_der = parse_first_cert_der(&cert_pem)?;
        Self::from_parts(cert_pem, key_pem, cert_der)
    }

    fn from_parts(cert_pem: String, key_pem: String, cert_der: Vec<u8>) -> Result<Self> {
        let fingerprint_sha256 = sha256_hex(&cert_der);
        Ok(Self {
            cert_pem,
            key_pem,
            cert_der,
            fingerprint_sha256,
        })
    }

    /// 构造 rustls 服务端配置（TLS 1.2/1.3，自签名或 ACME 证书链）。
    pub fn server_config(&self) -> Result<Arc<rustls::ServerConfig>> {
        let cert_ders = parse_all_cert_ders(&self.cert_pem)?;
        let certs: Vec<CertificateDer<'static>> =
            cert_ders.into_iter().map(CertificateDer::from).collect();
        let key = parse_private_key(&self.key_pem)?;
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .context("配置 TLS 协议版本失败")?
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .context("构造 TLS 服务端配置失败")?;
        Ok(Arc::new(config))
    }
}

/// 直连证书默认覆盖的本机名称/IP（另加调用方传入的域名或 DDNS 主机名）。
fn default_subject_alt_names(extra_sans: &[String]) -> Vec<String> {
    let mut names = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    if let Some(ip) = detect_lan_ip() {
        names.push(ip.to_string());
    } else {
        names.push(loopback_ip().to_string());
    }
    if let Ok(hostname) = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")) {
        if !hostname.trim().is_empty() {
            names.push(hostname.trim().to_string());
        }
    }
    for san in extra_sans {
        let san = san.trim();
        if !san.is_empty() {
            names.push(san.to_string());
        }
    }
    let mut deduped = Vec::with_capacity(names.len());
    for name in names {
        if !deduped.contains(&name) {
            deduped.push(name);
        }
    }
    deduped
}

fn parse_first_cert_der(cert_pem: &str) -> Result<Vec<u8>> {
    parse_all_cert_ders(cert_pem)?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("证书 PEM 中没有 CERTIFICATE 块"))
}

fn parse_all_cert_ders(cert_pem: &str) -> Result<Vec<Vec<u8>>> {
    let ders: Vec<Vec<u8>> = CertificateDer::pem_slice_iter(cert_pem.as_bytes())
        .map(|cert| cert.map(|cert| cert.to_vec()).context("解析证书 PEM 失败"))
        .collect::<Result<Vec<_>>>()?;
    if ders.is_empty() {
        anyhow::bail!("证书 PEM 中没有 CERTIFICATE 块");
    }
    Ok(ders)
}

fn parse_private_key(key_pem: &str) -> Result<PrivateKeyDer<'static>> {
    PrivateKeyDer::from_pem_slice(key_pem.as_bytes()).context("解析私钥 PEM 失败")
}

/// 计算证书/数据的 SHA-256 十六进制指纹（小写 64 字符）。
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 规范化并校验证书指纹（允许冒号/空格分隔，大小写不敏感）。
pub fn normalize_fingerprint(input: &str) -> Result<String> {
    let cleaned: String = input
        .chars()
        .filter(|c| *c != ':' && !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if cleaned.len() != 64 || !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("证书指纹格式无效（需要 64 位十六进制 SHA-256）: {input}");
    }
    Ok(cleaned)
}

// 复用 webrtc 依赖树已引入的 ring 提供者（不引入 aws-lc-rs）；该函数被 rustls 标记为
// 无后量子算法而弃用，但直连局域网/DDNS 场景下仍可用，且符合当前许可约束。
#[allow(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// 构造只信任指定证书指纹的 TLS 客户端配置（TOFU 固定校验）。
pub fn pinned_client_config(fingerprint: &str) -> Result<Arc<rustls::ClientConfig>> {
    let expected = normalize_fingerprint(fingerprint)?;
    let provider = ring_provider();
    let verifier = Arc::new(PinnedFingerprintVerifier {
        expected,
        algorithms: provider.signature_verification_algorithms,
    });
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .context("配置 TLS 协议版本失败")?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

struct PinnedFingerprintVerifier {
    expected: String,
    algorithms: WebPkiSupportedAlgorithms,
}

impl fmt::Debug for PinnedFingerprintVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedFingerprintVerifier")
            .field("expected", &self.expected)
            .finish()
    }
}

impl ServerCertVerifier for PinnedFingerprintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, RustlsError> {
        let actual = sha256_hex(end_entity.as_ref());
        if actual == self.expected {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(RustlsError::General(format!(
                "证书指纹不匹配: 期望 {}，实际 {}",
                self.expected, actual
            )))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// 默认直连证书目录（Windows 使用 LOCALAPPDATA，其他平台使用 HOME 下隐藏目录）。
pub fn default_cert_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local)
            .join("CatClawRemote")
            .join("direct-tls");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("catclaw-remote")
            .join("direct-tls");
    }
    PathBuf::from(".mz-direct-tls")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_is_persisted_and_fingerprint_is_stable() {
        let dir = std::env::temp_dir().join(format!("mz-direct-tls-test-{}", uuid::Uuid::new_v4()));
        let first =
            DirectTlsIdentity::load_or_generate(&dir, &["desktop.example.test".to_string()])
                .expect("生成直连 TLS 身份失败");
        assert_eq!(first.fingerprint_sha256.len(), 64);
        assert!(first
            .fingerprint_sha256
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
        assert!(dir.join(CERT_FILE_NAME).exists());
        assert!(dir.join(KEY_FILE_NAME).exists());
        assert!(first.server_config().is_ok());

        let second = DirectTlsIdentity::load_or_generate(&dir, &[]).expect("重新加载 TLS 身份失败");
        assert_eq!(first.fingerprint_sha256, second.fingerprint_sha256);
        assert_eq!(first.cert_der, second.cert_der);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn acme_style_certificate_chain_is_loaded_for_tls_server() {
        use rcgen::{
            BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair,
            KeyUsagePurpose,
        };
        let mut ca_params = CertificateParams::default();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "Test Intermediate");
        ca_params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        let ca_key = KeyPair::generate().unwrap();
        let ca_issuer: CertifiedIssuer<'static, KeyPair> =
            CertifiedIssuer::self_signed(ca_params, ca_key).unwrap();

        let leaf_params = CertificateParams::new(vec!["pc.example.test".to_string()]).unwrap();
        let leaf_key = KeyPair::generate().unwrap();
        let leaf = leaf_params.signed_by(&leaf_key, &ca_issuer).unwrap();
        let chain_pem = format!("{}{}", leaf.pem(), ca_issuer.pem());
        let identity = DirectTlsIdentity::from_pem(chain_pem.clone(), leaf_key.serialize_pem())
            .expect("加载 ACME 证书链失败");
        assert_eq!(parse_all_cert_ders(&chain_pem).unwrap().len(), 2);
        assert_eq!(
            identity.cert_der,
            parse_all_cert_ders(&chain_pem).unwrap()[0]
        );
        assert!(identity.server_config().is_ok());
    }

    #[test]
    fn pinned_client_config_accepts_colon_separated_fingerprint() {
        let fp = (0..32).map(|_| "AA").collect::<Vec<_>>().join(":");
        let normalized = normalize_fingerprint(&fp).expect("规范化指纹失败");
        assert_eq!(normalized.len(), 64);
        assert!(normalized.starts_with("aaaa"));
        assert!(pinned_client_config(&normalized).is_ok());
        assert!(normalize_fingerprint("not-a-fingerprint").is_err());
    }
}
