//! 猫爪远程信令服务（骨架）。
//!
//! 部署形态：监听 127.0.0.1:8080，由本机 cloudflared Named Tunnel 暴露为 wss://signal.<domain>。
//! 只转发信令（注册、SDP/ICE、TURN 短期凭证），不转发任何音视频流量。

fn main() {
    println!(
        "猫爪远程 signaling skeleton v{} (protocol v{})",
        env!("CARGO_PKG_VERSION"),
        mz_core::PROTOCOL_VERSION
    );
}