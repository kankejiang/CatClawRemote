//! 本机被控端实时连接状态文件。
//!
//! 被控端 CLI 启动成功后把设备码、局域网/直连地址、永久连接码与本次临时连接码写入本机
//! 用户配置目录（Unix 0600），并在正常退出时清理；桌面端「本机被控」页读取该文件展示
//! 真实连接码。状态文件只在同一台电脑本机使用，不通过网络发送。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::REDACTED_SECRET;

/// 当前状态文件版本。
pub const HOST_STATE_VERSION: u32 = 1;

/// 被控端启动后发布的实时连接状态。
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostRuntimeState {
    pub version: u32,
    pub pid: u32,
    pub device_id: String,
    pub name: String,
    pub platform: String,
    pub lan_ws_url: String,
    #[serde(default)]
    pub direct_ws_url: Option<String>,
    #[serde(default)]
    pub tls_fingerprint: Option<String>,
    /// 永久连接码（`MZP1.` 加密长令牌；旧版可能为 6 位数字）。
    pub permanent_code: String,
    /// 本次启动的 6 位临时连接码。
    pub temporary_code: String,
    /// 状态发布时间（Unix 毫秒）。
    pub started_at_ms: u64,
}

impl fmt::Debug for HostRuntimeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostRuntimeState")
            .field("version", &self.version)
            .field("pid", &self.pid)
            .field("device_id", &self.device_id)
            .field("name", &self.name)
            .field("platform", &self.platform)
            .field("lan_ws_url", &self.lan_ws_url)
            .field("direct_ws_url", &self.direct_ws_url)
            .field("tls_fingerprint", &self.tls_fingerprint)
            .field("permanent_code", &REDACTED_SECRET)
            .field("temporary_code", &REDACTED_SECRET)
            .field("started_at_ms", &self.started_at_ms)
            .finish()
    }
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// 默认状态文件路径（可用 `CATCLAW_HOST_STATE_FILE` 覆盖）。
pub fn default_host_state_path() -> PathBuf {
    if let Ok(path) = std::env::var("CATCLAW_HOST_STATE_FILE") {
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
                .join("host-state.json");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg)
                .join("catclaw-remote")
                .join("host-state.json");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("catclaw-remote")
                .join("host-state.json");
        }
    }
    PathBuf::from(".catclaw-host-state.json")
}

/// 写入状态文件（临时文件 + 替换，Unix 0600）。
pub fn write_host_state_at(path: &Path, state: &HostRuntimeState) -> Result<()> {
    if state.version != HOST_STATE_VERSION {
        bail!("不支持的状态文件版本：{}", state.version);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建被控状态目录失败：{}", parent.display()))?;
        }
    }
    let json = serde_json::to_vec_pretty(state).context("序列化被控状态失败")?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, json).with_context(|| format!("写入被控状态失败：{}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    #[cfg(windows)]
    {
        // Windows 的 rename 不能覆盖已存在目标，先移除旧文件（失败可忽略）。
        let _ = fs::remove_file(path);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err).with_context(|| format!("更新被控状态失败：{}", path.display()));
    }
    Ok(())
}

/// 读取并校验状态文件；文件不存在或损坏返回 `None`。
pub fn read_host_state_at(path: &Path) -> Option<HostRuntimeState> {
    let raw = fs::read(path).ok()?;
    let state: HostRuntimeState = serde_json::from_slice(&raw).ok()?;
    if state.version != HOST_STATE_VERSION
        || state.pid == 0
        || state.device_id.is_empty()
        || state.permanent_code.is_empty()
        || state.temporary_code.is_empty()
    {
        return None;
    }
    Some(state)
}

/// 仅当状态文件属于指定进程时删除，避免旧进程清理掉新进程发布的状态。
pub fn clear_host_state_if_pid(path: &Path, pid: u32) {
    if let Some(current) = read_host_state_at(path) {
        if current.pid == pid {
            let _ = fs::remove_file(path);
        }
    }
}

/// 正常退出（Drop）时自动清理状态文件的 RAII 守卫。
pub struct HostStateGuard {
    path: PathBuf,
    pid: u32,
}

impl HostStateGuard {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for HostStateGuard {
    fn drop(&mut self) {
        clear_host_state_if_pid(&self.path, self.pid);
    }
}

/// 发布状态到默认路径并返回退出清理守卫。
pub fn publish_host_state(state: &HostRuntimeState) -> Result<HostStateGuard> {
    let path = default_host_state_path();
    write_host_state_at(&path, state)?;
    Ok(HostStateGuard {
        path,
        pid: state.pid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(pid: u32) -> HostRuntimeState {
        HostRuntimeState {
            version: HOST_STATE_VERSION,
            pid,
            device_id: "MZ-TEST-01".to_string(),
            name: "测试工作站".to_string(),
            platform: "windows".to_string(),
            lan_ws_url: "ws://127.0.0.1:8080/ws".to_string(),
            direct_ws_url: None,
            tls_fingerprint: None,
            permanent_code: "MZP1.abcdef".to_string(),
            temporary_code: "123456".to_string(),
            started_at_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn state_roundtrip_and_debug_redacts_codes() {
        let dir = std::env::temp_dir().join(format!("catclaw-host-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("host-state.json");
        let value = state(4321);
        write_host_state_at(&path, &value).unwrap();
        assert_eq!(read_host_state_at(&path), Some(value.clone()));
        let debug = format!("{value:?}");
        assert!(!debug.contains("MZP1.abcdef"));
        assert!(!debug.contains("123456"));
        assert!(debug.contains(REDACTED_SECRET));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn guard_removes_state_only_for_own_pid() {
        let dir =
            std::env::temp_dir().join(format!("catclaw-host-state-guard-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("host-state.json");
        write_host_state_at(&path, &state(100)).unwrap();
        clear_host_state_if_pid(&path, 200);
        assert!(read_host_state_at(&path).is_some());
        clear_host_state_if_pid(&path, 100);
        assert!(read_host_state_at(&path).is_none());
        // 新进程覆盖旧状态后，旧守卫不会删除新状态。
        write_host_state_at(&path, &state(100)).unwrap();
        {
            let _guard = HostStateGuard {
                path: path.clone(),
                pid: 100,
            };
            write_host_state_at(&path, &state(300)).unwrap();
        }
        assert_eq!(read_host_state_at(&path).map(|s| s.pid), Some(300));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_incomplete_state_is_rejected() {
        let dir =
            std::env::temp_dir().join(format!("catclaw-host-state-corrupt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("host-state.json");
        fs::write(&path, b"not json").unwrap();
        assert!(read_host_state_at(&path).is_none());
        let mut incomplete = state(1);
        incomplete.temporary_code.clear();
        fs::write(&path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
        assert!(read_host_state_at(&path).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
