//! 局域网主控端 CLI（PoC）：直连被控端网关并验证 WebRTC DataChannel。

use anyhow::{bail, Result};
use mz_lan::connect_lan;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let mut url: Option<String> = None;
    let mut host: Option<String> = None;
    let mut port: u16 = 8080;
    let mut device_id = "MZ-LAN".to_string();
    let mut password: Option<String> = None;
    let mut name = "局域网主控 CLI".to_string();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--url" => url = Some(next("--url")?),
            "--host" => host = Some(next("--host")?),
            "--port" => port = next("--port")?.parse()?,
            "--device-id" => device_id = next("--device-id")?,
            "--password" => password = Some(next("--password")?),
            "--name" => name = next("--name")?,
            "-h" | "--help" => {
                println!(
                    "用法: mz-lan-connect (--url ws://IP:8080/ws | --host IP [--port 8080]) --password 123456 [--device-id MZ-LAN] [--name 名称]"
                );
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }

    let url = match (url, host) {
        (Some(url), _) => url,
        (None, Some(host)) => {
            if host.contains(':') && !host.starts_with('[') {
                format!("ws://{host}/ws")
            } else {
                format!("ws://{host}:{port}/ws")
            }
        }
        (None, None) => bail!("需要 --url 或 --host"),
    };
    let password = password.ok_or_else(|| anyhow::anyhow!("需要 --password"))?;

    let report = connect_lan(&url, &device_id, &password, &name).await?;
    println!(
        "局域网连接成功: session={} peer={} DataChannel=OK",
        report.session_id, report.peer_name
    );
    Ok(())
}
