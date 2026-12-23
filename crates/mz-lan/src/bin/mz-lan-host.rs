//! 局域网被控端 CLI（PoC）：启动本地网关并等待主控连接。

use anyhow::{bail, Result};
use mz_lan::{HostConfig, HostHandle};
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let mut bind = "0.0.0.0:8080".to_string();
    let mut device_id = "MZ-LAN".to_string();
    let mut password: Option<String> = None;
    let mut name = "猫爪局域网主机".to_string();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--bind" => bind = next("--bind")?,
            "--device-id" => device_id = next("--device-id")?,
            "--password" => password = Some(next("--password")?),
            "--name" => name = next("--name")?,
            "-h" | "--help" => {
                println!(
                    "用法: mz-lan-host [--bind 0.0.0.0:8080] [--device-id MZ-LAN] [--password 123456] [--name 名称]"
                );
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }
    let password =
        password.unwrap_or_else(|| format!("{:06}", Uuid::new_v4().as_u128() % 1_000_000));

    let handle = HostHandle::start(HostConfig {
        bind,
        device_id,
        password,
        name,
        platform: mz_core::Platform::Windows,
    })
    .await?;

    println!("猫爪远程 · 局域网直连 PoC（主机）");
    println!("局域网信令: {}", handle.info.lan_ws_url);
    println!("设备码: {}", handle.info.device_id);
    println!("一次性密码: {}", handle.info.password);
    println!("等待主控端连接...");
    println!(
        "主控命令: cargo run -p mz-lan --bin mz-lan-connect -- --url {} --device-id {} --password {}",
        handle.info.lan_ws_url, handle.info.device_id, handle.info.password
    );

    let report = handle.wait().await?;
    println!(
        "局域网连接成功: session={} peer={} DataChannel=OK nonce={}",
        report.session_id, report.peer_name, report.ping_nonce
    );
    Ok(())
}
