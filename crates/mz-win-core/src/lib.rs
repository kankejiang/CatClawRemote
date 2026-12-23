//! Windows 专属核心：屏幕捕获、H.264 编码、输入注入、解码渲染与 WebRTC 会话。
//!
//! 计划模块（P0/P1 实现）：
//! - `capture`: Windows.Graphics.Capture
//! - `encode`: Media Foundation H.264 硬编 MFT
//! - `input`: SendInput 注入
//! - `render`: D3D11VA 解码 + SwapChainPanel 共享纹理
//! - `webrtc`: webrtc-rs 会话封装
//!
//! 当前仅为骨架，不包含平台相关实现。

/// 当前构建是否面向 Windows。
pub const fn is_windows_target() -> bool {
    cfg!(windows)
}

/// 返回核心版本，供 FFI/UI 诊断页显示。
pub fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
