//! 局域网被控端 CLI（PoC）：启动本地网关并等待主控连接。

use anyhow::{bail, Context, Result};
use mz_acme::{ensure_certificate, run_renewal_loop, AcmeConfig};
use mz_core::connection_code::{
    default_permanent_code_path, is_valid_permanent_code, load_or_create_permanent_code,
};
use mz_core::host_state::{now_unix_ms, publish_host_state, HostRuntimeState, HOST_STATE_VERSION};
use mz_core::identity::{default_identity_path, DeviceIdentity};
use mz_core::pairing::PairingStore;
use mz_lan::{HostConfig, HostHandle};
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

    let mut bind = "0.0.0.0:8080".to_string();
    let mut device_id = "MZ-LAN".to_string();
    let mut password: Option<String> = None;
    let mut name = "猫爪局域网主机".to_string();
    let mut direct_bind: Option<String> = None;
    let mut tls_cert_dir: Option<std::path::PathBuf> = None;
    let mut tls_sans: Vec<String> = Vec::new();
    let mut identity_path: Option<std::path::PathBuf> = None;
    let mut pairing_path: Option<std::path::PathBuf> = None;
    let mut acme_config_path: Option<std::path::PathBuf> = None;
    let mut auto_accept = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--bind" => bind = next("--bind")?,
            "--device-id" => device_id = next("--device-id")?,
            "--permanent-code" | "--password" => password = Some(next("--permanent-code")?),
            "--name" => name = next("--name")?,
            "--direct" => {
                if direct_bind.is_none() {
                    direct_bind = Some("0.0.0.0:8443".to_string());
                }
            }
            "--direct-bind" => direct_bind = Some(next("--direct-bind")?),
            "--tls-cert-dir" => {
                tls_cert_dir = Some(std::path::PathBuf::from(next("--tls-cert-dir")?))
            }
            "--tls-san" => tls_sans.push(next("--tls-san")?),
            "--identity" => identity_path = Some(std::path::PathBuf::from(next("--identity")?)),
            "--pairing" => pairing_path = Some(std::path::PathBuf::from(next("--pairing")?)),
            "--acme-config" => {
                acme_config_path = Some(std::path::PathBuf::from(next("--acme-config")?))
            }
            "--auto-accept" => auto_accept = true,
            "-h" | "--help" => {
                println!(
                    "用法: mz-lan-host [--bind 0.0.0.0:8080] [--direct | --direct-bind 0.0.0.0:8443] [--tls-cert-dir 目录] [--tls-san 域名]... [--acme-config ACME配置JSON] [--identity 身份文件] [--pairing 配对记录文件] [--auto-accept] [--device-id MZ-LAN] [--permanent-code MZP1....] [--name 名称]"
                );
                println!("默认生成并持久化 MZP1. 开头的加密永久连接码（包含设备信息），启动时另生成 6 位临时连接码。");
                println!("默认对每个主控连接请求在终端提示 y/N 确认；--auto-accept 跳过确认（仅测试/受信环境）。");
                println!("--acme-config 在直连模式下通过 ACME HTTP-01 自动申请/续期证书（见 crates/mz-acme/README.md）；无 ACME 时使用自签证书 + 指纹固定。");
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }
    let identity = match identity_path {
        Some(path) => {
            Arc::new(DeviceIdentity::load_or_create(&path).context("加载或创建被控端设备身份失败")?)
        }
        None => Arc::new(
            DeviceIdentity::load_or_create(&default_identity_path())
                .context("加载或创建被控端设备身份失败")?,
        ),
    };
    let password = match password {
        Some(code) => {
            if !is_valid_permanent_code(&code) {
                bail!("--permanent-code 需要 MZP1. 开头的加密永久连接码（不指定时自动生成）");
            }
            code
        }
        None => load_or_create_permanent_code(
            &default_permanent_code_path(),
            &identity,
            &device_id,
            &name,
        )
        .context("准备永久连接码失败")?,
    };
    let pairing = match pairing_path {
        Some(path) => Some(PairingStore::open(path).context("加载被控端配对记录失败")?),
        None => None,
    };
    let config = HostConfig {
        bind,
        device_id,
        password,
        name,
        platform: mz_core::Platform::Windows,
        identity: Some(identity),
        pairing,
        require_confirmation: !auto_accept,
    };
    let mut renewal_task = None;
    let handle = if let Some(direct_bind) = direct_bind {
        let cert_dir = tls_cert_dir.unwrap_or_else(mz_lan::default_cert_dir);
        if let Some(acme_path) = acme_config_path {
            let acme_config = AcmeConfig::load(&acme_path).context("加载 ACME 配置失败")?;
            let result = ensure_certificate(&acme_config, &cert_dir)
                .await
                .context("ACME 证书准备失败")?;
            println!(
                "ACME 证书: {}（域名 {}，剩余 {} 天，目录 {}）",
                if result.issued {
                    "新签发"
                } else {
                    "复用有效证书"
                },
                result.domains.join(","),
                result.days_remaining,
                cert_dir.display()
            );
            let renewal_dir = cert_dir.clone();
            let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
            let task = tokio::spawn(async move {
                if let Err(err) = run_renewal_loop(acme_config, renewal_dir, cancel_rx).await {
                    eprintln!("ACME 续期任务异常退出: {err:#}");
                }
            });
            renewal_task = Some((task, cancel_tx));
        }
        HostHandle::start_direct(config, &direct_bind, &cert_dir, &tls_sans).await?
    } else {
        if acme_config_path.is_some() {
            bail!("--acme-config 需要与 --direct 或 --direct-bind 一起使用");
        }
        HostHandle::start(config).await?
    };
    let _host_state_guard = match publish_host_state(&HostRuntimeState {
        version: HOST_STATE_VERSION,
        pid: std::process::id(),
        device_id: handle.info.device_id.clone(),
        name: "局域网被控端".to_string(),
        platform: std::env::consts::OS.to_string(),
        lan_ws_url: handle.info.lan_ws_url.clone(),
        direct_ws_url: handle.info.direct_ws_url.clone(),
        tls_fingerprint: handle.info.tls_fingerprint.clone(),
        permanent_code: handle.info.password.clone(),
        temporary_code: handle.info.temporary_code.clone(),
        started_at_ms: now_unix_ms(),
    }) {
        Ok(guard) => Some(guard),
        Err(err) => {
            eprintln!("发布本机被控状态失败（桌面端将无法读取连接码）: {err:#}");
            None
        }
    };

    println!("猫爪远程 · 局域网直连 PoC（主机）");
    if let Some(url) = &handle.info.direct_ws_url {
        println!("直连 WSS 信令: {url}");
    }
    if let Some(fingerprint) = &handle.info.tls_fingerprint {
        println!("证书指纹 (SHA-256): {fingerprint}");
    }
    if handle.info.direct_ws_url.is_none() {
        println!("安全提示：当前为明文 ws:// 局域网模式，仅限隔离/受信网络；真实网络请使用 --direct（WSS + 证书指纹固定校验）。");
    }
    println!("局域网信令: {}", handle.info.lan_ws_url);
    println!("设备码: {}（旧版客户端/高级模式）", handle.info.device_id);
    println!("永久连接码: {}（可重复使用）", handle.info.password);
    println!(
        "临时连接码: {}（仅可使用一次，本次会话结束后失效）",
        handle.info.temporary_code
    );
    println!("设备公钥 (Ed25519): {}", handle.info.pubkey);
    println!(
        "防诈骗提示：仅在本人知情并同意时允许远程控制；公检法/客服不会要求您开启远程控制、共享屏幕或转账。"
    );
    println!("等待主控端连接...");
    if let Some(fingerprint) = &handle.info.tls_fingerprint {
        println!(
            "主控命令: mz-lan-connect --url {} --tls-fingerprint {} --code {}",
            handle.info.lan_ws_url, fingerprint, handle.info.password
        );
    } else {
        println!(
            "主控命令: cargo run -p mz-lan --bin mz-lan-connect -- --url {} --code {}",
            handle.info.lan_ws_url, handle.info.password
        );
    }

    let report = handle.wait().await;
    if let Some((task, cancel_tx)) = renewal_task {
        let _ = cancel_tx.send(true);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), task).await;
    }
    let report = report?;
    println!(
        "局域网连接成功: session={} peer={} DataChannel=OK nonce={} SAS={} 配对={}",
        report.session_id,
        report.peer_name,
        report.ping_nonce,
        report.sas_code,
        if report.peer_trusted {
            "已配对"
        } else {
            "首次配对"
        }
    );
    Ok(())
}
