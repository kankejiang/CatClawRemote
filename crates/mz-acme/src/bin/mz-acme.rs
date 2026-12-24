//! `mz-acme` CLI：校验配置、签发/续期证书、后台续期循环。

use anyhow::{bail, Context, Result};
use mz_acme::{ensure_certificate, run_renewal_loop, AcmeConfig};
use std::path::PathBuf;
use tokio::sync::watch;

const USAGE: &str = "\
用法:
  mz-acme validate --config <acme.json>
  mz-acme issue --config <acme.json> --cert-dir <证书目录>
  mz-acme run --config <acme.json> --cert-dir <证书目录>

说明:
  - 配置域名需解析到本机，且 --config 中 http_challenge_bind（默认 0.0.0.0:80）可从公网访问；
  - 证书写入 <证书目录>/direct-cert.pem 与 direct-key.pem（Unix 私钥 0600），
    账户密钥与账户 URL 保存为 acme-account.json（0600），不写入日志；
  - issue 在已有证书剩余有效期大于 renew_before_days（默认 30 天）时直接复用；
  - run 启动立即检查一次，之后按 renewal_check_secs（默认 12 小时）周期检查，Ctrl+C 退出；
  - 与 mz-lan 直连 WSS 网关配合时，续期写入的新证书/私钥会在 30 秒内被热重载（无需重启）。";

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
    args.next()
        .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "help".to_string());
    let mut config_path: Option<PathBuf> = None;
    let mut cert_dir: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => config_path = Some(PathBuf::from(next_value(&mut args, "--config")?)),
            "--cert-dir" => cert_dir = Some(PathBuf::from(next_value(&mut args, "--cert-dir")?)),
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }
    let config_path = match command.as_str() {
        "validate" | "issue" | "run" => {
            config_path.ok_or_else(|| anyhow::anyhow!("{command} 需要 --config <文件>"))?
        }
        "help" => {
            println!("{USAGE}");
            return Ok(());
        }
        other => bail!("未知命令: {other}（使用 --help 查看用法）"),
    };
    let config = AcmeConfig::load(&config_path)?;

    match command.as_str() {
        "validate" => {
            println!(
                "配置有效: domains={} directory={} challenge_bind={} renew_before_days={}",
                config.domains.join(","),
                config.directory_url,
                config.http_challenge_bind,
                config.renew_before_days
            );
            Ok(())
        }
        "issue" => {
            let cert_dir =
                cert_dir.ok_or_else(|| anyhow::anyhow!("issue 需要 --cert-dir <目录>"))?;
            let result = ensure_certificate(&config, &cert_dir).await?;
            println!(
                "{}: domains={} not_after={} days_remaining={} cert={} key={}",
                if result.issued {
                    "已签发"
                } else {
                    "复用有效证书"
                },
                result.domains.join(","),
                result.not_after_unix,
                result.days_remaining,
                result.cert_path.display(),
                result.key_path.display()
            );
            Ok(())
        }
        "run" => {
            let cert_dir = cert_dir.ok_or_else(|| anyhow::anyhow!("run 需要 --cert-dir <目录>"))?;
            let (cancel_tx, cancel_rx) = watch::channel(false);
            let mut task = tokio::spawn(run_renewal_loop(config, cert_dir, cancel_rx));
            tokio::select! {
                result = &mut task => {
                    result.context("ACME 续期任务异常")??;
                }
                _ = tokio::signal::ctrl_c() => {
                    let _ = cancel_tx.send(true);
                    let _ = task.await;
                }
            }
            Ok(())
        }
        _ => unreachable!(),
    }
}
