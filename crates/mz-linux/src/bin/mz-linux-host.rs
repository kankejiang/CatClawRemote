//! 猫爪远程 · Linux 被控端（X11 + 局域网直连）。
//!
//! 启动本地信令网关并注册设备，主控端连接后持续推送屏幕 JPEG 帧并执行远端键鼠输入。

use anyhow::{bail, Result};
use mz_linux::{LinuxHostHandle, LinuxHostOptions};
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

    let mut options = LinuxHostOptions::default();
    let mut password: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--bind" => options.bind = next("--bind")?,
            "--device-id" => options.device_id = next("--device-id")?,
            "--password" => password = Some(next("--password")?),
            "--name" => options.name = next("--name")?,
            "--fps" => options.fps = next("--fps")?.parse()?,
            "--max-width" => options.max_width = next("--max-width")?.parse()?,
            "--quality" => options.quality = next("--quality")?.parse()?,
            "-h" | "--help" => {
                println!(
                    "用法: mz-linux-host [--bind 0.0.0.0:8080] [--device-id MZ-LINUX] [--password 123456] [--name 名称] [--fps 10] [--max-width 1280] [--quality 65]"
                );
                println!("需要 X11/Xorg 会话（DISPLAY 可用）与 XTEST 扩展。");
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }
    options.password =
        password.unwrap_or_else(|| format!("{:06}", Uuid::new_v4().as_u128() % 1_000_000));

    let handle = LinuxHostHandle::start(options.clone()).await?;
    let info = &handle.info;
    println!("猫爪远程 · Linux 被控端（X11，局域网直连）");
    println!("局域网信令: {}", info.lan_ws_url);
    println!("设备码: {}", info.device_id);
    println!("一次性密码: {}", info.password);
    println!(
        "主控命令: cargo run -p mz-linux --bin mz-linux-controller -- --url {} --device-id {} --password {}",
        info.lan_ws_url, info.device_id, info.password
    );
    println!("等待主控连接... 按 Ctrl+C 退出");

    tokio::signal::ctrl_c().await?;
    println!("正在退出...");
    handle.shutdown().await;
    Ok(())
}
