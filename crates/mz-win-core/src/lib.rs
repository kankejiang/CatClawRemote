//! Windows 专属核心：屏幕捕获（Windows.Graphics.Capture，回退 GDI BitBlt）、H.264 编码、
//! WASAPI loopback 系统声音采集、输入注入（SendInput）与局域网被控会话。
//!
//! 当前实现为 Windows 被控端（匹配 Android 主控端）：
//! - [`capture`]：Windows.Graphics.Capture 抓取指定显示器（D3D11 帧池），失败时回退 GDI 并转成 RGB；
//! - [`display`]：多显示器枚举/选择与 DPI 缩放信息、Per-Monitor V2 DPI 感知；
//! - [`audio`]：WASAPI 共享模式 loopback 采集默认播放设备混音（16 位 PCM / 32 位浮点）；
//! - [`h264`]：Media Foundation H.264 编码与 RGB → NV12 转换；
//! - [`input`]：`SendInput` 注入鼠标移动/按键/滚轮与键盘字符/功能键（坐标映射到所选显示器）；
//! - [`service`]：Windows 服务（LocalSystem）安装/卸载/状态与监督器，按活动登录会话启动交互 Agent；
//! - [`host`]：复用 `mz-lan` 的局域网信令、WebRTC `control` DataChannel / H.264 视频轨 /
//!   Opus 音频轨，推送画面与系统声音并执行主控输入与剪贴板同步。
//!
//! 后续计划（P2）：DDNS 域名直连的 Android/桌面前端。

/// 当前构建是否面向 Windows。
pub const fn is_windows_target() -> bool {
    cfg!(windows)
}

/// 返回核心版本，供 FFI/UI 诊断页显示。
pub fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod cursor;
#[cfg(windows)]
mod display;
#[cfg(windows)]
mod h264;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod power;
#[cfg(windows)]
mod privacy;
#[cfg(windows)]
pub mod service;
#[cfg(windows)]
mod terminal;

#[cfg(windows)]
pub use audio::{AudioStreamFormat, WindowsAudioLoopback};
#[cfg(windows)]
pub use capture::WindowsScreen;
#[cfg(windows)]
pub use clipboard::{read_clipboard_text, write_clipboard_text};
#[cfg(windows)]
pub use cursor::{CursorShape, CursorTracker, CursorUpdate};
#[cfg(windows)]
pub use display::{
    ensure_process_dpi_awareness, enumerate_monitors, format_monitor_list, resolve_monitor,
    select_monitor, MonitorInfo, MonitorSelector,
};
#[cfg(windows)]
pub use h264::{crop_to_multiple_of_16, video_dimensions, H264Encoder};
#[cfg(windows)]
pub use host::{DirectHostTlsOptions, WindowsHostHandle, WindowsHostOptions};
#[cfg(windows)]
pub use input::{keysym_to_vk, WindowsInput};
#[cfg(windows)]
pub use power::KeepAwake;
#[cfg(windows)]
pub use privacy::WindowsPrivacyScreen;
#[cfg(windows)]
pub use service::{
    active_console_session_id, default_agent_log_path, default_service_config_path,
    default_service_log_path, enumerate_wts_sessions, install_service, quote_windows_arg,
    restrict_service_config_permissions, run_service_dispatcher, select_agent_sessions,
    service_state_label, service_status, start_service, uninstall_service, ServiceConfig,
    ServiceStatus, WtsSessionInfo, DEFAULT_SERVICE_DISPLAY_NAME, DEFAULT_SERVICE_NAME,
    SERVICE_DESCRIPTION, SERVICE_PASSWORD_ENV,
};
#[cfg(windows)]
pub use terminal::{TerminalEvent, TerminalManager, TerminalSession};
