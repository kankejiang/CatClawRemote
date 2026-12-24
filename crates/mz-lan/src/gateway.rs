//! 局域网直连网关：在本机启动复用协议的信令服务，不依赖 Cloudflare。

use anyhow::{Context, Result};
use mz_signaling::AppState;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

use crate::tls::{DirectTlsIdentity, CERT_FILE_NAME, KEY_FILE_NAME};

/// 直连网关检测证书文件更新的默认周期。
pub const TLS_RELOAD_INTERVAL: Duration = Duration::from_secs(30);

/// 启动纯局域网信令网关（明文 `ws://`）。
///
/// - 只监听本机地址，由调用方决定绑定 `0.0.0.0:<port>`（局域网可达）或回环地址；
/// - 不下发外部 STUN/TURN，WebRTC 直接使用 `host` candidate。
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

/// 启动直连模式 WSS 信令网关（TLS，自签名证书或 ACME 证书链 + 客户端证书指纹固定校验）。
pub async fn start_lan_gateway_tls(
    bind: &str,
    password_ttl_secs: u64,
    identity: &DirectTlsIdentity,
) -> Result<(SocketAddr, JoinHandle<()>)> {
    start_lan_gateway_tls_inner(bind, password_ttl_secs, identity, None, TLS_RELOAD_INTERVAL).await
}

/// 启动直连 WSS 网关，并在证书目录中的证书/私钥文件变化时热重载 TLS 配置（如 ACME 续期）。
pub async fn start_lan_gateway_tls_reloadable(
    bind: &str,
    password_ttl_secs: u64,
    identity: &DirectTlsIdentity,
    cert_dir: &Path,
    reload_interval: Duration,
) -> Result<(SocketAddr, JoinHandle<()>)> {
    start_lan_gateway_tls_inner(
        bind,
        password_ttl_secs,
        identity,
        Some(cert_dir.to_path_buf()),
        reload_interval,
    )
    .await
}

async fn start_lan_gateway_tls_inner(
    bind: &str,
    password_ttl_secs: u64,
    identity: &DirectTlsIdentity,
    cert_dir: Option<PathBuf>,
    reload_interval: Duration,
) -> Result<(SocketAddr, JoinHandle<()>)> {
    let state = AppState::with_password_ttl(password_ttl_secs)
        .with_stun_servers(Vec::new())
        .with_turn(None);
    let server_config = identity.server_config()?;
    let tls_state = Arc::new(RwLock::new(server_config));
    let tcp = TcpListener::bind(bind)
        .await
        .with_context(|| format!("绑定直连 WSS 信令网关失败: {bind}"))?;
    let addr = tcp.local_addr().context("读取监听地址失败")?;
    let listener = TlsListener::new(tcp, Arc::clone(&tls_state));
    let initial_pems = (identity.cert_pem.clone(), identity.key_pem.clone());
    let task = tokio::spawn(async move {
        let serve = async {
            if let Err(err) = axum::serve(listener, mz_signaling::app(state)).await {
                tracing::error!(%err, "直连 WSS 信令网关退出");
            }
        };
        if let Some(dir) = cert_dir {
            let watcher = tls_reload_watcher(dir, tls_state, initial_pems, reload_interval);
            tokio::select! {
                _ = serve => {}
                _ = watcher => {}
            }
        } else {
            serve.await;
        }
    });
    Ok((addr, task))
}

/// 把明文 TCP 监听包装为 TLS 监听：握手放到独立任务中，避免慢握手阻塞 accept。
struct TlsListener {
    tcp: TcpListener,
    tls_state: Arc<RwLock<Arc<rustls::ServerConfig>>>,
    ready_tx: mpsc::UnboundedSender<(io::Result<TlsStream<TcpStream>>, SocketAddr)>,
    ready_rx: mpsc::UnboundedReceiver<(io::Result<TlsStream<TcpStream>>, SocketAddr)>,
}

impl TlsListener {
    fn new(tcp: TcpListener, tls_state: Arc<RwLock<Arc<rustls::ServerConfig>>>) -> Self {
        let (ready_tx, ready_rx) = mpsc::unbounded_channel();
        Self {
            tcp,
            tls_state,
            ready_tx,
            ready_rx,
        }
    }
}

async fn tls_reload_watcher(
    cert_dir: PathBuf,
    tls_state: Arc<RwLock<Arc<rustls::ServerConfig>>>,
    mut last_pems: (String, String),
    reload_interval: Duration,
) {
    let interval = reload_interval.max(Duration::from_millis(10));
    let mut ticker = tokio::time::interval(interval);
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let Ok(cert_pem) = tokio::fs::read_to_string(cert_dir.join(CERT_FILE_NAME)).await else {
            continue;
        };
        let Ok(key_pem) = tokio::fs::read_to_string(cert_dir.join(KEY_FILE_NAME)).await else {
            continue;
        };
        if cert_pem == last_pems.0 && key_pem == last_pems.1 {
            continue;
        }
        match DirectTlsIdentity::from_pem(cert_pem.clone(), key_pem.clone()).and_then(|next| {
            let config = next.server_config()?;
            Ok((next, config))
        }) {
            Ok((next, config)) => {
                *tls_state.write().unwrap_or_else(|e| e.into_inner()) = config;
                last_pems = (cert_pem, key_pem);
                tracing::info!(
                    fingerprint = %next.fingerprint_sha256,
                    "直连 TLS 证书已热重载"
                );
            }
            Err(err) => {
                tracing::warn!(
                    error = %format!("{err:#}"),
                    "直连 TLS 证书热重载失败，保持使用旧证书"
                );
            }
        }
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
                if let Ok((result, addr)) = self.ready_rx.try_recv() {
                    match result {
                        Ok(stream) => return (stream, addr),
                        Err(err) => {
                            tracing::debug!(%err, "直连 WSS 客户端 TLS 握手失败");
                            continue;
                        }
                    }
                }
                tokio::select! {
                    accepted = self.tcp.accept() => match accepted {
                        Ok((stream, addr)) => {
                            let tls_config = self
                                .tls_state
                                .read()
                                .unwrap_or_else(|e| e.into_inner())
                                .clone();
                            let acceptor = TlsAcceptor::from(tls_config);
                            let tx = self.ready_tx.clone();
                            tokio::spawn(async move {
                                let result = acceptor.accept(stream).await;
                                let _ = tx.send((result, addr));
                            });
                        }
                        Err(err) => {
                            tracing::warn!(%err, "直连 WSS 网关 accept 失败");
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        }
                    },
                    Some((result, addr)) = self.ready_rx.recv() => match result {
                        Ok(stream) => return (stream, addr),
                        Err(err) => tracing::debug!(%err, "直连 WSS 客户端 TLS 握手失败"),
                    }
                }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.tcp.local_addr()
    }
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

/// 生成直连模式 WSS 信令地址（IPv6 自动加方括号）。
pub fn format_wss_url(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(v4) => format!("wss://{v4}:{port}/ws"),
        IpAddr::V6(v6) => format!("wss://[{v6}]:{port}/ws"),
    }
}

/// 本机回环地址（主机进程连接自己的网关注册设备时使用）。
pub fn loopback_ip() -> IpAddr {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal_client::SignalClient;

    #[tokio::test]
    async fn reloads_certificate_files_for_new_tls_connections() {
        let base = std::env::temp_dir().join(format!("mz-tls-reload-{}", uuid::Uuid::new_v4()));
        let live_dir = base.join("live");
        let next_dir = base.join("next");
        let first = DirectTlsIdentity::load_or_generate(&live_dir, &["pc.example.test".into()])
            .expect("生成初始证书失败");
        let (addr, task) = start_lan_gateway_tls_reloadable(
            "127.0.0.1:0",
            60,
            &first,
            &live_dir,
            Duration::from_millis(30),
        )
        .await
        .expect("启动可热重载网关失败");
        let url = format!("wss://127.0.0.1:{}/ws", addr.port());
        let client1 = tokio::time::timeout(
            Duration::from_secs(5),
            SignalClient::connect_pinned(&url, &first.fingerprint_sha256),
        )
        .await
        .expect("连接初始网关超时")
        .expect("初始指纹应可连接");
        let _ = client1.close().await;

        let second = DirectTlsIdentity::load_or_generate(&next_dir, &["pc.example.test".into()])
            .expect("生成新证书失败");
        assert_ne!(first.fingerprint_sha256, second.fingerprint_sha256);
        // 模拟 ACME 续期写入新证书/私钥文件。
        std::fs::write(live_dir.join(KEY_FILE_NAME), &second.key_pem).unwrap();
        std::fs::write(live_dir.join(CERT_FILE_NAME), &second.cert_pem).unwrap();

        let mut reloaded = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Ok(Ok(client)) = tokio::time::timeout(
                Duration::from_secs(2),
                SignalClient::connect_pinned(&url, &second.fingerprint_sha256),
            )
            .await
            {
                reloaded = Some(client);
                break;
            }
        }
        let client2 = reloaded.expect("证书文件更新后新指纹应能连接");
        let _ = client2.close().await;

        let old = tokio::time::timeout(
            Duration::from_secs(3),
            SignalClient::connect_pinned(&url, &first.fingerprint_sha256),
        )
        .await;
        assert!(
            matches!(old, Ok(Err(_))),
            "热重载后旧指纹应握手失败"
        );
        task.abort();
        let _ = std::fs::remove_dir_all(&base);
    }
}
