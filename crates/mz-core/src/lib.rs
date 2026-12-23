//! 猫爪远程共享核心：协议类型、信令客户端、会话状态。
//!
//! 详细协议见 `docs/protocol.md`。当前为仓库骨架，P0 阶段开始填充实现。

/// 当前信令协议版本。
pub const PROTOCOL_VERSION: &str = "0.1";

/// 设备角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Controller,
}

/// 平台标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Android,
}

/// 信令信封（对应协议文档第 1 节）。
#[derive(Debug, Clone)]
pub struct Envelope {
    pub v: String,
    pub msg_type: String,
    pub id: String,
    pub ts: u64,
}

impl Envelope {
    pub fn new(msg_type: impl Into<String>, id: impl Into<String>, ts: u64) -> Self {
        Self {
            v: PROTOCOL_VERSION.to_string(),
            msg_type: msg_type.into(),
            id: id.into(),
            ts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_uses_current_protocol_version() {
        let env = Envelope::new("hello", "id-1", 0);
        assert_eq!(env.v, PROTOCOL_VERSION);
    }
}