//! 设备长期身份（Ed25519）与 SDP DTLS 指纹签名 / 验签（T6.1）。
//!
//! 协议约定（详见 `docs/protocol.md` §3）：
//! - `hello.pubkey` / `controller.pubkey` / `session_started.peer.pubkey` 为 Ed25519 公钥
//!   原始 32 字节的标准 Base64（带 `=` 填充）；
//! - `offer` / `answer` 的 `fingerprint_sig` 形如 `ed25519:<Base64(64 字节签名)>`，
//!   签名消息为 `mz-fingerprint-v1|<session_id>|<offer|answer>|<fingerprint>`；
//! - `<fingerprint>` 为 SDP `a=fingerprint:sha-256` 的规范化形式：小写 64 位十六进制（无冒号）；
//! - 首次配对 SAS 6 位确认码由 [`sas_code`] 计算，双方输入（公钥/指纹顺序）不同但结果一致。

use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{self, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 设备身份文件名（内容为 32 字节 Ed25519 种子私钥的 Base64）。
pub const IDENTITY_FILE_NAME: &str = "device-identity.key";
/// `fingerprint_sig` 的算法前缀。
pub const SIGNATURE_PREFIX: &str = "ed25519:";
/// 指纹签名消息上下文前缀（版本化，避免跨协议/跨用途复用签名）。
pub const FINGERPRINT_SIGNATURE_CONTEXT: &str = "mz-fingerprint-v1";

pub const ED25519_PUBLIC_KEY_LEN: usize = 32;
pub const ED25519_SIGNATURE_LEN: usize = 64;
const ED25519_SEED_LEN: usize = 32;

/// 参与指纹签名 / 验签的 SDP 类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdpKind {
    Offer,
    Answer,
}

impl SdpKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            SdpKind::Offer => "offer",
            SdpKind::Answer => "answer",
        }
    }
}

impl fmt::Display for SdpKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 设备长期身份：持久化的 Ed25519 密钥对（32 字节种子）与公钥。
#[derive(Clone)]
pub struct DeviceIdentity {
    seed: [u8; ED25519_SEED_LEN],
    key_pair: Arc<Ed25519KeyPair>,
    pubkey: [u8; ED25519_PUBLIC_KEY_LEN],
}

impl fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceIdentity")
            .field("key_id", &self.key_id())
            .field("pubkey", &self.pubkey_base64())
            .finish()
    }
}

impl DeviceIdentity {
    /// 生成新的随机 Ed25519 设备身份。
    pub fn generate() -> Result<Self> {
        let rng = SystemRandom::new();
        let mut seed = [0u8; ED25519_SEED_LEN];
        rng.fill(&mut seed)
            .map_err(|_| anyhow!("读取系统随机数失败，无法生成设备身份"))?;
        Self::from_seed(seed)
    }

    /// 从 32 字节种子构造身份（与 RFC 8032 / ring 的 Ed25519 私钥种子一致）。
    pub fn from_seed(seed: [u8; ED25519_SEED_LEN]) -> Result<Self> {
        let key_pair =
            Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| anyhow!("Ed25519 种子无效"))?;
        let mut pubkey = [0u8; ED25519_PUBLIC_KEY_LEN];
        let raw = key_pair.public_key().as_ref();
        if raw.len() != ED25519_PUBLIC_KEY_LEN {
            bail!("Ed25519 公钥长度异常: {}", raw.len());
        }
        pubkey.copy_from_slice(raw);
        Ok(Self {
            seed,
            key_pair: Arc::new(key_pair),
            pubkey,
        })
    }

    /// 从文件加载身份；文件不存在时生成并原子写入（并发首次创建时以先写入者为准）。
    pub fn load_or_create(path: &Path) -> Result<Self> {
        if path.exists() {
            return Self::load(path);
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("创建设备身份目录失败: {}", parent.display()))?;
            }
        }
        let identity = Self::generate()?;
        let contents = format!("{}\n", STANDARD.encode(identity.seed));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(mut file) => {
                file.write_all(contents.as_bytes())
                    .with_context(|| format!("写入设备身份失败: {}", path.display()))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
                }
                Ok(identity)
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Self::load(path),
            Err(err) => {
                Err(err).with_context(|| format!("创建设备身份文件失败: {}", path.display()))
            }
        }
    }

    /// 从已存在的身份文件加载（文件内容为 32 字节种子的 Base64，可带换行）。
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("读取设备身份失败: {}", path.display()))?;
        let trimmed = text.trim();
        if trimmed.is_empty() {
            bail!("设备身份文件为空: {}", path.display());
        }
        let seed_bytes = decode_base64_flexible(trimmed)
            .with_context(|| format!("设备身份文件不是有效 Base64: {}", path.display()))?;
        if seed_bytes.len() != ED25519_SEED_LEN {
            bail!(
                "设备身份种子长度无效（需要 {ED25519_SEED_LEN} 字节，实际 {} 字节）: {}",
                seed_bytes.len(),
                path.display()
            );
        }
        let mut seed = [0u8; ED25519_SEED_LEN];
        seed.copy_from_slice(&seed_bytes);
        Self::from_seed(seed)
    }

    /// 原始 32 字节 Ed25519 公钥。
    pub fn pubkey_bytes(&self) -> &[u8; ED25519_PUBLIC_KEY_LEN] {
        &self.pubkey
    }

    /// 标准 Base64（带 `=` 填充）编码的公钥，用于 `hello.pubkey` 等协议字段。
    pub fn pubkey_base64(&self) -> String {
        STANDARD.encode(self.pubkey)
    }

    /// 公钥短标识（SHA-256 前 8 字节十六进制），用于日志区分设备。
    pub fn key_id(&self) -> String {
        key_id_bytes(&self.pubkey)
    }

    /// 对已规范化的 DTLS 指纹签名，返回 `ed25519:<Base64>`。
    pub fn sign_dtls_fingerprint(
        &self,
        session_id: &str,
        kind: SdpKind,
        fingerprint: &str,
    ) -> Result<String> {
        let normalized = normalize_fingerprint(fingerprint)?;
        let message = fingerprint_signature_message(session_id, kind, &normalized);
        let signature = self.key_pair.sign(message.as_bytes());
        Ok(format!(
            "{SIGNATURE_PREFIX}{}",
            STANDARD.encode(signature.as_ref())
        ))
    }

    /// 从 SDP（原始文本或 JSON 包装的 `{"type","sdp"}`）提取 DTLS 指纹并签名。
    pub fn sign_sdp_fingerprint(
        &self,
        session_id: &str,
        kind: SdpKind,
        sdp: &str,
    ) -> Result<String> {
        let fingerprint = extract_dtls_fingerprint(sdp)?;
        self.sign_dtls_fingerprint(session_id, kind, &fingerprint)
    }

    /// 从设备身份种子派生用途隔离的 32 字节对称密钥（`SHA-256(context || 0x00 || seed)`）。
    ///
    /// 仅限本机被控端使用，不得暴露种子或派生结果（例如用于加密永久连接码）。
    pub(crate) fn derive_secret_key(&self, context: &[u8]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(context);
        hasher.update([0u8]);
        hasher.update(self.seed);
        let digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        key
    }
}

/// 计算 Base64 公钥的短标识（SHA-256 前 8 字节十六进制），用于日志审计对端身份。
pub fn key_id_from_pubkey(pubkey_base64: &str) -> Result<String> {
    let pubkey = decode_pubkey(pubkey_base64)?;
    Ok(key_id_bytes(&pubkey))
}

fn key_id_bytes(pubkey: &[u8; ED25519_PUBLIC_KEY_LEN]) -> String {
    let digest = Sha256::digest(pubkey);
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// 默认设备身份文件路径（Windows 使用 LOCALAPPDATA，其他平台使用 HOME 下隐藏目录）。
pub fn default_identity_path() -> PathBuf {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local)
            .join("CatClawRemote")
            .join("identity")
            .join(IDENTITY_FILE_NAME);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("catclaw-remote")
            .join("identity")
            .join(IDENTITY_FILE_NAME);
    }
    PathBuf::from(".mz-identity").join(IDENTITY_FILE_NAME)
}

/// 规范化 SHA-256 指纹：去除 `:`、`-` 与空白并转小写，要求 64 位十六进制。
pub fn normalize_fingerprint(input: &str) -> Result<String> {
    let cleaned: String = input
        .chars()
        .filter(|c| *c != ':' && *c != '-' && !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if cleaned.len() != 64 || !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("DTLS 指纹格式无效（需要 64 位 SHA-256 十六进制）: {input}");
    }
    Ok(cleaned)
}

/// 从 SDP（原始文本或 JSON 包装）提取 `a=fingerprint:sha-256`，返回规范化的 64 位小写十六进制。
pub fn extract_dtls_fingerprint(sdp_or_json: &str) -> Result<String> {
    let sdp = unwrap_sdp_text(sdp_or_json);
    let mut saw_other_algorithm = false;
    for line in sdp.lines() {
        let line = line.trim();
        let rest = match strip_prefix_ignore_ascii_case(line, "a=fingerprint:") {
            Some(rest) => rest.trim(),
            None => continue,
        };
        let mut parts = rest.split_whitespace();
        let Some(algorithm) = parts.next() else {
            continue;
        };
        let Some(value) = parts.next() else {
            continue;
        };
        if algorithm.eq_ignore_ascii_case("sha-256") {
            return normalize_fingerprint(value);
        }
        saw_other_algorithm = true;
    }
    if saw_other_algorithm {
        bail!("SDP 中没有 sha-256 DTLS 指纹（仅发现其他算法）");
    }
    bail!("SDP 中缺少 a=fingerprint:sha-256 DTLS 指纹");
}

/// 构造 DTLS 指纹签名消息：`mz-fingerprint-v1|<session_id>|<offer|answer>|<fingerprint>`。
pub fn fingerprint_signature_message(
    session_id: &str,
    kind: SdpKind,
    normalized_fingerprint: &str,
) -> String {
    format!(
        "{FINGERPRINT_SIGNATURE_CONTEXT}|{session_id}|{}|{normalized_fingerprint}",
        kind.as_str()
    )
}

/// 使用对端 Ed25519 公钥（Base64）校验 `fingerprint_sig`，成功时返回规范化的 DTLS 指纹。
pub fn verify_sdp_fingerprint(
    peer_pubkey_base64: &str,
    session_id: &str,
    kind: SdpKind,
    sdp: &str,
    fingerprint_sig: &str,
) -> Result<String> {
    let pubkey = decode_pubkey(peer_pubkey_base64)?;
    let fingerprint = extract_dtls_fingerprint(sdp)?;
    let message = fingerprint_signature_message(session_id, kind, &fingerprint);
    let signature = decode_fingerprint_signature(fingerprint_sig)?;
    UnparsedPublicKey::new(&signature::ED25519, pubkey)
        .verify(message.as_bytes(), &signature)
        .map_err(|_| {
            anyhow!(
                "{} 的 DTLS 指纹签名校验失败（session_id={session_id}）",
                kind.as_str()
            )
        })?;
    Ok(fingerprint)
}

/// 首次配对 SAS 6 位确认码（协议 §3）：
///
/// - 将 `(pubkey, fingerprint)` 按公钥原始字节升序排序为 `(pk1, fp1)`、`(pk2, fp2)`；
/// - `mac = HMAC-SHA256(key = pk1 || pk2, message = fp1 || fp2)`；
/// - `SAS = mac[0..4]` 大端 u32 对 1_000_000 取模，补零为 6 位十进制。
///
/// 两端传入顺序不同（本端/对端）时结果一致；任一方公钥或指纹变化都会改变确认码。
pub fn sas_code(
    pubkey_a: &str,
    pubkey_b: &str,
    fingerprint_a: &str,
    fingerprint_b: &str,
) -> Result<String> {
    let pk_a = decode_pubkey(pubkey_a)?;
    let pk_b = decode_pubkey(pubkey_b)?;
    let fp_a = normalize_fingerprint(fingerprint_a)?;
    let fp_b = normalize_fingerprint(fingerprint_b)?;
    let fp_a = hex_to_bytes32(&fp_a)?;
    let fp_b = hex_to_bytes32(&fp_b)?;

    let (pk1, pk2, fp1, fp2) = match pk_a.cmp(&pk_b) {
        std::cmp::Ordering::Greater => (pk_b, pk_a, fp_b, fp_a),
        std::cmp::Ordering::Less => (pk_a, pk_b, fp_a, fp_b),
        std::cmp::Ordering::Equal => {
            if fp_a <= fp_b {
                (pk_a, pk_b, fp_a, fp_b)
            } else {
                (pk_a, pk_b, fp_b, fp_a)
            }
        }
    };
    let mut key = [0u8; 64];
    key[..32].copy_from_slice(&pk1);
    key[32..].copy_from_slice(&pk2);
    let mut message = [0u8; 64];
    message[..32].copy_from_slice(&fp1);
    message[32..].copy_from_slice(&fp2);
    let mac = hmac_sha256(&key, &message);
    let code = u32::from_be_bytes([mac[0], mac[1], mac[2], mac[3]]) % 1_000_000;
    Ok(format!("{code:06}"))
}

/// 解码 Base64 Ed25519 公钥为 32 字节（严格校验长度）。
pub fn decode_pubkey(pubkey_base64: &str) -> Result<[u8; ED25519_PUBLIC_KEY_LEN]> {
    let trimmed = pubkey_base64.trim();
    if trimmed.is_empty() {
        bail!("对端 Ed25519 公钥为空");
    }
    let bytes =
        decode_base64_flexible(trimmed).map_err(|_| anyhow!("对端 Ed25519 公钥不是有效 Base64"))?;
    if bytes.len() != ED25519_PUBLIC_KEY_LEN {
        bail!(
            "对端 Ed25519 公钥长度无效（需要 {ED25519_PUBLIC_KEY_LEN} 字节，实际 {} 字节）",
            bytes.len()
        );
    }
    let mut out = [0u8; ED25519_PUBLIC_KEY_LEN];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn decode_fingerprint_signature(fingerprint_sig: &str) -> Result<[u8; ED25519_SIGNATURE_LEN]> {
    let trimmed = fingerprint_sig.trim();
    let Some(encoded) = trimmed.strip_prefix(SIGNATURE_PREFIX) else {
        bail!("不支持的指纹签名格式（需要 ed25519:<Base64>）");
    };
    let bytes = decode_base64_flexible(encoded).map_err(|_| anyhow!("指纹签名不是有效 Base64"))?;
    if bytes.len() != ED25519_SIGNATURE_LEN {
        bail!(
            "指纹签名长度无效（需要 {ED25519_SIGNATURE_LEN} 字节，实际 {} 字节）",
            bytes.len()
        );
    }
    let mut out = [0u8; ED25519_SIGNATURE_LEN];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn unwrap_sdp_text(input: &str) -> std::borrow::Cow<'_, str> {
    let trimmed = input.trim_start();
    if trimmed.starts_with('{') {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(sdp) = value.get("sdp").and_then(|v| v.as_str()) {
                return std::borrow::Cow::Owned(sdp.to_string());
            }
        }
    }
    std::borrow::Cow::Borrowed(input)
}

fn strip_prefix_ignore_ascii_case<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    if input.len() >= prefix.len() && input[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&input[prefix.len()..])
    } else {
        None
    }
}

fn decode_base64_flexible(text: &str) -> std::result::Result<Vec<u8>, base64::DecodeError> {
    let trimmed = text.trim();
    match STANDARD.decode(trimmed) {
        Ok(bytes) => Ok(bytes),
        Err(err) => STANDARD_NO_PAD
            .decode(trimmed.trim_end_matches('='))
            .or(Err(err)),
    }
}

fn hex_to_bytes32(hex: &str) -> Result<[u8; 32]> {
    if hex.len() != 64 {
        bail!("指纹规范化后长度不是 64 位十六进制");
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let hi = (bytes[index * 2] as char)
            .to_digit(16)
            .ok_or_else(|| anyhow!("指纹包含非十六进制字符"))?;
        let lo = (bytes[index * 2 + 1] as char)
            .to_digit(16)
            .ok_or_else(|| anyhow!("指纹包含非十六进制字符"))?;
        *slot = (hi * 16 + lo) as u8;
    }
    Ok(out)
}

/// 标准 HMAC-SHA256（RFC 2104；块大小 64 字节）。
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_LEN: usize = 64;
    let mut key_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5cu8; BLOCK_LEN];
    for index in 0..BLOCK_LEN {
        ipad[index] ^= key_block[index];
        opad[index] ^= key_block[index];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let digest = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 8032 §7.1 TEST 1：确定性种子 → 公钥 / 空消息签名。
    const RFC8032_SEED: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c,
        0xc4, 0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae,
        0x7f, 0x60,
    ];
    const RFC8032_PUBKEY_B64: &str = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";
    const RFC8032_SIG_B64: &str =
        "5VZDAMNgrHKQhuLMgG6CioSHfx645dl02HPgZSJJAVVfuIIVkKM7rMYeOXAc+bRr0lv18FlbviRlUUFDjnoQCw==";
    // RFC 8032 §7.1 TEST 2：用于跨端 SAS 固定向量与第二个确定性身份校验。
    const RFC8032_TEST2_SEED: [u8; 32] = [
        0x4c, 0xcd, 0x08, 0x9b, 0x28, 0xff, 0x96, 0xda, 0x9d, 0xb6, 0xc3, 0x46, 0xec, 0x11, 0x4e,
        0x0f, 0x5b, 0x8a, 0x31, 0x9f, 0x35, 0xab, 0xa6, 0x24, 0xda, 0x8c, 0xf6, 0xed, 0x4f, 0xb8,
        0xa6, 0xfb,
    ];
    const RFC8032_TEST2_PUBKEY_B64: &str = "PUAXw+hDiVqStwqnTRt+vJyYLM8uxJaMwM1V8Sr0Zgw=";
    const RFC8032_TEST2_SIG_B64: &str =
        "kqAJqfDUyrhyDoILX2QlQKKye1QWUD+Ps3YiI+vbadoIWsHkPhWZbkWPNhPQ8R2MOHsurrQwKu6wDSkWErsMAA==";
    const SDP_FP_A: &str = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";
    const SDP_FP_A_NORMALIZED: &str =
        "aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899";
    const SDP_FP_B: &str = "01:02:03:04:05:06:07:08:09:0a:0b:0c:0d:0e:0f:10:11:12:13:14:15:16:17:18:19:1a:1b:1c:1d:1e:1f:20";

    fn sample_sdp(fingerprint: &str) -> String {
        format!(
            "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\na=group:BUNDLE 0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\nc=IN IP4 0.0.0.0\r\na=ice-ufrag:abcd\r\na=ice-pwd:efgh\r\na=fingerprint:sha-256 {fingerprint}\r\na=setup:actpass\r\n"
        )
    }

    #[test]
    fn rfc8032_identity_matches_known_public_key_and_signature() {
        let identity = DeviceIdentity::from_seed(RFC8032_SEED).expect("构造 RFC8032 身份失败");
        assert_eq!(identity.pubkey_base64(), RFC8032_PUBKEY_B64);
        let signature = identity.key_pair.sign(b"");
        assert_eq!(STANDARD.encode(signature.as_ref()), RFC8032_SIG_B64);

        let identity2 = DeviceIdentity::from_seed(RFC8032_TEST2_SEED).expect("构造 TEST2 身份失败");
        assert_eq!(identity2.pubkey_base64(), RFC8032_TEST2_PUBKEY_B64);
        let signature2 = identity2.key_pair.sign(&[0x72]);
        assert_eq!(STANDARD.encode(signature2.as_ref()), RFC8032_TEST2_SIG_B64);
    }

    #[test]
    fn generated_identity_is_deterministic_and_serializable() {
        let first = DeviceIdentity::generate().expect("生成身份失败");
        let second = DeviceIdentity::generate().expect("生成身份失败");
        assert_eq!(first.pubkey_bytes().len(), 32);
        assert_ne!(first.pubkey_bytes(), second.pubkey_bytes());
        assert_eq!(
            decode_pubkey(&first.pubkey_base64()).unwrap(),
            *first.pubkey_bytes()
        );
        assert_eq!(first.key_id().len(), 16);

        let recreated = DeviceIdentity::from_seed(RFC8032_SEED).unwrap();
        let recreated_again = DeviceIdentity::from_seed(RFC8032_SEED).unwrap();
        assert_eq!(recreated.pubkey_base64(), recreated_again.pubkey_base64());
        assert_eq!(recreated.pubkey_base64(), RFC8032_PUBKEY_B64);
        assert_eq!(
            first.key_id(),
            key_id_from_pubkey(&first.pubkey_base64()).unwrap()
        );
        assert!(key_id_from_pubkey("LAN-POC-HOST-PUBKEY").is_err());
    }

    #[test]
    fn extract_dtls_fingerprint_handles_raw_and_json_wrapped_sdp() {
        let raw = sample_sdp(SDP_FP_A);
        assert_eq!(extract_dtls_fingerprint(&raw).unwrap(), SDP_FP_A_NORMALIZED);

        let json = serde_json::json!({ "type": "offer", "sdp": raw }).to_string();
        assert_eq!(
            extract_dtls_fingerprint(&json).unwrap(),
            SDP_FP_A_NORMALIZED
        );

        let lowercase = sample_sdp(&SDP_FP_A.replace(':', "").to_ascii_lowercase());
        assert_eq!(
            extract_dtls_fingerprint(&lowercase).unwrap(),
            SDP_FP_A_NORMALIZED
        );

        assert!(extract_dtls_fingerprint("v=0\r\nm=application 9\n").is_err());
        assert!(extract_dtls_fingerprint(&sample_sdp("AA:BB")).is_err());
        let other_alg = "v=0\r\na=fingerprint:sha-1 11:22:33\r\n";
        assert!(extract_dtls_fingerprint(other_alg).is_err());
    }

    #[test]
    fn sign_and_verify_sdp_fingerprint_binds_session_kind_and_fingerprint() {
        let identity = DeviceIdentity::generate().unwrap();
        let pubkey = identity.pubkey_base64();
        let sdp = sample_sdp(SDP_FP_A);
        let sig = identity
            .sign_sdp_fingerprint("session-1", SdpKind::Offer, &sdp)
            .expect("签名失败");
        assert!(sig.starts_with(SIGNATURE_PREFIX));

        let verified = verify_sdp_fingerprint(&pubkey, "session-1", SdpKind::Offer, &sdp, &sig)
            .expect("验签应通过");
        assert_eq!(verified, SDP_FP_A_NORMALIZED);

        // 篡改 SDP 中的 DTLS 指纹必须失败。
        let tampered_sdp = sample_sdp(SDP_FP_B);
        assert!(
            verify_sdp_fingerprint(&pubkey, "session-1", SdpKind::Offer, &tampered_sdp, &sig)
                .is_err()
        );
        // 跨 session / 跨方向（offer ↔ answer）重放必须失败。
        assert!(verify_sdp_fingerprint(&pubkey, "session-2", SdpKind::Offer, &sdp, &sig).is_err());
        assert!(verify_sdp_fingerprint(&pubkey, "session-1", SdpKind::Answer, &sdp, &sig).is_err());
        // 用其他人的公钥或旧占位值验签必须失败。
        let other = DeviceIdentity::generate().unwrap();
        assert!(verify_sdp_fingerprint(
            &other.pubkey_base64(),
            "session-1",
            SdpKind::Offer,
            &sdp,
            &sig
        )
        .is_err());
        assert!(verify_sdp_fingerprint(
            "LAN-POC-CONTROLLER-PUBKEY",
            "session-1",
            SdpKind::Offer,
            &sdp,
            &sig
        )
        .is_err());
        assert!(verify_sdp_fingerprint(
            &pubkey,
            "session-1",
            SdpKind::Offer,
            &sdp,
            "lan-poc-unsigned"
        )
        .is_err());

        // 篡改签名本身必须失败。
        let mut sig_bytes = decode_fingerprint_signature(&sig).unwrap();
        sig_bytes[0] ^= 0x01;
        let tampered_sig = format!("{SIGNATURE_PREFIX}{}", STANDARD.encode(sig_bytes));
        assert!(
            verify_sdp_fingerprint(&pubkey, "session-1", SdpKind::Offer, &sdp, &tampered_sig)
                .is_err()
        );
    }

    #[test]
    fn answer_signature_verifies_with_json_wrapped_sdp() {
        let identity = DeviceIdentity::generate().unwrap();
        let raw = sample_sdp(SDP_FP_B);
        let wrapped = serde_json::json!({ "type": "answer", "sdp": raw }).to_string();
        let sig = identity
            .sign_sdp_fingerprint("session-2", SdpKind::Answer, &wrapped)
            .unwrap();
        let verified = verify_sdp_fingerprint(
            &identity.pubkey_base64(),
            "session-2",
            SdpKind::Answer,
            &wrapped,
            &sig,
        )
        .unwrap();
        assert_eq!(verified, normalize_fingerprint(SDP_FP_B).unwrap());
    }

    #[test]
    fn identity_file_roundtrip_and_corruption_handling() {
        let dir = std::env::temp_dir().join(format!("mz-identity-test-{}", uuid_like()));
        let path = dir.join(IDENTITY_FILE_NAME);
        let created = DeviceIdentity::load_or_create(&path).expect("创建身份失败");
        assert!(path.exists());
        let loaded = DeviceIdentity::load_or_create(&path).expect("加载身份失败");
        assert_eq!(created.pubkey_base64(), loaded.pubkey_base64());
        assert_eq!(created.key_id(), loaded.key_id());

        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.trim().len(), 44, "32 字节种子的 Base64 应为 44 字符");

        fs::write(&path, "not-base64!!!").unwrap();
        assert!(DeviceIdentity::load_or_create(&path).is_err());
        fs::write(&path, STANDARD.encode([0u8; 16])).unwrap();
        assert!(DeviceIdentity::load_or_create(&path).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hmac_sha256_matches_rfc4231_case_2() {
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn sas_code_is_symmetric_and_changes_with_inputs() {
        let a = DeviceIdentity::from_seed(RFC8032_SEED).unwrap();
        let b = DeviceIdentity::from_seed(RFC8032_TEST2_SEED).unwrap();
        let pk_a = a.pubkey_base64();
        let pk_b = b.pubkey_base64();
        let fp_a = SDP_FP_A;
        let fp_b = SDP_FP_B;

        let ab = sas_code(&pk_a, &pk_b, fp_a, fp_b).unwrap();
        let ba = sas_code(&pk_b, &pk_a, fp_b, fp_a).unwrap();
        assert_eq!(ab, ba, "双方输入顺序不同仍应得到相同 SAS");
        assert_eq!(ab.len(), 6);
        assert!(ab.chars().all(|c| c.is_ascii_digit()));

        // 固定跨端测试向量：与 Android `DeviceIdentityTest` 使用相同公钥/指纹输入。
        assert_eq!(ab, "609386");

        // 任一方指纹变化都会改变 SAS。
        let changed = sas_code(&pk_a, &pk_b, SDP_FP_B, fp_b).unwrap();
        assert_ne!(ab, changed);
        assert!(sas_code("not-base64", &pk_b, fp_a, fp_b).is_err());
        assert!(sas_code(&pk_a, &pk_b, "short", fp_b).is_err());
    }

    fn uuid_like() -> String {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!("{}-{}", std::process::id(), nanos)
    }
}
