//! 设备配对记录（T6.2）：按对端 Ed25519 公钥索引的已信任设备列表。
//!
//! 首次配对时两端通过 SAS 6 位确认码核对身份；用户确认“信任此设备”后记录对端公钥。
//! 后续会话若对端公钥已在配对记录中，仍会执行 SDP 指纹签名/验签，但可跳过 SAS 确认 UI。
//! 记录文件为 JSON（`version = 1`），只包含公钥与展示信息，不保存私钥或密码。

use crate::identity::decode_pubkey;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PAIRING_FILE_NAME: &str = "paired-devices.json";
pub const PAIRING_FILE_VERSION: u32 = 1;

/// 单个已配对设备记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedPeer {
    /// 对端 Ed25519 公钥（标准 Base64，与 `hello.pubkey` 等协议字段一致）。
    pub pubkey: String,
    pub name: String,
    /// 平台字符串：`windows` / `linux` / `android`。
    pub platform: String,
    /// 首次配对时的 SAS 6 位确认码；后续会话 SAS 随 DTLS 指纹变化，不覆盖该字段。
    pub first_sas: String,
    /// 首次配对时间（Unix 毫秒）。
    pub paired_at_ms: u64,
    /// 最近一次会话的 SAS 6 位确认码。
    pub last_sas: String,
    /// 最近一次会话时间（Unix 毫秒）。
    pub last_seen_at_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct PairingFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    peers: BTreeMap<String, PairedPeer>,
}

fn default_version() -> u32 {
    PAIRING_FILE_VERSION
}

#[derive(Debug, Default)]
struct PairingState {
    peers: BTreeMap<String, PairedPeer>,
}

/// 线程安全的配对记录存储（可克隆共享；`path` 为 `None` 时仅保存在内存中）。
#[derive(Clone, Debug)]
pub struct PairingStore {
    path: Option<PathBuf>,
    state: Arc<Mutex<PairingState>>,
}

impl PairingStore {
    /// 创建仅内存的配对记录（测试或临时会话使用，不落盘）。
    pub fn in_memory() -> Self {
        Self {
            path: None,
            state: Arc::new(Mutex::new(PairingState::default())),
        }
    }

    /// 打开配对记录文件；文件不存在时返回空记录，首次写入时创建目录与文件。
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let state = if path.exists() {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("读取配对记录失败: {}", path.display()))?;
            let file: PairingFile = serde_json::from_str(&text)
                .with_context(|| format!("解析配对记录失败: {}", path.display()))?;
            if file.version != PAIRING_FILE_VERSION {
                bail!(
                    "不支持的配对记录版本 {}（当前支持 {}）: {}",
                    file.version,
                    PAIRING_FILE_VERSION,
                    path.display()
                );
            }
            for (key, peer) in &file.peers {
                if key != &peer.pubkey {
                    bail!("配对记录键与公钥不一致: {key}");
                }
                decode_pubkey(&peer.pubkey)
                    .with_context(|| format!("配对记录包含无效公钥: {}", peer.pubkey))?;
            }
            PairingState { peers: file.peers }
        } else {
            PairingState::default()
        };
        Ok(Self {
            path: Some(path),
            state: Arc::new(Mutex::new(state)),
        })
    }

    /// 查询对端公钥是否已配对；已配对时返回记录副本。
    pub fn is_trusted(&self, pubkey: &str) -> Option<PairedPeer> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.peers.get(pubkey.trim()).cloned()
    }

    /// 列出全部已配对设备（按首次配对时间倒序）。
    pub fn list(&self) -> Vec<PairedPeer> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut peers: Vec<PairedPeer> = guard.peers.values().cloned().collect();
        peers.sort_by(|a, b| {
            b.paired_at_ms
                .cmp(&a.paired_at_ms)
                .then_with(|| a.pubkey.cmp(&b.pubkey))
        });
        peers
    }

    pub fn len(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .peers
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 记录/更新对端配对信息（使用当前时间）；返回 `true` 表示首次新增记录。
    pub fn trust_peer(&self, pubkey: &str, name: &str, platform: &str, sas: &str) -> Result<bool> {
        self.trust_peer_at(pubkey, name, platform, sas, now_unix_ms())
    }

    /// 与 [`trust_peer`](Self::trust_peer) 相同，但使用指定时间戳（便于测试）。
    pub fn trust_peer_at(
        &self,
        pubkey: &str,
        name: &str,
        platform: &str,
        sas: &str,
        now_ms: u64,
    ) -> Result<bool> {
        let key = pubkey.trim();
        decode_pubkey(key).context("无法记录无效公钥的配对信息")?;
        if sas.len() != 6 || !sas.bytes().all(|b| b.is_ascii_digit()) {
            bail!("SAS 确认码格式无效（需要 6 位数字）: {sas}");
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = guard.peers.clone();
        let is_new = match next.get_mut(key) {
            Some(peer) => {
                peer.name = name.to_string();
                peer.platform = platform.to_string();
                peer.last_sas = sas.to_string();
                peer.last_seen_at_ms = now_ms;
                false
            }
            None => {
                next.insert(
                    key.to_string(),
                    PairedPeer {
                        pubkey: key.to_string(),
                        name: name.to_string(),
                        platform: platform.to_string(),
                        first_sas: sas.to_string(),
                        paired_at_ms: now_ms,
                        last_sas: sas.to_string(),
                        last_seen_at_ms: now_ms,
                    },
                );
                true
            }
        };
        self.save_peers(&next)?;
        guard.peers = next;
        Ok(is_new)
    }

    /// 移除配对记录；返回是否存在并已删除。
    pub fn forget_peer(&self, pubkey: &str) -> Result<bool> {
        let key = pubkey.trim();
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = guard.peers.clone();
        let removed = next.remove(key).is_some();
        if removed {
            self.save_peers(&next)?;
            guard.peers = next;
        }
        Ok(removed)
    }

    fn save_peers(&self, peers: &BTreeMap<String, PairedPeer>) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("创建配对记录目录失败: {}", parent.display()))?;
            }
        }
        let file = PairingFile {
            version: PAIRING_FILE_VERSION,
            peers: peers.clone(),
        };
        let json = serde_json::to_string_pretty(&file).context("序列化配对记录失败")?;
        let tmp_path = tmp_path_for(path);
        fs::write(&tmp_path, format!("{json}\n"))
            .with_context(|| format!("写入配对记录失败: {}", tmp_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
        }
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
            }
        }
        fs::rename(&tmp_path, path)
            .with_context(|| format!("保存配对记录失败: {}", path.display()))?;
        Ok(())
    }
}

fn tmp_path_for(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

/// 当前 Unix 毫秒时间戳。
pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// 默认配对记录路径：Windows `%LOCALAPPDATA%\CatClawRemote\pairing\paired-devices.json`，
/// 其他平台 `~/.config/catclaw-remote/pairing/paired-devices.json`。
pub fn default_pairing_path() -> PathBuf {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local)
            .join("CatClawRemote")
            .join("pairing")
            .join(PAIRING_FILE_NAME);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("catclaw-remote")
            .join("pairing")
            .join(PAIRING_FILE_NAME);
    }
    PathBuf::from(".mz-pairing").join(PAIRING_FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::DeviceIdentity;

    fn temp_pairing_path() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("mz-pairing-test-{}-{nanos}", std::process::id()))
            .join(PAIRING_FILE_NAME)
    }

    #[test]
    fn pairing_record_persists_across_reload_and_updates_last_seen() {
        let path = temp_pairing_path();
        let peer_a = DeviceIdentity::from_seed([3u8; 32]).unwrap();
        let peer_b = DeviceIdentity::from_seed([4u8; 32]).unwrap();
        let store = PairingStore::open(&path).unwrap();
        assert!(store.is_empty());
        assert!(store.is_trusted(&peer_a.pubkey_base64()).is_none());

        assert!(store
            .trust_peer_at(
                &peer_a.pubkey_base64(),
                "办公室电脑",
                "windows",
                "123456",
                1000
            )
            .unwrap());
        assert!(store.is_trusted(&peer_a.pubkey_base64()).is_some());
        assert!(!store
            .trust_peer_at(
                &peer_a.pubkey_base64(),
                "办公室电脑-改名",
                "windows",
                "654321",
                2000
            )
            .unwrap());
        assert!(store
            .trust_peer_at(
                &peer_b.pubkey_base64(),
                "我的手机",
                "android",
                "111222",
                3000
            )
            .unwrap());

        // 重新打开文件：记录仍在，first_sas/paired_at 不因后续会话 SAS 变化而改变。
        let reloaded = PairingStore::open(&path).unwrap();
        assert_eq!(reloaded.len(), 2);
        let record = reloaded.is_trusted(&peer_a.pubkey_base64()).unwrap();
        assert_eq!(record.name, "办公室电脑-改名");
        assert_eq!(record.platform, "windows");
        assert_eq!(record.first_sas, "123456");
        assert_eq!(record.paired_at_ms, 1000);
        assert_eq!(record.last_sas, "654321");
        assert_eq!(record.last_seen_at_ms, 2000);
        let list = reloaded.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].pubkey, peer_b.pubkey_base64());

        // 忘记设备后记录移除并落盘。
        assert!(reloaded.forget_peer(&peer_a.pubkey_base64()).unwrap());
        assert!(!reloaded.forget_peer(&peer_a.pubkey_base64()).unwrap());
        let after_forget = PairingStore::open(&path).unwrap();
        assert!(after_forget.is_trusted(&peer_a.pubkey_base64()).is_none());
        assert!(after_forget.is_trusted(&peer_b.pubkey_base64()).is_some());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn pairing_record_rejects_invalid_inputs_and_corrupt_files() {
        let store = PairingStore::in_memory();
        assert!(store
            .trust_peer("LAN-POC-HOST-PUBKEY", "x", "windows", "123456")
            .is_err());
        let peer = DeviceIdentity::from_seed([5u8; 32]).unwrap();
        assert!(store
            .trust_peer(&peer.pubkey_base64(), "x", "linux", "12345")
            .is_err());
        assert!(store
            .trust_peer(&peer.pubkey_base64(), "x", "linux", "abcdef")
            .is_err());
        assert_eq!(store.len(), 0);

        let path = temp_pairing_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "not-json").unwrap();
        assert!(PairingStore::open(&path).is_err());
        fs::write(&path, r#"{"version":99,"peers":{}}"#).unwrap();
        assert!(PairingStore::open(&path).is_err());
        fs::write(
            &path,
            r#"{"version":1,"peers":{"AAAA":{"pubkey":"AAAA","name":"x","platform":"linux","first_sas":"123456","paired_at_ms":1,"last_sas":"123456","last_seen_at_ms":1}}}"#,
        )
        .unwrap();
        assert!(PairingStore::open(&path).is_err());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn in_memory_store_is_shared_between_clones() {
        let clone = PairingStore::in_memory();
        let peer = DeviceIdentity::from_seed([6u8; 32]).unwrap();
        let shared = clone.clone();
        assert!(shared
            .trust_peer_at(&peer.pubkey_base64(), "手机", "android", "000123", 42)
            .unwrap());
        assert!(clone.is_trusted(&peer.pubkey_base64()).is_some());
        assert!(clone.forget_peer(&peer.pubkey_base64()).unwrap());
        assert!(shared.is_empty());
    }
}
