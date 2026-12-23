//! 猫爪远程信令服务入口。
//!
//! 监听 `127.0.0.1:8080`（可用 `SIGNAL_BIND` 覆盖），由本机 cloudflared Named Tunnel
//! 暴露为 `wss://signal.<domain>/ws`。只转发信令，绝不承载音视频流量。

use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    mz_signaling::serve(mz_signaling::AppState::new()).await
}
