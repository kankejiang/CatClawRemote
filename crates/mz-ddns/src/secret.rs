//! DDNS 凭证存储：Windows DPAPI 加密文件；Linux 0600 文件回退；测试用内存存储。
//!
//! 配置文件中只保存 `credential_name`，真实 Token / TSIG 密钥不写入配置、不进入 `Debug` 输出。

use crate::config::default_ddns_dir;
use anyhow::{bail, Context, Result};
#[cfg(windows)]
use base64::Engine as _;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 同步凭证存储接口（名称 → 明文密钥）。
pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>>;
    fn set(&self, name: &str, value: &str) -> Result<()>;
    fn delete(&self, name: &str) -> Result<bool>;
}

/// 内存凭证存储（单元测试/集成测试）。
#[derive(Clone, Default)]
pub struct MemorySecretStore {
    entries: Arc<Mutex<BTreeMap<String, String>>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_secret(self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.into(), value.into());
        self
    }

    pub fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl fmt::Debug for MemorySecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemorySecretStore")
            .field("entries", &self.len())
            .finish()
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned())
    }

    fn set(&self, name: &str, value: &str) -> Result<()> {
        validate_name(name)?;
        validate_value(value)?;
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), value.to_string());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<bool> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name)
            .is_some())
    }
}

/// 纯文本 JSON 凭证文件（Linux 回退；Unix 权限 0600；Windows 默认改用 [`DpapiSecretStore`]）。
pub struct FileSecretStore {
    path: PathBuf,
}

impl FileSecretStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn load_map(&self) -> Result<BTreeMap<String, String>> {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }
        let raw = fs::read_to_string(&self.path)
            .with_context(|| format!("读取凭证文件失败: {}", self.path.display()))?;
        if raw.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_str(&raw)
            .with_context(|| format!("解析凭证文件失败: {}", self.path.display()))
    }

    fn save_map(&self, map: &BTreeMap<String, String>) -> Result<()> {
        let json = serde_json::to_string_pretty(map).context("序列化凭证文件失败")?;
        write_private_json(&self.path, &format!("{json}\n"))
    }
}

impl fmt::Debug for FileSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSecretStore")
            .field("path", &self.path)
            .finish()
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, name: &str) -> Result<Option<String>> {
        Ok(self.load_map()?.remove(name))
    }

    fn set(&self, name: &str, value: &str) -> Result<()> {
        validate_name(name)?;
        validate_value(value)?;
        let mut map = self.load_map()?;
        map.insert(name.to_string(), value.to_string());
        self.save_map(&map)
    }

    fn delete(&self, name: &str) -> Result<bool> {
        let mut map = self.load_map()?;
        let removed = map.remove(name).is_some();
        if removed {
            self.save_map(&map)?;
        }
        Ok(removed)
    }
}

/// Windows DPAPI 加密凭证文件：每个条目用当前 Windows 用户作用域加密后以 Base64 保存。
#[cfg(windows)]
pub struct DpapiSecretStore {
    path: PathBuf,
}

#[cfg(windows)]
impl DpapiSecretStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn load_map(&self) -> Result<BTreeMap<String, String>> {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }
        let raw = fs::read_to_string(&self.path)
            .with_context(|| format!("读取 DPAPI 凭证文件失败: {}", self.path.display()))?;
        if raw.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_str(&raw)
            .with_context(|| format!("解析 DPAPI 凭证文件失败: {}", self.path.display()))
    }

    fn save_map(&self, map: &BTreeMap<String, String>) -> Result<()> {
        let json = serde_json::to_string_pretty(map).context("序列化 DPAPI 凭证文件失败")?;
        write_private_json(&self.path, &format!("{json}\n"))
    }
}

#[cfg(windows)]
impl fmt::Debug for DpapiSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DpapiSecretStore")
            .field("path", &self.path)
            .finish()
    }
}

#[cfg(windows)]
impl SecretStore for DpapiSecretStore {
    fn get(&self, name: &str) -> Result<Option<String>> {
        let Some(encoded) = self.load_map()?.remove(name) else {
            return Ok(None);
        };
        let blob = base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .context("DPAPI 凭证不是有效 Base64")?;
        let plain = dpapi_unprotect(&blob).context("DPAPI 解密凭证失败")?;
        String::from_utf8(plain)
            .map(Some)
            .context("DPAPI 解密后的凭证不是有效 UTF-8")
    }

    fn set(&self, name: &str, value: &str) -> Result<()> {
        validate_name(name)?;
        validate_value(value)?;
        let blob = dpapi_protect(value.as_bytes()).context("DPAPI 加密凭证失败")?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(blob);
        let mut map = self.load_map()?;
        map.insert(name.to_string(), encoded);
        self.save_map(&map)
    }

    fn delete(&self, name: &str) -> Result<bool> {
        let mut map = self.load_map()?;
        let removed = map.remove(name).is_some();
        if removed {
            self.save_map(&map)?;
        }
        Ok(removed)
    }
}

/// 平台默认凭证存储：Windows 使用 DPAPI 加密文件，其他平台使用 0600 权限文件。
#[cfg(windows)]
pub type DefaultSecretStore = DpapiSecretStore;
#[cfg(not(windows))]
pub type DefaultSecretStore = FileSecretStore;

/// 打开指定路径的平台默认凭证存储（Windows DPAPI 加密，其他平台 0600 文件）。
pub fn secret_store_at(path: impl Into<PathBuf>) -> DefaultSecretStore {
    #[cfg(windows)]
    {
        DpapiSecretStore::open(path)
    }
    #[cfg(not(windows))]
    {
        FileSecretStore::open(path)
    }
}

/// 打开默认凭证存储（`.../ddns/secrets.json`）。
pub fn default_secret_store() -> Result<DefaultSecretStore> {
    let path = default_secrets_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("创建凭证目录失败: {}", parent.display()))?;
    }
    Ok(secret_store_at(path))
}

pub fn default_secrets_path() -> PathBuf {
    default_ddns_dir().join("secrets.json")
}

fn validate_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        bail!("凭证名称不能为空");
    }
    if name.chars().any(|c| c.is_control()) {
        bail!("凭证名称不能包含控制字符");
    }
    Ok(())
}

fn validate_value(value: &str) -> Result<()> {
    if value.trim().is_empty() {
        bail!("凭证值不能为空");
    }
    Ok(())
}

fn write_private_json(path: &Path, contents: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建凭证目录失败: {}", parent.display()))?;
        }
    }
    let tmp = tmp_path_for(path);
    fs::write(&tmp, contents).with_context(|| format!("写入凭证文件失败: {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    #[cfg(windows)]
    {
        if path.exists() {
            let _ = fs::remove_file(path);
        }
    }
    fs::rename(&tmp, path).with_context(|| format!("保存凭证文件失败: {}", path.display()))?;
    Ok(())
}

pub(crate) fn tmp_path_for(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).context("凭证过长")?,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` 指向本次调用期间有效的 `plain`；`output` 为 Windows 分配的输出缓冲区，
    // 调用成功后用 `LocalFree` 释放。
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        bail!(
            "CryptProtectData 失败（错误码 {}）",
            std::io::Error::last_os_error()
        );
    }
    let result = if output.pbData.is_null() {
        Vec::new()
    } else {
        // SAFETY: 成功返回时 `pbData` 指向 `cbData` 字节的有效缓冲区。
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec()
    };
    if !output.pbData.is_null() {
        // SAFETY: `pbData` 由 DPAPI 分配，必须用 `LocalFree` 释放。
        unsafe { LocalFree(output.pbData as _) };
    }
    Ok(result)
}

#[cfg(windows)]
fn dpapi_unprotect(blob: &[u8]) -> Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(blob.len()).context("密文过长")?,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` 指向本次调用期间有效的 `blob`；`output` 为 Windows 分配的输出缓冲区，
    // 调用成功后用 `LocalFree` 释放。
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        bail!(
            "CryptUnprotectData 失败（错误码 {}）",
            std::io::Error::last_os_error()
        );
    }
    let result = if output.pbData.is_null() {
        Vec::new()
    } else {
        // SAFETY: 成功返回时 `pbData` 指向 `cbData` 字节的有效缓冲区。
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec()
    };
    if !output.pbData.is_null() {
        // SAFETY: `pbData` 由 DPAPI 分配，必须用 `LocalFree` 释放。
        unsafe { LocalFree(output.pbData as _) };
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrip_and_debug_hides_values() {
        let store = MemorySecretStore::new().with_secret("k", "super-secret");
        assert_eq!(store.get("k").unwrap().as_deref(), Some("super-secret"));
        let debug = format!("{store:?}");
        assert!(!debug.contains("super-secret"));
        assert!(store.delete("k").unwrap());
        assert!(store.get("k").unwrap().is_none());
        assert!(!store.delete("k").unwrap());
    }

    #[test]
    fn file_store_roundtrip_and_delete() {
        let dir = std::env::temp_dir().join(format!("mz-ddns-secret-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("secrets.json");
        let store = FileSecretStore::open(&path);
        assert!(store.get("a").unwrap().is_none());
        store.set("a", "value-1").unwrap();
        store.set("b", "value-2").unwrap();
        assert_eq!(store.get("a").unwrap().as_deref(), Some("value-1"));
        assert_eq!(store.get("b").unwrap().as_deref(), Some("value-2"));
        assert!(store.delete("a").unwrap());
        assert!(store.get("a").unwrap().is_none());
        assert_eq!(store.get("b").unwrap().as_deref(), Some("value-2"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_empty_values_and_names() {
        let dir = std::env::temp_dir().join(format!("mz-ddns-secret-empty-{}", std::process::id()));
        let store = FileSecretStore::open(dir.join("secrets.json"));
        assert!(store.set("", "x").is_err());
        assert!(store.set("k", "   ").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_store_encrypts_at_rest_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!("mz-ddns-dpapi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("secrets.json");
        let store = DpapiSecretStore::open(&path);
        store.set("token", "plain-token-value-123").unwrap();
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("plain-token-value-123"));
        assert_eq!(
            store.get("token").unwrap().as_deref(),
            Some("plain-token-value-123")
        );
        assert!(store.delete("token").unwrap());
        assert!(store.get("token").unwrap().is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
