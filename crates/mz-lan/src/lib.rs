//! 猫爪远程局域网直连（不依赖 Cloudflare）：明文 `ws://` PoC 与直连 `wss://`（TLS + 证书指纹固定校验）。
//!
//! 组成：
//! - [`gateway`]：在主机上启动复用 `docs/protocol.md` 的本地信令网关（明文或 TLS）；
//! - [`tls`]：直连模式自签名证书持久化与客户端 SHA-256 指纹固定校验（TOFU）；
//! - [`host`]：被控端注册设备码/一次性密码，等待主控连接并完成 WebRTC answer（含直连 WSS 模式）；
//! - [`controller`]：主控端通过 `ws://` / `wss://` 直连主机并完成 WebRTC offer；
//! - [`webrtc_lan`]：纯 host candidate + DataChannel 的 WebRTC 封装；
//! - [`signal_client`]：轻量 WebSocket 信令客户端（支持 `ws://` 与带指纹校验的 `wss://`）。
//!
//! Android 端域名直连入口与首次指纹确认 UI（T5.7）已接入；ACME 证书与设备私钥签名仍待 T6。

pub mod bitrate;
pub mod controller;
pub mod file_transfer;
pub mod frame_flow;
pub mod gateway;
pub mod host;
pub mod signal_client;
pub mod tls;
pub mod webrtc_lan;

pub use bitrate::{AdaptiveBitrate, BitrateUpdate, MIN_ADAPTIVE_BITRATE_BPS};
pub use controller::{
    connect_lan, connect_lan_with_fingerprint, connect_lan_with_identity, connect_lan_with_pairing,
    connect_session, connect_session_with_media, connect_session_with_video, ControllerConfig,
    ControllerReport, ControllerSession,
};
pub use file_transfer::{
    send_file, send_file_controlled, FileProgress, FileReceiveConfig, FileReceiver,
    FileSendProgress, FileSendReport, FileTransferControl,
};
pub use gateway::{
    detect_lan_ip, format_ws_url, format_wss_url, start_lan_gateway, start_lan_gateway_tls,
    start_lan_gateway_tls_reloadable, TLS_RELOAD_INTERVAL,
};
pub use host::{
    parse_connection_confirmation, parse_file_confirmation, prompt_connection_confirmation,
    prompt_file_confirmation, HostConfig, HostHandle, HostIncoming, HostInfo, HostReport,
    HostRuntime, HostSession,
};
pub use tls::{
    default_cert_dir, normalize_fingerprint, sha256_hex, DirectTlsIdentity, CERT_FILE_NAME,
    KEY_FILE_NAME,
};
pub use webrtc_lan::{
    send_ping_and_wait_pong, wait_ping_and_reply, AudioSampleSender, BandwidthStats, LanAnswerer,
    LanOfferer, VideoSampleSender, DEFAULT_VIDEO_BITRATE_BPS, MAX_VIDEO_BITRATE_BPS,
    MIN_VIDEO_BITRATE_BPS,
};
