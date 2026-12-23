//! 猫爪远程局域网直连 PoC（不依赖 Cloudflare）。
//!
//! 组成：
//! - [`gateway`]：在主机上启动复用 `docs/protocol.md` 的本地信令网关；
//! - [`host`]：被控端注册设备码/一次性密码，等待主控连接并完成 WebRTC answer；
//! - [`controller`]：主控端通过 `ws://<局域网 IP>:<port>/ws` 直连主机并完成 WebRTC offer；
//! - [`webrtc_lan`]：纯 host candidate + DataChannel 的 WebRTC 封装；
//! - [`signal_client`]：轻量 WebSocket 信令客户端。
//!
//! 当前为明文 `ws://` 的局域网 PoC，TLS/证书、正式确认弹窗与 Windows/Android UI 集成尚未接入。

pub mod controller;
pub mod gateway;
pub mod host;
pub mod signal_client;
pub mod webrtc_lan;

pub use controller::{
    connect_lan, connect_session, ControllerConfig, ControllerReport, ControllerSession,
};
pub use gateway::{detect_lan_ip, format_ws_url, start_lan_gateway};
pub use host::{HostConfig, HostHandle, HostInfo, HostReport, HostRuntime, HostSession};
pub use webrtc_lan::{send_ping_and_wait_pong, wait_ping_and_reply, LanAnswerer, LanOfferer};
