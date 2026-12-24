//! 猫爪远程共享核心：协议类型、信令信封与会话基础类型。
//!
//! 详细协议见 `docs/protocol.md`。当前实现覆盖 P0/T1.1 所需的信封、`hello`、
//! `hello_ack`、`heartbeat`、`heartbeat_ack` 与 `error`。

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

pub mod audio;
pub mod connection_code;
pub mod file;
pub mod host_state;
pub mod identity;
pub mod image;
pub mod pairing;
pub mod resolver;
pub mod stream;

/// 当前信令协议版本。
pub const PROTOCOL_VERSION: &str = "0.1";

/// `Debug` / 日志输出中替代密码、凭证等敏感值的占位符。
pub const REDACTED_SECRET: &str = "<redacted>";

/// 统一错误码（对应协议文档 2.3）。
pub mod error_codes {
    pub const BAD_REQUEST: &str = "bad_request";
    pub const UNSUPPORTED_VERSION: &str = "unsupported_version";
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const RATE_LIMITED: &str = "rate_limited";
    pub const PEER_OFFLINE: &str = "peer_offline";
    pub const NOT_IMPLEMENTED: &str = "not_implemented";
    pub const INTERNAL: &str = "internal";
}

/// 设备角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Host,
    Controller,
}

/// 平台标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Linux,
    Android,
}

impl Platform {
    /// 小写协议/配对记录字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Platform::Windows => "windows",
            Platform::Linux => "linux",
            Platform::Android => "android",
        }
    }
}

/// 信令信封（对应协议文档第 1 节）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub v: String,
    #[serde(rename = "type")]
    pub msg_type: String,
    pub id: String,
    pub ts: u64,
    pub payload: Value,
}

impl Envelope {
    /// 使用当前协议版本构造信封，并把 payload 序列化为 JSON。
    pub fn new<T: Serialize>(
        msg_type: impl Into<String>,
        id: impl Into<String>,
        ts: u64,
        payload: &T,
    ) -> Result<Self, serde_json::Error> {
        Ok(Self {
            v: PROTOCOL_VERSION.to_string(),
            msg_type: msg_type.into(),
            id: id.into(),
            ts,
            payload: serde_json::to_value(payload)?,
        })
    }

    /// 从 JSON 文本解析信封。
    pub fn parse(input: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(input)
    }

    /// 把 `payload` 反序列化为具体消息类型。
    pub fn payload_as<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_value(self.payload.clone())
    }

    /// 校验协议版本是否为当前版本。
    pub fn is_supported_version(&self) -> bool {
        self.v == PROTOCOL_VERSION
    }
}

/// `hello` 消息 payload（客户端 → 信令服务）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloPayload {
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub name: String,
    pub platform: Platform,
    pub pubkey: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// P2 直连模式为 `Some("direct")`；默认模式省略。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// `hello_ack` 消息 payload（信令服务 → 客户端）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloAckPayload {
    pub session_id: String,
    pub server_time: u64,
}

/// `heartbeat_ack` 消息 payload。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatAckPayload {
    pub server_time: u64,
}

/// `error` 消息 payload。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_id: Option<String>,
}

/// 主控端信息（`connect_request.controller` / `incoming_connection.controller`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControllerInfo {
    pub name: String,
    pub platform: Platform,
    pub pubkey: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

/// 对端信息（`session_started.peer`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerInfo {
    pub name: String,
    pub platform: Platform,
    pub pubkey: String,
}

/// ICE 服务器配置（STUN/TURN）。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

impl fmt::Debug for IceServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IceServer")
            .field("urls", &self.urls)
            .field("username", &self.username)
            .field(
                "credential",
                &self.credential.as_deref().map(|_| REDACTED_SECRET),
            )
            .finish()
    }
}

/// `host_register`（被控端 → 信令）。
///
/// `one_time_password_hash` 仍为兼容旧服务端字段，新被控端用它承载**临时连接码**哈希；
/// `permanent_code_hash` 为永久连接码哈希（`None` 表示旧被控端，按旧的临时密码语义处理）。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRegisterPayload {
    pub device_id: String,
    pub name: String,
    pub one_time_password_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permanent_code_hash: Option<String>,
    #[serde(default)]
    pub allow_unattended: bool,
}

impl fmt::Debug for HostRegisterPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostRegisterPayload")
            .field("device_id", &self.device_id)
            .field("name", &self.name)
            .field("one_time_password_hash", &REDACTED_SECRET)
            .field("permanent_code_hash", &REDACTED_SECRET)
            .field("allow_unattended", &self.allow_unattended)
            .finish()
    }
}

/// `host_registered`（信令 → 被控端）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRegisteredPayload {
    pub device_id: String,
    pub expires_at: u64,
}

/// `connect_request`（主控 → 信令）。
///
/// `target_device_id` 可以为空：此时信令在当前网关只有一台在线被控端时自动解析目标主机
/// （IP + 连接码直连模式）；多台在线时返回 `device_id_required`。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectRequestPayload {
    pub target_device_id: String,
    pub password: String,
    pub controller: ControllerInfo,
}

impl fmt::Debug for ConnectRequestPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectRequestPayload")
            .field("target_device_id", &self.target_device_id)
            .field("password", &REDACTED_SECRET)
            .field("controller", &self.controller)
            .finish()
    }
}

/// `incoming_connection`（信令 → 被控端）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingConnectionPayload {
    pub session_id: String,
    pub controller: ControllerInfo,
    pub password_ok: bool,
}

/// `connection_accepted`（被控端 → 信令）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionAcceptedPayload {
    pub session_id: String,
    #[serde(default = "default_true")]
    pub allow_clipboard: bool,
    #[serde(default = "default_true")]
    pub allow_file: bool,
}

fn default_true() -> bool {
    true
}

/// `connection_rejected`（被控端 → 信令）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionRejectedPayload {
    pub session_id: String,
    pub reason: String,
}

/// `connect_failed`（信令 → 主控）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectFailedPayload {
    pub reason: String,
}

/// `session_started`（信令 → 双方）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStartedPayload {
    pub session_id: String,
    pub peer: PeerInfo,
    pub ice_servers: Vec<IceServer>,
}

/// `offer` / `answer`（双方 ↔ 信令 ↔ 对端）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdpPayload {
    pub session_id: String,
    pub sdp: String,
    pub fingerprint_sig: String,
}

/// `ice_candidate`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IceCandidatePayload {
    pub session_id: String,
    pub candidate: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
}

/// `ice_gathering_done`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IceGatheringDonePayload {
    pub session_id: String,
}

/// `session_end`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEndPayload {
    pub session_id: String,
    pub reason: String,
}

/// `turn_credentials`（信令 → 客户端，T1.4 起使用）。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnCredentialsPayload {
    pub urls: Vec<String>,
    pub username: String,
    pub credential: String,
    pub ttl_sec: u64,
}

impl fmt::Debug for TurnCredentialsPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TurnCredentialsPayload")
            .field("urls", &self.urls)
            .field("username", &self.username)
            .field("credential", &REDACTED_SECRET)
            .field("ttl_sec", &self.ttl_sec)
            .finish()
    }
}

/// `turn_refresh`（客户端 → 信令，刷新会话的 TURN 短期凭证）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnRefreshPayload {
    pub session_id: String,
}

/// 一次性密码哈希：`SHA-256(device_id + ":" + password)` 的小写十六进制。
///
/// 服务端只保存该哈希；主控端发来的明文密码用同样方式计算后做恒定时间比较。
pub fn hash_one_time_password(device_id: &str, password: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(device_id.as_bytes());
    hasher.update(b":");
    hasher.update(password.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// 恒定时间比较两个哈希字符串，避免明显的时序泄漏。
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.as_bytes().iter().zip(b.as_bytes().iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 校验明文密码是否与保存的哈希匹配。
pub fn verify_one_time_password(device_id: &str, password: &str, expected_hash: &str) -> bool {
    constant_time_eq(&hash_one_time_password(device_id, password), expected_hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn envelope_roundtrip() {
        let hello = HelloPayload {
            role: Role::Controller,
            device_id: None,
            name: "我的手机".to_string(),
            platform: Platform::Android,
            pubkey: "BASE64".to_string(),
            capabilities: vec!["h264".to_string()],
            mode: None,
        };
        let env = Envelope::new("hello", "id-1", 1_798_000_000_000, &hello).unwrap();
        let text = serde_json::to_string(&env).unwrap();
        let parsed = Envelope::parse(&text).unwrap();
        assert_eq!(parsed.v, PROTOCOL_VERSION);
        assert_eq!(parsed.msg_type, "hello");
        assert!(parsed.is_supported_version());
        let back: HelloPayload = parsed.payload_as().unwrap();
        assert_eq!(back, hello);
    }

    #[test]
    fn serializes_role_and_platform_lowercase() {
        let value = json!({
            "role": "host",
            "name": "办公室电脑",
            "platform": "windows",
            "pubkey": "BASE64"
        });
        let hello: HelloPayload = serde_json::from_value(value).unwrap();
        assert_eq!(hello.role, Role::Host);
        assert_eq!(hello.platform, Platform::Windows);
        assert!(hello.device_id.is_none());
        assert!(hello.capabilities.is_empty());
    }

    #[test]
    fn serializes_linux_platform_lowercase() {
        let hello = HelloPayload {
            role: Role::Host,
            device_id: Some("MZ-LINUX".to_string()),
            name: "Linux 工作站".to_string(),
            platform: Platform::Linux,
            pubkey: "PUB".to_string(),
            capabilities: vec!["datachannel".to_string()],
            mode: Some("direct".to_string()),
        };
        let value = serde_json::to_value(&hello).unwrap();
        assert_eq!(value["platform"], "linux");
        let back: HelloPayload = serde_json::from_value(value).unwrap();
        assert_eq!(back.platform, Platform::Linux);
    }

    #[test]
    fn rejects_unknown_platform() {
        let value = json!({
            "role": "controller",
            "name": "x",
            "platform": "ios",
            "pubkey": "BASE64"
        });
        assert!(serde_json::from_value::<HelloPayload>(value).is_err());
    }

    #[test]
    fn unsupported_version_is_detected() {
        let env =
            Envelope::parse(r#"{"v":"0.0","type":"hello","id":"1","ts":0,"payload":{}}"#).unwrap();
        assert!(!env.is_supported_version());
    }

    #[test]
    fn one_time_password_hash_is_stable_and_verifiable() {
        let hash = hash_one_time_password("MZ-123456", "123456");
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(hash, hash_one_time_password("MZ-123456", "123456"));
        assert_ne!(hash, hash_one_time_password("MZ-123456", "654321"));
        assert_ne!(hash, hash_one_time_password("MZ-654321", "123456"));
        assert!(verify_one_time_password("MZ-123456", "123456", &hash));
        assert!(!verify_one_time_password(
            "MZ-123456",
            "123456",
            &hash[..63]
        ));
        assert!(!verify_one_time_password("MZ-123456", "wrong", &hash));
    }

    #[test]
    fn session_started_payload_roundtrip() {
        let payload = SessionStartedPayload {
            session_id: "s1".to_string(),
            peer: PeerInfo {
                name: "办公室电脑".to_string(),
                platform: Platform::Windows,
                pubkey: "PUB".to_string(),
            },
            ice_servers: vec![IceServer {
                urls: vec!["stun:stun.cloudflare.com:3478".to_string()],
                username: None,
                credential: None,
            }],
        };
        let env = Envelope::new("session_started", "i1", 1, &payload).unwrap();
        let text = serde_json::to_string(&env).unwrap();
        let back: SessionStartedPayload = Envelope::parse(&text).unwrap().payload_as().unwrap();
        assert_eq!(back, payload);
        let value: serde_json::Value = serde_json::to_value(&env).unwrap();
        assert!(value["payload"]["ice_servers"][0].get("username").is_none());
    }

    #[test]
    fn sensitive_payload_debug_is_redacted() {
        let request = ConnectRequestPayload {
            target_device_id: "MZ-123".to_string(),
            password: "123456".to_string(),
            controller: ControllerInfo {
                name: "手机".to_string(),
                platform: Platform::Android,
                pubkey: "PUB".to_string(),
                device_id: None,
            },
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("123456"));
        assert!(debug.contains(REDACTED_SECRET));

        let register = HostRegisterPayload {
            device_id: "MZ-123".to_string(),
            name: "主机".to_string(),
            one_time_password_hash: "deadbeef".to_string(),
            permanent_code_hash: None,
            allow_unattended: false,
        };
        let debug = format!("{register:?}");
        assert!(!debug.contains("deadbeef"));
        assert!(debug.contains(REDACTED_SECRET));

        let turn = TurnCredentialsPayload {
            urls: vec!["turn:turn.example.test:3478".to_string()],
            username: "1700000000:device".to_string(),
            credential: "turn-secret".to_string(),
            ttl_sec: 3600,
        };
        let debug = format!("{turn:?}");
        assert!(!debug.contains("turn-secret"));
        assert!(debug.contains(REDACTED_SECRET));

        let ice = IceServer {
            urls: vec!["turn:turn.example.test:3478".to_string()],
            username: Some("user".to_string()),
            credential: Some("ice-secret".to_string()),
        };
        let debug = format!("{ice:?}");
        assert!(!debug.contains("ice-secret"));
        assert!(debug.contains(REDACTED_SECRET));
    }
}
