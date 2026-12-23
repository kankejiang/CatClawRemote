//! 局域网直连网关：在本机启动复用协议的信令服务，不依赖 Cloudflare。

use anyhow::{Context, Result};
use mz_signaling::AppState;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// 启动纯局域网信令网关。
///
/// - 只监听本机地址，由调用方决定绑定 `0.0.0.0:<port>`（局域网可达）或回环地址；
/// - 不下发外部 STUN/TURN，WebRTC 直接使用 `host` candidate；
/// - TLS/证书与正式直连网关认证在后续任务（T1.7/T1.8）补齐，本 PoC 为明文 `ws://`。
pub async fn start_lan_gateway(
    bind: &str,
    password_ttl_secs: u64,
) -> Result<(SocketAddr, JoinHandle<()>)> {
    let state = AppState::with_password_ttl(password_ttl_secs)
        .with_stun_servers(Vec::new())
        .with_turn(None);
    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| format!("绑定局域网信令网关失败: {bind}"))?;
    let addr = listener.local_addr().context("读取监听地址失败")?;
    let task = tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, mz_signaling::app(state)).await {
            tracing::error!(%err, "局域网信令网关退出");
        }
    });
    Ok((addr, task))
}

/// 探测本机用于局域网通信的 IPv4 地址。
///
/// 通过对 UDP socket 调用 `connect`（不会真正发包）让操作系统按路由表选择出口地址。
pub fn detect_lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let addr = socket.local_addr().ok()?;
    let ip = addr.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip)
    }
}

/// 生成信令 WebSocket URL（IPv6 自动加方括号）。
pub fn format_ws_url(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(v4) => format!("ws://{v4}:{port}/ws"),
        IpAddr::V6(v6) => format!("ws://[{v6}]:{port}/ws"),
    }
}

/// 本机回环地址（主机进程连接自己的网关注册设备时使用）。
pub fn loopback_ip() -> IpAddr {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}
