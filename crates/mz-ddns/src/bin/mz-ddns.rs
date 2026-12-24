//! `mz-ddns` CLI：校验配置、写入/删除凭证、执行单次检查或运行后台 DDNS 循环。

use anyhow::{bail, Context, Result};
use mz_ddns::{
    default_secret_store, run_loop, secret_store_at, DdnsConfig, DdnsUpdater, SecretStore,
};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::watch;

const USAGE: &str = "\
用法:
  mz-ddns validate --config <ddns.json>
  mz-ddns once --config <ddns.json> [--store <secrets.json>]
  mz-ddns run --config <ddns.json> [--store <secrets.json>]
  mz-ddns set-secret --name <凭证名> [--store <secrets.json>]   # 从标准输入读取密钥
  mz-ddns delete-secret --name <凭证名> [--store <secrets.json>]

说明:
  - 配置 JSON 不保存明文 Token/TSIG 密钥，只通过 credential_name 引用凭证存储；
  - 默认凭证存储：Windows 为 DPAPI 加密文件（%LOCALAPPDATA%\\CatClawRemote\\ddns\\secrets.json），
    Linux 为 0600 权限文件（~/.config/catclaw-remote/ddns/secrets.json）；
  - set-secret 从 stdin 读取密钥，避免出现在命令行历史/进程列表；日志不会打印密钥。";

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
    args.next()
        .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
}

fn open_store(store_path: Option<PathBuf>) -> Result<Arc<dyn SecretStore>> {
    match store_path {
        Some(path) => Ok(Arc::new(secret_store_at(path))),
        None => Ok(Arc::new(default_secret_store()?)),
    }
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
    let mut name: Option<String> = None;
    let mut store_path: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => config_path = Some(PathBuf::from(next_value(&mut args, "--config")?)),
            "--name" => name = Some(next_value(&mut args, "--name")?),
            "--store" => store_path = Some(PathBuf::from(next_value(&mut args, "--store")?)),
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }

    match command.as_str() {
        "validate" => {
            let path =
                config_path.ok_or_else(|| anyhow::anyhow!("validate 需要 --config <文件>"))?;
            let config = DdnsConfig::load(&path)?;
            println!(
                "配置有效: provider={} domain={} ttl={}s interval={}s credential={} state={}",
                config.provider.as_str(),
                config.domain,
                config.ttl,
                config.interval_secs,
                config.credential_name(),
                config.state_path().display()
            );
            Ok(())
        }
        "once" | "run" => {
            let path =
                config_path.ok_or_else(|| anyhow::anyhow!("{command} 需要 --config <文件>"))?;
            let config = DdnsConfig::load(&path)?;
            let store = open_store(store_path)?;
            let mut updater = DdnsUpdater::new(config, store)?;
            if command == "once" {
                let outcome = updater.check_once().await?;
                println!("{}", serde_json::to_string_pretty(&outcome)?);
                return Ok(());
            }
            let (cancel_tx, cancel_rx) = watch::channel(false);
            let mut task = tokio::spawn(run_loop(updater, cancel_rx));
            tokio::select! {
                result = &mut task => {
                    result.context("DDNS 任务异常")??;
                }
                _ = tokio::signal::ctrl_c() => {
                    let _ = cancel_tx.send(true);
                    let _ = task.await;
                }
            }
            Ok(())
        }
        "set-secret" => {
            let name = name.ok_or_else(|| anyhow::anyhow!("set-secret 需要 --name <凭证名>"))?;
            let store = open_store(store_path)?;
            let mut value = String::new();
            std::io::stdin()
                .read_to_string(&mut value)
                .context("从标准输入读取凭证失败")?;
            let value = value.trim();
            if value.is_empty() {
                bail!("凭证值为空（请通过标准输入传入）");
            }
            store.set(&name, value)?;
            println!("已保存凭证: {name}");
            Ok(())
        }
        "delete-secret" => {
            let name = name.ok_or_else(|| anyhow::anyhow!("delete-secret 需要 --name <凭证名>"))?;
            let store = open_store(store_path)?;
            let removed = store.delete(&name)?;
            println!(
                "{}",
                if removed {
                    "已删除凭证"
                } else {
                    "凭证不存在"
                }
            );
            Ok(())
        }
        "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => bail!("未知命令: {other}（使用 --help 查看用法）"),
    }
}
