//! 连接码工具：永久连接码的加密长令牌、本机持久化与临时连接码生成。
//!
//! - **临时连接码**：固定 6 位数字，每次启动随机生成，只保存在内存中，本次会话结束后失效。
//! - **永久连接码**：`MZP1.` 前缀的长密码，明文载荷包含设备码、设备名、签发时间与 128 位随机秘密，
//!   使用由本机 Ed25519 设备身份种子派生的 AES-256-GCM 密钥加密并认证（base64url 编码）。
//!   旧版 6 位数字永久码文件会在首次加载时自动迁移为新格式。

use crate::identity::DeviceIdentity;
use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 临时连接码长度（6 位 ASCII 数字）。
pub const TEMPORARY_CODE_LEN: usize = 6;
/// 永久连接码格式前缀（版本 1）。
pub const PERMANENT_CODE_PREFIX: &str = "MZP1.";
/// 主控端可接受的最长连接码长度（防止异常粘贴拖垮界面/信令）。
pub const MAX_CONNECTION_CODE_LEN: usize = 512;

const PERMANENT_CODE_VERSION: u8 = 1;
const PERMANENT_KEY_CONTEXT: &[u8] = b"catclaw-permanent-code-key-v1";
const PERMANENT_AAD: &[u8] = b"catclaw-permanent-code-v1";
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const RANDOM_SECRET_LEN: usize = 16;
const MAX_DEVICE_ID_LEN: usize = 255;
const MAX_DEVICE_NAME_LEN: usize = 1024;

/// 加密永久连接码中携带的设备信息（解密并校验认证标签后返回）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermanentCodeInfo {
    pub device_id: String,
    pub device_name: String,
    /// 签发时间（Unix 秒）。
    pub issued_at: u64,
}

/// 生成 6 位数字临时连接码（使用系统安全随机数，失败时回退到时间熵）。
pub fn generate_connection_code() -> String {
    let mut bytes = [0u8; 4];
    if SystemRandom::new().fill(&mut bytes).is_ok() {
        let value = u32::from_be_bytes(bytes) % 1_000_000;
        return format!("{value:06}");
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0) as u32;
    format!("{:06}", nanos % 1_000_000)
}

/// 临时连接码格式：6 位 ASCII 数字。
pub fn is_valid_temporary_code(code: &str) -> bool {
    code.len() == TEMPORARY_CODE_LEN && code.bytes().all(|b| b.is_ascii_digit())
}

/// 永久连接码结构校验（不校验认证标签，适用于主控端输入预检）。
pub fn is_valid_permanent_code(code: &str) -> bool {
    if code.len() > MAX_CONNECTION_CODE_LEN || !code.starts_with(PERMANENT_CODE_PREFIX) {
        return false;
    }
    let Some(encoded) = code.strip_prefix(PERMANENT_CODE_PREFIX) else {
        return false;
    };
    if encoded.is_empty() || !encoded.bytes().all(is_base64url_byte) {
        return false;
    }
    let Ok(blob) = URL_SAFE_NO_PAD.decode(encoded) else {
        return false;
    };
    // nonce + 版本 + 签发时间 + 设备码长度及内容 + 设备名长度及内容 + 随机秘密 + GCM 标签
    blob.len() > NONCE_LEN + 1 + 8 + 1 + 2 + RANDOM_SECRET_LEN + TAG_LEN
}

/// 主控端可接受的连接码：6 位临时连接码或 `MZP1.` 加密永久连接码。
pub fn is_valid_connection_code(code: &str) -> bool {
    is_valid_temporary_code(code) || is_valid_permanent_code(code)
}

fn is_base64url_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// 生成包含设备信息的加密永久连接码（AES-256-GCM + 设备身份派生密钥）。
pub fn generate_permanent_code(
    identity: &DeviceIdentity,
    device_id: &str,
    device_name: &str,
) -> Result<String> {
    let issued_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    seal_permanent_code(identity, device_id, device_name, issued_at)
}

/// 以指定签发时间生成加密永久连接码（便于测试与审计）。
pub fn seal_permanent_code(
    identity: &DeviceIdentity,
    device_id: &str,
    device_name: &str,
    issued_at: u64,
) -> Result<String> {
    if device_id.is_empty() {
        bail!("设备码不能为空，无法生成永久连接码");
    }
    if device_id.len() > MAX_DEVICE_ID_LEN {
        bail!("设备码过长，无法生成永久连接码");
    }
    if device_name.len() > MAX_DEVICE_NAME_LEN {
        bail!("设备名过长，无法生成永久连接码");
    }
    let random = SystemRandom::new();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    random
        .fill(&mut nonce_bytes)
        .map_err(|_| anyhow::anyhow!("读取系统随机数失败，无法生成永久连接码"))?;
    let mut secret = [0u8; RANDOM_SECRET_LEN];
    random
        .fill(&mut secret)
        .map_err(|_| anyhow::anyhow!("读取系统随机数失败，无法生成永久连接码"))?;

    let mut payload =
        Vec::with_capacity(1 + 8 + 1 + device_id.len() + 2 + device_name.len() + RANDOM_SECRET_LEN);
    payload.push(PERMANENT_CODE_VERSION);
    payload.extend_from_slice(&issued_at.to_be_bytes());
    payload.push(device_id.len() as u8);
    payload.extend_from_slice(device_id.as_bytes());
    payload.extend_from_slice(&(device_name.len() as u16).to_be_bytes());
    payload.extend_from_slice(device_name.as_bytes());
    payload.extend_from_slice(&secret);

    let key_bytes = identity.derive_secret_key(PERMANENT_KEY_CONTEXT);
    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
        .map_err(|_| anyhow::anyhow!("初始化永久连接码加密密钥失败"))?;
    let key = LessSafeKey::new(unbound);
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(PERMANENT_AAD),
        &mut payload,
    )
    .map_err(|_| anyhow::anyhow!("加密永久连接码失败"))?;

    let mut blob = Vec::with_capacity(NONCE_LEN + payload.len());
    blob.extend_from_slice(&nonce_bytes);
    blob.extend_from_slice(&payload);
    Ok(format!(
        "{PERMANENT_CODE_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(&blob)
    ))
}

/// 解密永久连接码并校验认证标签，返回其中包含的设备信息。
pub fn open_permanent_code(identity: &DeviceIdentity, code: &str) -> Result<PermanentCodeInfo> {
    let Some(encoded) = code.strip_prefix(PERMANENT_CODE_PREFIX) else {
        bail!("永久连接码格式无效（缺少 MZP1. 前缀）");
    };
    if encoded.is_empty() || code.len() > MAX_CONNECTION_CODE_LEN {
        bail!("永久连接码格式无效");
    }
    let mut blob = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| anyhow::anyhow!("永久连接码不是有效的 base64url 数据"))?;
    if blob.len() <= NONCE_LEN + TAG_LEN {
        bail!("永久连接码长度不足");
    }
    let mut nonce_bytes = [0u8; NONCE_LEN];
    nonce_bytes.copy_from_slice(&blob[..NONCE_LEN]);
    let key_bytes = identity.derive_secret_key(PERMANENT_KEY_CONTEXT);
    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
        .map_err(|_| anyhow::anyhow!("初始化永久连接码解密密钥失败"))?;
    let key = LessSafeKey::new(unbound);
    let plaintext = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(PERMANENT_AAD),
            &mut blob[NONCE_LEN..],
        )
        .map_err(|_| anyhow::anyhow!("永久连接码无法解密或已被篡改（设备身份不匹配）"))?;
    parse_permanent_payload(plaintext)
}

fn parse_permanent_payload(payload: &[u8]) -> Result<PermanentCodeInfo> {
    let mut offset = 0usize;
    let take = |offset: &mut usize, count: usize| -> Result<&[u8]> {
        let end = offset
            .checked_add(count)
            .filter(|end| *end <= payload.len())
            .ok_or_else(|| anyhow::anyhow!("永久连接码载荷不完整"))?;
        let slice = &payload[*offset..end];
        *offset = end;
        Ok(slice)
    };
    let version = take(&mut offset, 1)?[0];
    if version != PERMANENT_CODE_VERSION {
        bail!("不支持的永久连接码版本：{version}");
    }
    let mut issued_bytes = [0u8; 8];
    issued_bytes.copy_from_slice(take(&mut offset, 8)?);
    let issued_at = u64::from_be_bytes(issued_bytes);
    let device_id_len = take(&mut offset, 1)?[0] as usize;
    if device_id_len == 0 {
        bail!("永久连接码缺少设备码");
    }
    let device_id = std::str::from_utf8(take(&mut offset, device_id_len)?)
        .context("永久连接码中的设备码不是 UTF-8")?
        .to_string();
    let mut name_len_bytes = [0u8; 2];
    name_len_bytes.copy_from_slice(take(&mut offset, 2)?);
    let name_len = u16::from_be_bytes(name_len_bytes) as usize;
    if name_len > MAX_DEVICE_NAME_LEN {
        bail!("永久连接码中的设备名过长");
    }
    let device_name = std::str::from_utf8(take(&mut offset, name_len)?)
        .context("永久连接码中的设备名不是 UTF-8")?
        .to_string();
    let secret = take(&mut offset, RANDOM_SECRET_LEN)?;
    if secret.iter().all(|byte| *byte == 0) {
        bail!("永久连接码随机秘密无效");
    }
    if offset != payload.len() {
        bail!("永久连接码包含多余数据");
    }
    Ok(PermanentCodeInfo {
        device_id,
        device_name,
        issued_at,
    })
}

/// 解密永久连接码，并确认其中的设备码与当前被控端设备码一致。
pub fn validate_permanent_code(
    identity: &DeviceIdentity,
    expected_device_id: &str,
    code: &str,
) -> Result<PermanentCodeInfo> {
    let info = open_permanent_code(identity, code)?;
    if info.device_id != expected_device_id {
        bail!(
            "永久连接码属于设备 {}，与当前设备码 {} 不匹配",
            info.device_id,
            expected_device_id
        );
    }
    Ok(info)
}

/// 默认永久连接码保存路径（可用 `CATCLAW_PERMANENT_CODE_FILE` 覆盖）。
pub fn default_permanent_code_path() -> PathBuf {
    if let Ok(path) = std::env::var("CATCLAW_PERMANENT_CODE_FILE") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local)
                .join("CatClawRemote")
                .join("permanent_code.txt");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg)
                .join("catclaw-remote")
                .join("permanent_code.txt");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("catclaw-remote")
                .join("permanent_code.txt");
        }
    }
    PathBuf::from(".catclaw-permanent-code")
}

/// 从本机保存路径读取永久连接码；不存在时生成并写入。
///
/// 旧版 6 位数字永久码会自动迁移为包含设备信息的 `MZP1.` 加密长令牌。
pub fn load_or_create_permanent_code(
    path: &Path,
    identity: &DeviceIdentity,
    device_id: &str,
    device_name: &str,
) -> Result<String> {
    if path.exists() {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("读取永久连接码失败：{}", path.display()))?;
        let code = raw.trim();
        if is_valid_permanent_code(code) {
            validate_permanent_code(identity, device_id, code).with_context(|| {
                format!(
                    "已保存的永久连接码与当前设备身份/设备码不匹配：{}；请删除该文件后重新生成",
                    path.display()
                )
            })?;
            return Ok(code.to_string());
        }
        if is_valid_temporary_code(code) {
            let migrated = generate_permanent_code(identity, device_id, device_name)?;
            write_permanent_code(path, &migrated)?;
            return Ok(migrated);
        }
        bail!(
            "永久连接码文件格式无效（需要 MZP1. 加密永久连接码）：{}；请修复或删除该文件",
            path.display()
        );
    }
    let code = generate_permanent_code(identity, device_id, device_name)?;
    write_permanent_code(path, &code)?;
    Ok(code)
}

fn write_permanent_code(path: &Path, code: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建永久连接码目录失败：{}", parent.display()))?;
        }
    }
    fs::write(path, format!("{code}\n"))
        .with_context(|| format!("保存永久连接码失败：{}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "catclaw-code-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("permanent_code.txt")
    }

    #[test]
    fn generated_temporary_codes_are_six_digits() {
        for _ in 0..20 {
            let code = generate_connection_code();
            assert!(is_valid_temporary_code(&code), "invalid code: {code}");
        }
        assert!(!is_valid_temporary_code("12345"));
        assert!(!is_valid_temporary_code("12345a"));
        assert!(!is_valid_temporary_code("MZP1.abc"));
    }

    #[test]
    fn permanent_code_is_long_encrypted_and_contains_device_info() {
        let identity = DeviceIdentity::generate().unwrap();
        let code =
            seal_permanent_code(&identity, "MZ-TEST-01", "测试工作站", 1_700_000_000).unwrap();
        assert!(code.starts_with(PERMANENT_CODE_PREFIX));
        assert!(code.len() > 100, "permanent code should be long: {code}");
        assert!(is_valid_permanent_code(&code));
        assert!(is_valid_connection_code(&code));
        assert!(!is_valid_temporary_code(&code));
        assert!(!code.contains("MZ-TEST-01"));
        assert!(!code.contains("测试工作站"));
        let info = validate_permanent_code(&identity, "MZ-TEST-01", &code).unwrap();
        assert_eq!(info.device_id, "MZ-TEST-01");
        assert_eq!(info.device_name, "测试工作站");
        assert_eq!(info.issued_at, 1_700_000_000);
    }

    #[test]
    fn permanent_code_is_bound_to_device_identity_and_not_tamperable() {
        let identity = DeviceIdentity::generate().unwrap();
        let other_identity = DeviceIdentity::generate().unwrap();
        let code = seal_permanent_code(&identity, "MZ-TEST-01", "测试", 1_700_000_000).unwrap();
        assert!(open_permanent_code(&other_identity, &code).is_err());
        assert!(validate_permanent_code(&identity, "MZ-OTHER", &code).is_err());
        let mut tampered = code.clone().into_bytes();
        let last = tampered.len() - 1;
        // 修改密文/标签中的一个 base64url 字符。
        tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
        let tampered = String::from_utf8(tampered).unwrap();
        assert!(open_permanent_code(&identity, &tampered).is_err());
        assert!(open_permanent_code(&identity, "MZP1.not-valid").is_err());
        assert!(!is_valid_permanent_code("123456"));
    }

    #[test]
    fn permanent_code_is_persisted_and_reloaded() {
        let identity = DeviceIdentity::generate().unwrap();
        let path = temp_path("persist");
        let first =
            load_or_create_permanent_code(&path, &identity, "MZ-TEST-01", "测试机").unwrap();
        assert!(is_valid_permanent_code(&first));
        let second =
            load_or_create_permanent_code(&path, &identity, "MZ-TEST-01", "测试机").unwrap();
        assert_eq!(first, second);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn legacy_six_digit_permanent_code_file_is_migrated() {
        let identity = DeviceIdentity::generate().unwrap();
        let path = temp_path("migrate");
        fs::write(&path, "123456\n").unwrap();
        let migrated =
            load_or_create_permanent_code(&path, &identity, "MZ-TEST-01", "测试机").unwrap();
        assert!(is_valid_permanent_code(&migrated));
        assert_ne!(migrated, "123456");
        let reloaded =
            load_or_create_permanent_code(&path, &identity, "MZ-TEST-01", "测试机").unwrap();
        assert_eq!(migrated, reloaded);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn invalid_or_foreign_permanent_code_file_is_rejected() {
        let identity = DeviceIdentity::generate().unwrap();
        let path = temp_path("invalid");
        fs::write(&path, "abc").unwrap();
        assert!(load_or_create_permanent_code(&path, &identity, "MZ-TEST-01", "测试机").is_err());
        let foreign =
            seal_permanent_code(&DeviceIdentity::generate().unwrap(), "MZ-OTHER", "别的", 1)
                .unwrap();
        fs::write(&path, format!("{foreign}\n")).unwrap();
        assert!(load_or_create_permanent_code(&path, &identity, "MZ-TEST-01", "测试机").is_err());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
