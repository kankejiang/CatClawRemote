//! 猫爪远程 Rust FFI 桥接层（T4.2）：供 Flutter Desktop 通过 `flutter_rust_bridge` 调用。
//!
//! 负责初始化应用信息、启动真实主控会话、事件订阅（连接进度/已连接/帧/统计/错误/关闭）、
//! 最新帧读取（JPEG 回退或 OpenH264 软件解码后的 RGBA 帧）与输入事件发送；T4.3 平台纹理
//! 经 [`c_api::mz_ffi_copy_latest_rgba`] 由 Flutter 原生纹理回调直接拉取 RGBA 帧。

pub mod api;
pub mod c_api;
mod frb_generated;
