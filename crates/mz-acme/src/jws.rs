//! ACME JWS（ES256 / P-256）与账户密钥（PKCS#8 PEM）辅助。

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair as _, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const ECDSA_P256_PUBLIC_KEY_LEN: usize = 65;
const ECDSA_P256_SIGNATURE_LEN: usize = 64;

/// 账户 ECDSA P-256 密钥（PKCS#8 DER 保存）。
pub struct AccountKey {
    key_pair: EcdsaKeyPair,
    pkcs8_der: Vec<u8>,
}

impl std::fmt::Debug for AccountKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountKey")
            .field("thumbprint", &self.thumbprint())
            .finish()
    }
}

impl AccountKey {
    /// 生成新的 P-256 账户密钥。
    pub fn generate() -> Result<Self> {
        let rng = SystemRandom::new();
        let document = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .map_err(|_| anyhow!("生成 ACME 账户密钥失败"))?;
        Self::from_pkcs8_der(document.as_ref().to_vec())
    }

    /// 从 PKCS#8 DER 加载账户密钥。
    pub fn from_pkcs8_der(der: Vec<u8>) -> Result<Self> {
        let rng = SystemRandom::new();
        let key_pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng)
            .map_err(|err| anyhow!("加载 ACME 账户密钥失败: {err}"))?;
        let public = key_pair.public_key().as_ref();
        if public.len() != ECDSA_P256_PUBLIC_KEY_LEN || public[0] != 0x04 {
            bail!("ACME 账户公钥不是未压缩 P-256 点");
        }
        Ok(Self {
            key_pair,
            pkcs8_der: der,
        })
    }

    /// 从 PEM（`PRIVATE KEY`）加载账户密钥。
    pub fn from_pem(pem: &str) -> Result<Self> {
        let der = pem_decode(pem, "PRIVATE KEY")?;
        Self::from_pkcs8_der(der)
    }

    /// 输出 PKCS#8 PEM（仅用于本地持久化，不写入日志）。
    pub fn to_pem(&self) -> String {
        pem_encode("PRIVATE KEY", &self.pkcs8_der)
    }

    pub fn pkcs8_der(&self) -> &[u8] {
        &self.pkcs8_der
    }

    fn public_coordinates(&self) -> (String, String) {
        let public = self.key_pair.public_key().as_ref();
        let x = b64url_encode(&public[1..33]);
        let y = b64url_encode(&public[33..65]);
        (x, y)
    }

    /// 规范化 JWK JSON（RFC 7638 要求字段按字典序：crv/kty/x/y）。
    pub fn jwk_json(&self) -> String {
        let (x, y) = self.public_coordinates();
        format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#)
    }

    /// JWK 作为 JSON 值（用于 newAccount 的 protected header）。
    pub fn jwk_value(&self) -> Value {
        serde_json::from_str(&self.jwk_json()).expect("JWK JSON 必须有效")
    }

    /// RFC 7638 JWK thumbprint（SHA-256，base64url 无填充）。
    pub fn thumbprint(&self) -> String {
        b64url_encode(Sha256::digest(self.jwk_json().as_bytes()))
    }

    /// 对 signing input 签名，返回 JWS 需要的 64 字节 R||S（IEEE P1363）签名。
    pub fn sign_raw(&self, message: &[u8]) -> Result<[u8; ECDSA_P256_SIGNATURE_LEN]> {
        let rng = SystemRandom::new();
        let signature = self
            .key_pair
            .sign(&rng, message)
            .map_err(|_| anyhow!("ES256 签名失败"))?;
        let bytes = signature.as_ref();
        if bytes.len() != ECDSA_P256_SIGNATURE_LEN {
            bail!("ES256 签名长度异常: {}", bytes.len());
        }
        let mut out = [0u8; ECDSA_P256_SIGNATURE_LEN];
        out.copy_from_slice(bytes);
        Ok(out)
    }

    /// 构造 flattened JWS JSON（`protected.payload.signature`）。
    pub fn sign_jws(&self, protected: &Value, payload: Option<&Value>) -> Result<String> {
        let protected_b64 = b64url_encode(&serde_json::to_vec(protected)?);
        let payload_b64 = match payload {
            Some(value) => b64url_encode(&serde_json::to_vec(value)?),
            None => String::new(),
        };
        let signing_input = format!("{protected_b64}.{payload_b64}");
        let signature = self.sign_raw(signing_input.as_bytes())?;
        let body = json!({
            "protected": protected_b64,
            "payload": payload_b64,
            "signature": b64url_encode(signature),
        });
        Ok(serde_json::to_string(&body)?)
    }
}

pub fn b64url_encode(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn b64url_decode(text: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text.trim().trim_end_matches('='))
        .context("base64url 解码失败")
}

pub fn pem_encode(label: &str, der: &[u8]) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).expect("base64 为 ASCII"));
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

pub fn pem_decode(pem: &str, label: &str) -> Result<Vec<u8>> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let mut in_block = false;
    let mut data = String::new();
    let mut found = false;
    for line in pem.lines() {
        let line = line.trim();
        if line == begin {
            in_block = true;
            found = true;
            continue;
        }
        if line == end {
            break;
        }
        if in_block {
            data.push_str(line);
        }
    }
    if !found {
        bail!("PEM 中未找到 {label} 块");
    }
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .with_context(|| format!("解析 {label} PEM 失败"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};

    #[test]
    fn account_key_roundtrips_pem_and_signs_verifiable_jws() {
        let key = AccountKey::generate().expect("生成账户密钥失败");
        let pem = key.to_pem();
        let loaded = AccountKey::from_pem(&pem).expect("加载 PEM 失败");
        assert_eq!(loaded.thumbprint(), key.thumbprint());
        assert_eq!(loaded.jwk_json(), key.jwk_json());
        assert!(loaded
            .jwk_json()
            .starts_with(r#"{"crv":"P-256","kty":"EC","x":""#));
        assert_eq!(loaded.thumbprint().len(), 43);

        let protected = json!({
            "alg": "ES256",
            "nonce": "nonce-1",
            "url": "https://acme.example/dir/new-acct",
            "jwk": loaded.jwk_value(),
        });
        let payload = json!({"termsOfServiceAgreed": true});
        let body = loaded.sign_jws(&protected, Some(&payload)).unwrap();
        let parsed: Value = serde_json::from_str(&body).unwrap();
        let protected_b64 = parsed["protected"].as_str().unwrap();
        let payload_b64 = parsed["payload"].as_str().unwrap();
        let signature = b64url_decode(parsed["signature"].as_str().unwrap()).unwrap();
        assert_eq!(signature.len(), 64);

        let public = loaded.key_pair.public_key().as_ref();
        let signing_input = format!("{protected_b64}.{payload_b64}");
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public)
            .verify(signing_input.as_bytes(), &signature)
            .expect("JWS 签名应可验证");
    }

    #[test]
    fn post_as_get_has_empty_payload() {
        let key = AccountKey::generate().unwrap();
        let protected =
            json!({"alg":"ES256","nonce":"n","url":"https://acme.example/order/1","kid":"acct"});
        let body = key.sign_jws(&protected, None).unwrap();
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["payload"].as_str(), Some(""));
    }

    #[test]
    fn pem_roundtrip_rejects_missing_block() {
        let data = b"hello-acme";
        let pem = pem_encode("CERTIFICATE", data);
        assert_eq!(pem_decode(&pem, "CERTIFICATE").unwrap(), data);
        assert!(pem_decode(&pem, "PRIVATE KEY").is_err());
    }
}
