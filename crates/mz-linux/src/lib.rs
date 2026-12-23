//! 猫爪远程 Linux PC 端核心：X11 截屏、XTEST 输入注入、JPEG 帧传输与 WebRTC LAN 会话。
//!
//! 当前阶段仅支持 X11/Xorg 会话，传输走局域网 `control` DataChannel（无 Cloudflare）。

pub mod controller;
pub mod host;
pub mod image;
pub mod keymap;
pub mod protocol;
pub mod x11;

pub use controller::{ControllerConnection, LinuxControllerOptions, ReceivedFrame};
pub use host::{LinuxHostHandle, LinuxHostOptions};
pub use image::{decode_jpeg, encode_jpeg, scale_down, RgbImage};
pub use keymap::key_to_keysym;
pub use protocol::{
    decode_frame_chunk, encode_frame_chunks, ControlMessage, FrameAssembler, InputEvent,
};
pub use x11::X11Screen;
