//! 局域网主控端 CLI（PoC）：直连被控端网关并验证 WebRTC DataChannel。

use anyhow::{bail, Context, Result};
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_lan::connect_lan_with_pairing;
use std::sync::Arc;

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
    // 留空表示 IP + 连接码模式：由单主机网关自动解析在线被控端。
    let mut device_id = String::new();
    let mut password: Option<String> = None;
    let mut name = "局域网主控 CLI".to_string();
    let mut tls_fingerprint: Option<String> = None;
    let mut identity_path: Option<std::path::PathBuf> = None;
    let mut pairing_path: Option<std::path::PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--url" => url = Some(next("--url")?),
            "--host" | "--ip" => host = Some(next("--host")?),
            "--port" => port = next("--port")?.parse()?,
            "--device-id" => device_id = next("--device-id")?,
            "--password" | "--code" => password = Some(next("--code")?),
            "--name" => name = next("--name")?,
            "--tls-fingerprint" => tls_fingerprint = Some(next("--tls-fingerprint")?),
            "--identity" => identity_path = Some(std::path::PathBuf::from(next("--identity")?)),
            "--pairing" => pairing_path = Some(std::path::PathBuf::from(next("--pairing")?)),
            "-h" | "--help" => {
                println!(
                    "用法: mz-lan-connect (--host <IP> [--port 8080] [--code 123456] | --url ws://IP:8080/ws [--code 123456] | --url wss://域名:8443/ws [--tls-fingerprint 64位十六进制]) [--device-id MZ-LAN] [--name 名称] [--identity 身份文件] [--pairing 配对记录文件]"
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
    let password = password.ok_or_else(|| anyhow::anyhow!("需要 --code（连接码）"))?;
    let identity = match identity_path {
        Some(path) => Some(Arc::new(
            DeviceIdentity::load_or_create(&path).context("加载或创建主控端设备身份失败")?,
        )),
        None => None,
    };
    let pairing = match pairing_path {
        Some(path) => Some(PairingStore::open(path).context("加载主控端配对记录失败")?),
        None => None,
    };

    let report = connect_lan_with_pairing(
        &url,
        &device_id,
        &password,
        &name,
        tls_fingerprint.as_deref(),
        identity,
        pairing,
    )
    .await?;
    println!(
        "局域网连接成功: session={} peer={} DataChannel=OK SAS={} 配对={}",
        report.session_id,
        report.peer_name,
        report.sas_code,
        if report.peer_trusted {
            "已配对"
        } else {
            "首次配对"
        }
    );
    Ok(())
}
