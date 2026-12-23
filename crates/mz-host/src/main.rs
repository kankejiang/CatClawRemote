//! 猫爪远程 Windows 被控端入口（骨架）。
//!
//! P0：用户态进程，负责注册设备、等待连接、建立 WebRTC 会话。
//! P2：拆分为 Windows Service + 会话内 Agent。

fn main() {
    println!(
        "猫爪远程 host skeleton v{} (protocol v{}, windows={})",
        env!("CARGO_PKG_VERSION"),
        mz_core::PROTOCOL_VERSION,
        mz_win_core::is_windows_target()
    );
}
