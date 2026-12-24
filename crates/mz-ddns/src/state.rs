//! DDNS 状态持久化：记录最近一次成功更新的公网地址，用于“变化才更新”与重启后避免重复更新。

use crate::secret::tmp_path_for;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const STATE_VERSION: u32 = 1;

/// DDNS 状态文件内容（不含任何凭证）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DdnsState {
    #[serde(default = "default_version")]
    pub version: u32,
    pub provider: String,
    pub domain: String,
    #[serde(default)]
    pub ipv4: Option<Ipv4Addr>,
    #[serde(default)]
    pub ipv6: Option<Ipv6Addr>,
    /// 最近一次成功更新（或确认一致）的 Unix 毫秒时间。
    #[serde(default)]
    pub updated_at_ms: u64,
    /// 最近一次检查的 Unix 毫秒时间。
    #[serde(default)]
    pub last_checked_at_ms: u64,
}

fn default_version() -> u32 {
    STATE_VERSION
}

impl DdnsState {
    pub fn empty(provider: &str, domain: &str) -> Self {
        Self {
            version: STATE_VERSION,
            provider: provider.to_string(),
            domain: domain.to_string(),
            ipv4: None,
            ipv6: None,
            updated_at_ms: 0,
            last_checked_at_ms: 0,
        }
    }

    /// 加载状态；文件不存在返回 `None`；损坏/版本不符/provider 或 domain 不匹配返回错误。
    pub fn load(path: &Path, provider: &str, domain: &str) -> Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("读取 DDNS 状态文件失败: {}", path.display()))?;
        let state: Self = serde_json::from_str(&raw)
            .with_context(|| format!("解析 DDNS 状态文件失败: {}", path.display()))?;
        if state.version != STATE_VERSION {
            bail!(
                "DDNS 状态文件版本不受支持: {}（期望 {STATE_VERSION}）",
                state.version
            );
        }
        if state.provider != provider || state.domain != domain {
            bail!(
                "DDNS 状态文件属于 {}:{}，与当前配置 {}:{} 不匹配",
                state.provider,
                state.domain,
                provider,
                domain
            );
        }
        Ok(Some(state))
    }

    /// 原子保存状态文件（Unix 0600）。
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("创建 DDNS 状态目录失败: {}", parent.display()))?;
            }
        }
        let json = serde_json::to_string_pretty(self).context("序列化 DDNS 状态失败")?;
        let tmp = tmp_path_for(path);
        fs::write(&tmp, format!("{json}\n"))
            .with_context(|| format!("写入 DDNS 状态临时文件失败: {}", tmp.display()))?;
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
        fs::rename(&tmp, path)
            .with_context(|| format!("保存 DDNS 状态失败: {}", path.display()))?;
        Ok(())
    }

    pub fn has_address(&self) -> bool {
        self.ipv4.is_some() || self.ipv6.is_some()
    }
}

/// 当前 Unix 毫秒时间戳。
pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn default_state_path(config: &crate::config::DdnsConfig) -> PathBuf {
    config.state_path()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("mz-ddns-state-{}-{tag}", std::process::id()))
            .join("state.json")
    }

    #[test]
    fn roundtrips_and_validates_identity() {
        let path = temp_path("roundtrip");
        let _ = fs::remove_dir_all(path.parent().unwrap());
        let mut state = DdnsState::empty("cloudflare", "pc.example.com");
        state.ipv4 = Some("203.0.113.10".parse().unwrap());
        state.ipv6 = Some("2001:db8::10".parse().unwrap());
        state.updated_at_ms = 123;
        state.save(&path).unwrap();
        let loaded = DdnsState::load(&path, "cloudflare", "pc.example.com")
            .unwrap()
            .unwrap();
        assert_eq!(loaded, state);
        assert!(DdnsState::load(&path, "cloudflare", "other.example.com").is_err());
        assert!(DdnsState::load(&path, "duckdns", "pc.example.com").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rejects_corrupt_and_unknown_version_state() {
        let path = temp_path("corrupt");
        let _ = fs::remove_dir_all(path.parent().unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "not json").unwrap();
        assert!(DdnsState::load(&path, "cloudflare", "pc.example.com").is_err());
        fs::write(
            &path,
            r#"{"version":99,"provider":"cloudflare","domain":"pc.example.com"}"#,
        )
        .unwrap();
        assert!(DdnsState::load(&path, "cloudflare", "pc.example.com").is_err());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
