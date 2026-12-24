//! ACME 证书生命周期管理：账户状态持久化、有效证书复用/续期、原子写入与后台续期循环。

use crate::client::{now_unix_secs, AcmeClient, IssuedCertificate};
use crate::config::AcmeConfig;
use crate::http01::Http01Responder;
use crate::jws::{pem_decode, AccountKey};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tracing::{info, warn};

pub const CERT_FILE_NAME: &str = "direct-cert.pem";
pub const KEY_FILE_NAME: &str = "direct-key.pem";
pub const ACCOUNT_STATE_FILE: &str = "acme-account.json";
pub const ACCOUNT_STATE_VERSION: u32 = 1;

/// 确保证书可用后的结果（不含私钥）。
#[derive(Debug, Clone)]
pub struct EnsureResult {
    /// 本次是否重新签发了证书（false 表示复用尚未临近过期的已有证书）。
    pub issued: bool,
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
    pub domains: Vec<String>,
    pub not_after_unix: i64,
    pub days_remaining: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountState {
    version: u32,
    directory_url: String,
    #[serde(default)]
    account_url: Option<String>,
    key_pem: String,
}

/// 解析证书 PEM 的首个证书并返回 `notAfter`（Unix 秒）。
pub fn certificate_not_after(cert_pem: &str) -> Result<i64> {
    let der = pem_decode(cert_pem, "CERTIFICATE").context("PEM 中没有 CERTIFICATE")?;
    let (_, cert) = x509_parser::parse_x509_certificate(&der)
        .map_err(|err| anyhow!("解析 X.509 证书失败: {err}"))?;
    Ok(cert.validity().not_after.timestamp())
}

/// 证书剩余天数（向下取整，可能为负）。
pub fn days_remaining(not_after_unix: i64) -> i64 {
    let delta = not_after_unix - now_unix_secs();
    delta.div_euclid(86_400)
}

/// 确保证书目录中存在有效证书：已有证书剩余有效期超过 `renew_before_days` 时直接复用，
/// 否则启动 HTTP-01 响应器并执行 ACME 签发/续期。
pub async fn ensure_certificate(config: &AcmeConfig, cert_dir: &Path) -> Result<EnsureResult> {
    let config = config.clone().validated()?;
    if let Some(existing) = load_existing(&config, cert_dir)? {
        return Ok(existing);
    }
    let responder = Arc::new(
        Http01Responder::start(&config.http_challenge_bind)
            .await
            .with_context(|| {
                format!(
                    "启动 HTTP-01 响应器失败（{}）；请确认端口 80 可用并已放行入站",
                    config.http_challenge_bind
                )
            })?,
    );
    ensure_certificate_with_responder(&config, cert_dir, responder).await
}

/// 使用调用方提供的 HTTP-01 响应器确保证书（测试/自定义端口场景）。
pub async fn ensure_certificate_with_responder(
    config: &AcmeConfig,
    cert_dir: &Path,
    responder: Arc<Http01Responder>,
) -> Result<EnsureResult> {
    let config = config.clone().validated()?;
    if let Some(existing) = load_existing(&config, cert_dir)? {
        return Ok(existing);
    }
    fs::create_dir_all(cert_dir)
        .with_context(|| format!("创建证书目录失败: {}", cert_dir.display()))?;
    let cert_path = cert_dir.join(CERT_FILE_NAME);
    let key_path = cert_dir.join(KEY_FILE_NAME);
    let account_path = cert_dir.join(ACCOUNT_STATE_FILE);

    let account = load_account_state(&account_path, &config.directory_url)?;
    let (key, account_url) = match account {
        Some(state) => (
            AccountKey::from_pem(&state.key_pem)
                .context("加载 ACME 账户密钥失败（acme-account.json）")?,
            state.account_url,
        ),
        None => {
            let key = AccountKey::generate()?;
            let pem = key.to_pem();
            // 先持久化账户密钥，避免签发中途失败导致密钥丢失。
            let state = AccountState {
                version: ACCOUNT_STATE_VERSION,
                directory_url: config.directory_url.clone(),
                account_url: None,
                key_pem: pem,
            };
            write_json_private(&account_path, &state)?;
            (key, None)
        }
    };
    let key_pem_for_state = key.to_pem();
    let mut client = AcmeClient::new(config.clone(), key, responder, account_url)?;
    let issued: IssuedCertificate = client
        .obtain_certificate()
        .await
        .with_context(|| format!("ACME 签发证书失败: {}", config.domains.join(", ")))?;

    let state = AccountState {
        version: ACCOUNT_STATE_VERSION,
        directory_url: config.directory_url.clone(),
        account_url: client.account_url().map(str::to_string),
        key_pem: key_pem_for_state,
    };
    write_json_private(&account_path, &state)?;
    write_private_file(&cert_path, issued.cert_pem.as_bytes(), false)?;
    write_private_file(&key_path, issued.key_pem.as_bytes(), true)?;

    let days = days_remaining(issued.not_after_unix);
    info!(
        domains = %issued.domains.join(", "),
        not_after_unix = issued.not_after_unix,
        days_remaining = days,
        cert = %cert_path.display(),
        "ACME 证书已签发并写入"
    );
    Ok(EnsureResult {
        issued: true,
        cert_path,
        key_path,
        domains: issued.domains,
        not_after_unix: issued.not_after_unix,
        days_remaining: days,
    })
}

/// 后台续期循环：按 `renewal_check_secs` 周期调用 [`ensure_certificate`]；收到取消信号退出。
///
/// 续期成功会原子替换证书/私钥文件；直连 WSS 网关（`mz-lan`）会检测证书文件变化并热重载
/// TLS 配置（默认每 30 秒检查），无需重启被控端。
pub async fn run_renewal_loop(
    config: AcmeConfig,
    cert_dir: PathBuf,
    mut cancel: watch::Receiver<bool>,
) -> Result<()> {
    let config = config.validated()?;
    let interval = Duration::from_secs(config.renewal_check_secs.max(1));
    loop {
        let wait = match ensure_certificate(&config, &cert_dir).await {
            Ok(result) => {
                if result.issued {
                    info!(
                        domains = %result.domains.join(", "),
                        days_remaining = result.days_remaining,
                        cert = %result.cert_path.display(),
                        "ACME 证书续期完成（直连网关将在检测到文件变化后热重载）"
                    );
                } else {
                    info!(
                        domains = %result.domains.join(", "),
                        days_remaining = result.days_remaining,
                        "ACME 证书仍然有效，暂不续期"
                    );
                }
                interval
            }
            Err(err) => {
                warn!(
                    error = %format!("{err:#}"),
                    "ACME 证书检查/续期失败，稍后重试"
                );
                interval.min(Duration::from_secs(900))
            }
        };
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            changed = cancel.changed() => {
                if changed.is_err() || *cancel.borrow() {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn load_existing(config: &AcmeConfig, cert_dir: &Path) -> Result<Option<EnsureResult>> {
    let cert_path = cert_dir.join(CERT_FILE_NAME);
    let key_path = cert_dir.join(KEY_FILE_NAME);
    if !cert_path.exists() || !key_path.exists() {
        return Ok(None);
    }
    let cert_pem = fs::read_to_string(&cert_path)
        .with_context(|| format!("读取已有证书失败: {}", cert_path.display()))?;
    let key_pem = fs::read_to_string(&key_path)
        .with_context(|| format!("读取已有私钥失败: {}", key_path.display()))?;
    if !key_pem.contains("PRIVATE KEY") {
        tracing::warn!(key = %key_path.display(), "已有私钥文件格式异常，将重新签发 ACME 证书");
        return Ok(None);
    }
    let not_after_unix = match certificate_not_after(&cert_pem) {
        Ok(value) => value,
        Err(err) => {
            tracing::warn!(error = %format!("{err:#}"), "解析已有证书失败，将重新签发 ACME 证书");
            return Ok(None);
        }
    };
    let renew_before = config.renew_before_days as i64 * 86_400;
    if not_after_unix <= now_unix_secs() + renew_before {
        info!(
            days_remaining = days_remaining(not_after_unix),
            renew_before_days = config.renew_before_days,
            "已有 ACME 证书已过期或临近续期，准备重新签发"
        );
        return Ok(None);
    }
    Ok(Some(EnsureResult {
        issued: false,
        cert_path,
        key_path,
        domains: config.domains.clone(),
        not_after_unix,
        days_remaining: days_remaining(not_after_unix),
    }))
}

fn load_account_state(path: &Path, directory_url: &str) -> Result<Option<AccountState>> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("读取 ACME 账户状态失败: {}", path.display()))?;
    let state: AccountState = serde_json::from_str(&raw)
        .with_context(|| format!("解析 ACME 账户状态失败: {}", path.display()))?;
    if state.version != ACCOUNT_STATE_VERSION {
        bail!(
            "ACME 账户状态版本不受支持: {}（期望 {ACCOUNT_STATE_VERSION}）",
            state.version
        );
    }
    if state.directory_url != directory_url {
        warn!(
            old_directory = %state.directory_url,
            new_directory = directory_url,
            "ACME 目录已变更，将使用新账户密钥重新注册"
        );
        return Ok(None);
    }
    Ok(Some(state))
}

fn write_json_private(path: &Path, value: &impl Serialize) -> Result<()> {
    let json = serde_json::to_string_pretty(value).context("序列化 ACME 账户状态失败")?;
    write_private_file(path, format!("{json}\n").as_bytes(), true)
}

fn write_private_file(path: &Path, contents: &[u8], private: bool) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建目录失败: {}", parent.display()))?;
        }
    }
    let tmp = tmp_path_for(path);
    fs::write(&tmp, contents)
        .with_context(|| format!("写入临时文件失败: {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if private { 0o600 } else { 0o644 };
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = private;
    #[cfg(windows)]
    {
        if path.exists() {
            let _ = fs::remove_file(path);
        }
    }
    fs::rename(&tmp, path).with_context(|| format!("保存文件失败: {}", path.display()))?;
    Ok(())
}

fn tmp_path_for(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}
