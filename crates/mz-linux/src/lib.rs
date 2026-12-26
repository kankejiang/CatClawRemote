//! 猫爪远程 Linux PC 端核心：X11 截屏、XTEST 输入注入、JPEG 帧传输与 WebRTC LAN 会话。
//!
//! 当前阶段仅支持 X11/Xorg 会话，传输走局域网 `control` DataChannel（无 Cloudflare）；
//! 主控 offer 含视频媒体段时，被控端优先通过 WebRTC H.264 视频轨发送画面（OpenH264 编码），
//! 否则回退 JPEG over DataChannel。

pub mod clipboard;
pub mod controller;
pub mod h264;
mod h264_vaapi;
pub mod host;
pub mod image;
pub mod keymap;
pub mod privacy;
pub mod protocol;
pub mod terminal;
pub mod x11;

pub use clipboard::X11Clipboard;
pub use controller::{
    ControllerConnection, ControllerStats, FramePayload, LinuxControllerOptions, ReceivedFrame,
};
pub use h264::{LinuxEncoderKind, LinuxH264Decoder, LinuxH264Encoder, LinuxVideoEncoder};
pub use host::{LinuxHostHandle, LinuxHostOptions};
pub use image::{decode_jpeg, encode_jpeg, scale_down, RgbImage};
pub use keymap::key_to_keysym;
pub use privacy::LinuxPrivacyScreen;
pub use protocol::{
    decode_frame_chunk, encode_frame_chunks, ControlMessage, FrameAssembler, InputEvent,
};
pub use x11::X11Screen;

#[cfg(test)]
mod debug_redaction_tests {
    use super::*;

    #[test]
    fn linux_options_debug_redacts_password() {
        let host = LinuxHostOptions {
            password: "555666".to_string(),
            ..LinuxHostOptions::default()
        };
        let debug = format!("{host:?}");
        assert!(!debug.contains("555666"));
        assert!(debug.contains(mz_core::REDACTED_SECRET));

        let controller = LinuxControllerOptions {
            ws_url: "ws://127.0.0.1:8080/ws".to_string(),
            device_id: "MZ".to_string(),
            password: "777888".to_string(),
            controller_name: "主控".to_string(),
            video: true,
            identity: None,
            pairing: None,
        };
        let debug = format!("{controller:?}");
        assert!(!debug.contains("777888"));
        assert!(debug.contains(mz_core::REDACTED_SECRET));
    }
}
