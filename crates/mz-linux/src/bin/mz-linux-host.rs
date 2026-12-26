//! 猫爪远程 · Linux 被控端（X11 + 局域网直连）。
//!
//! 启动本地信令网关并注册设备。主控端 offer 含视频媒体段时通过 WebRTC H.264 视频轨推送屏幕画面
//! （OpenH264 + TWCC/GCC 码率自适应），否则回退 JPEG over DataChannel；同时执行远端键鼠输入。

use anyhow::{bail, Context, Result};
use mz_core::connection_code::{
    default_permanent_code_path, is_valid_permanent_code, load_or_create_permanent_code,
};
use mz_core::host_state::{now_unix_ms, publish_host_state, HostRuntimeState, HOST_STATE_VERSION};
use mz_core::identity::{default_identity_path, DeviceIdentity};
use mz_core::pairing::PairingStore;
use mz_ddns::{default_secret_store, run_loop, DdnsConfig, DdnsUpdater};
use mz_linux::{LinuxEncoderKind, LinuxHostHandle, LinuxHostOptions};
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

    let mut options = LinuxHostOptions::default();
    let mut password: Option<String> = None;
    let mut identity_path: Option<std::path::PathBuf> = None;
    let mut pairing_path: Option<std::path::PathBuf> = None;
    let mut ddns_config_path: Option<std::path::PathBuf> = None;
    let mut direct_bind: Option<String> = None;
    let mut tls_cert_dir: Option<std::path::PathBuf> = None;
    let mut tls_sans: Vec<String> = Vec::new();
    let mut file_dir: Option<std::path::PathBuf> = None;
    let mut file_confirm_override: Option<bool> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--bind" => options.bind = next("--bind")?,
            "--device-id" => options.device_id = next("--device-id")?,
            "--permanent-code" | "--password" => {
                let value = next("--permanent-code")?;
                if !is_valid_permanent_code(&value) {
                    bail!("--permanent-code 需要 MZP1. 开头的加密永久连接码（不指定时自动生成）");
                }
                password = Some(value);
            }
            "--name" => options.name = next("--name")?,
            "--fps" => options.fps = next("--fps")?.parse()?,
            "--max-width" => options.max_width = next("--max-width")?.parse()?,
            "--quality" => options.quality = next("--quality")?.parse()?,
            "--encoder" => {
                let value = next("--encoder")?;
                options.encoder = LinuxEncoderKind::parse(&value)
                    .ok_or_else(|| anyhow::anyhow!("--encoder 仅支持 openh264 或 vaapi"))?;
            }
            "--identity" => identity_path = Some(std::path::PathBuf::from(next("--identity")?)),
            "--pairing" => pairing_path = Some(std::path::PathBuf::from(next("--pairing")?)),
            "--ddns-config" => {
                ddns_config_path = Some(std::path::PathBuf::from(next("--ddns-config")?))
            }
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
            "--file-dir" => file_dir = Some(std::path::PathBuf::from(next("--file-dir")?)),
            "--file-confirm" => file_confirm_override = Some(true),
            "--privacy-screen" => options.privacy_screen = true,
            "--no-terminal" => options.terminal_enabled = false,
            "--auto-accept" => options.require_confirmation = false,
            "-h" | "--help" => {
                println!(
                    "用法: mz-linux-host [--bind 0.0.0.0:8080] [--device-id MZ-LINUX] [--permanent-code MZP1....] [--name 名称] [--fps 10] [--max-width 1280] [--quality 65] [--encoder openh264|vaapi] [--identity 身份文件] [--pairing 配对记录文件] [--file-dir 文件接收目录] [--file-confirm] [--ddns-config DDNS配置JSON] [--direct] [--direct-bind 0.0.0.0:8443] [--tls-cert-dir 目录] [--tls-san 名称] [--privacy-screen] [--no-terminal] [--auto-accept]"
                );
                println!("默认每次主控连接请求在终端提示 y/N 确认；--auto-accept 跳过确认（仅测试/受信环境）。");
                println!("--file-dir 启用文件接收（64KB 分块 + SHA-256 校验 + 断点续传，收齐后原子重命名到该目录）。");
                println!("--file-confirm 每次接收文件前在终端提示 y/N 逐文件确认（默认与连接确认一致：启用人工确认时开启，--auto-accept 时关闭）。");
                println!("--encoder openh264|vaapi 选择 H.264 编码器：默认 OpenH264 软件；vaapi 使用 /dev/dri/renderD128（可用 MZ_VAAPI_DEVICE 覆盖）。");
                println!("--privacy-screen 会话期间在本地 X11 屏幕显示全屏黑屏（主控端仍可看到黑色画面并正常操作，会话结束自动关闭）。");
                println!("--no-terminal 禁止主控端打开远程终端（即使 --auto-accept 也不允许）。");
                println!("--direct 启用直连 WSS 网关（TLS 自签证书 + SHA-256 指纹固定，默认 0.0.0.0:8443）；主控端使用域名/IP 直连并核对终端显示的指纹。");
                println!("--permanent-code 指定永久连接码（MZP1. 开头的加密长令牌，可重复使用；未指定时自动生成并保存到本机，重启保持不变）。");
                println!("每台被控端同时显示永久连接码和临时连接码；临时连接码仅可使用一次，本次会话结束后失效，重启被控端生成新码。");
                println!("--ddns-config 启用 DDNS 后台更新（Cloudflare / DuckDNS / RFC 2136；见 crates/mz-ddns/README.md）。");
                println!("需要 X11/Xorg 会话（DISPLAY 可用）与 XTEST 扩展。");
                println!("支持视频的主控端将收到 H.264 WebRTC 视频轨（OpenH264/VA-API + 码率自适应）；否则回退 JPEG。");
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }
    let identity = match identity_path {
        Some(path) => {
            DeviceIdentity::load_or_create(&path).context("加载或创建被控端设备身份失败")?
        }
        None => DeviceIdentity::load_or_create(&default_identity_path())
            .context("加载或创建被控端设备身份失败")?,
    };
    options.password = match password {
        Some(code) => code,
        None => load_or_create_permanent_code(
            &default_permanent_code_path(),
            &identity,
            &options.device_id,
            &options.name,
        )
        .context("准备永久连接码失败")?,
    };
    options.direct_bind = direct_bind;
    options.tls_cert_dir = tls_cert_dir;
    options.tls_extra_sans = tls_sans;
    options.file_transfer_dir = file_dir;
    options.file_confirm = file_confirm_override.unwrap_or(options.require_confirmation);
    options.identity = Some(Arc::new(identity));
    if let Some(path) = pairing_path {
        options.pairing = Some(PairingStore::open(path).context("加载被控端配对记录失败")?);
    }

    let handle = LinuxHostHandle::start(options.clone()).await?;
    let info = &handle.info;
    let _host_state_guard = match publish_host_state(&HostRuntimeState {
        version: HOST_STATE_VERSION,
        pid: std::process::id(),
        device_id: info.device_id.clone(),
        name: options.name.clone(),
        platform: "linux".to_string(),
        lan_ws_url: info.lan_ws_url.clone(),
        direct_ws_url: info.direct_ws_url.clone(),
        tls_fingerprint: info.tls_fingerprint.clone(),
        permanent_code: info.password.clone(),
        temporary_code: info.temporary_code.clone(),
        started_at_ms: now_unix_ms(),
    }) {
        Ok(guard) => Some(guard),
        Err(err) => {
            eprintln!("发布本机被控状态失败（桌面端将无法读取连接码）: {err:#}");
            None
        }
    };
    println!("猫爪远程 · Linux 被控端（X11，局域网直连）");
    match &info.tls_fingerprint {
        Some(fingerprint) => {
            println!(
                "直连 WSS: {}",
                info.direct_ws_url.as_deref().unwrap_or(&info.lan_ws_url)
            );
            println!("TLS 证书 SHA-256 指纹: {fingerprint}");
        }
        None => {
            println!("安全提示：当前为明文 ws:// 局域网模式，仅限隔离/受信网络；真实网络请使用带 TLS 的信令网关或后续直连 WSS。");
        }
    }
    println!("局域网信令: {}", info.lan_ws_url);
    println!("设备码: {}（旧版客户端/高级模式）", info.device_id);
    println!("永久连接码: {}（可重复使用）", info.password);
    println!(
        "临时连接码: {}（仅可使用一次，本次会话结束后失效；重启被控端生成新码）",
        info.temporary_code
    );
    println!("设备公钥 (Ed25519): {}", info.pubkey);
    println!(
        "连接确认: {}",
        if options.require_confirmation {
            "终端交互确认（输入 y 接受，其他拒绝）"
        } else {
            "自动接受（--auto-accept）"
        }
    );
    println!(
        "隐私屏: {}",
        if options.privacy_screen {
            "已启用（会话期间本地显示器黑屏，会话结束自动关闭）"
        } else {
            "未启用（--privacy-screen 可开启）"
        }
    );
    if options.file_transfer_dir.is_some() {
        println!(
            "文件接收确认: {}",
            if options.file_confirm {
                "逐文件终端确认（输入 y 接收，其他拒绝）"
            } else {
                "自动接收（--file-confirm 可开启逐文件确认）"
            }
        );
    }
    println!(
        "防诈骗提示：仅在本人知情并同意时允许远程控制；公检法/客服不会要求您开启远程控制、共享屏幕或转账。"
    );
    let mut ddns_task = None;
    if let Some(path) = ddns_config_path {
        let config = DdnsConfig::load(&path).context("加载 DDNS 配置失败")?;
        let store = default_secret_store().context("打开 DDNS 凭证存储失败")?;
        let updater = DdnsUpdater::new(config, Arc::new(store)).context("创建 DDNS 更新器失败")?;
        println!(
            "DDNS 已启用: provider={} domain={} ttl={}s interval={}s 凭证={}",
            updater.config().provider.as_str(),
            updater.config().domain,
            updater.config().ttl,
            updater.config().interval_secs,
            updater.credential_name()
        );
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let task = tokio::spawn(async move {
            if let Err(err) = run_loop(updater, cancel_rx).await {
                eprintln!("DDNS 后台任务异常退出: {err:#}");
            }
        });
        ddns_task = Some((task, cancel_tx));
    }
    println!(
        "主控命令: cargo run -p mz-linux --bin mz-linux-controller -- --host {} --port {} --code {}",
        info.lan_ws_url
            .trim_start_matches("ws://")
            .trim_start_matches("wss://")
            .split(':')
            .next()
            .unwrap_or("127.0.0.1"),
        info.gateway_addr.port(),
        info.password
    );
    println!("等待主控连接... 按 Ctrl+C 退出");

    tokio::signal::ctrl_c().await?;
    if let Some((task, cancel_tx)) = ddns_task {
        let _ = cancel_tx.send(true);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), task).await;
    }
    println!("正在退出...");
    handle.shutdown().await;
    Ok(())
}
