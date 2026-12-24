//! DDNS 更新编排：STUN 探测 → 比较状态 → 调用服务商 → 保存状态；周期/退避/网络变化触发循环。

use crate::config::{DdnsConfig, LOCAL_WATCH_SECS};
use crate::provider::{build_http_client, AddressUpdate, Provider, ProviderOutcome};
use crate::secret::SecretStore;
use crate::state::{now_unix_ms, DdnsState};
use crate::stun::{probe_dual_stack, StunProbeConfig, DEFAULT_ATTEMPTS, DEFAULT_TIMEOUT};
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::time::{sleep_until, Instant};

const BACKOFF_BASE_SECS: u64 = 30;
const BACKOFF_MAX_SECS: u64 = 15 * 60;

/// 单次 DDNS 检查结果（已脱敏，可安全记录日志）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckOutcome {
    pub provider: String,
    pub domain: String,
    pub probed_ipv4: Option<Ipv4Addr>,
    pub probed_ipv6: Option<Ipv6Addr>,
    /// 探测到的公网地址相对上次成功状态是否发生变化。
    pub changed: bool,
    /// 服务商是否实际写入了记录（Cloudflare 当前记录已一致时为 false）。
    pub updated: bool,
    /// 已写入/确认的记录摘要，如 `A->203.0.113.10`。
    pub records: Vec<String>,
    pub detail: String,
}

/// DDNS 更新器。
pub struct DdnsUpdater {
    config: DdnsConfig,
    provider: Provider,
    secret_store: Arc<dyn SecretStore>,
    http: reqwest::Client,
    state: DdnsState,
    state_path: PathBuf,
    stun: StunProbeConfig,
}

impl DdnsUpdater {
    /// 从已校验配置与凭证存储创建更新器，并加载状态文件（不存在时使用空状态）。
    pub fn new(config: DdnsConfig, secret_store: Arc<dyn SecretStore>) -> Result<Self> {
        let config = config.validated()?;
        let provider = Provider::from_config(&config)?;
        let provider_kind = provider.kind();
        let state_path = config.state_path();
        let state = DdnsState::load(&state_path, provider_kind, &config.domain)?
            .unwrap_or_else(|| DdnsState::empty(provider_kind, &config.domain));
        let http = build_http_client()?;
        Ok(Self {
            config,
            provider,
            secret_store,
            http,
            state,
            state_path,
            stun: StunProbeConfig {
                timeout: DEFAULT_TIMEOUT,
                attempts: DEFAULT_ATTEMPTS,
            },
        })
    }

    /// 覆盖 STUN 超时/重试参数（测试或受限网络）。
    pub fn with_stun_config(mut self, stun: StunProbeConfig) -> Self {
        self.stun = stun;
        self
    }

    /// 覆盖 HTTP 客户端（测试注入）。
    pub fn with_http_client(mut self, http: reqwest::Client) -> Self {
        self.http = http;
        self
    }

    pub fn config(&self) -> &DdnsConfig {
        &self.config
    }

    pub fn state(&self) -> &DdnsState {
        &self.state
    }

    pub fn state_path(&self) -> &std::path::Path {
        &self.state_path
    }

    pub fn credential_name(&self) -> String {
        self.config.credential_name()
    }

    /// 执行一次 DDNS 检查与按需更新。
    pub async fn check_once(&mut self) -> Result<CheckOutcome> {
        let probe = probe_dual_stack(
            &self.config.stun_servers_v4(),
            &self.config.stun_servers_v6(),
            self.stun,
        )
        .await;
        if probe.is_empty() {
            let detail = if probe.errors.is_empty() {
                "STUN 探测未返回任何公网地址".to_string()
            } else {
                probe.errors.join("; ")
            };
            return Err(anyhow!("STUN 探测失败: {detail}"));
        }
        if !probe.errors.is_empty() {
            tracing::debug!(
                provider = self.provider.kind(),
                domain = %self.config.domain,
                errors = %probe.errors.join("; "),
                "DDNS 部分地址族探测失败，继续使用可用地址族"
            );
        }

        let changed_ipv4 = probe
            .ipv4
            .map(|ip| self.state.ipv4 != Some(ip))
            .unwrap_or(false);
        let changed_ipv6 = probe
            .ipv6
            .map(|ip| self.state.ipv6 != Some(ip))
            .unwrap_or(false);
        let now = now_unix_ms();

        if !changed_ipv4 && !changed_ipv6 {
            self.state.last_checked_at_ms = now;
            self.state.save(&self.state_path)?;
            let detail = "公网地址未变化，跳过更新".to_string();
            tracing::debug!(
                provider = self.provider.kind(),
                domain = %self.config.domain,
                ipv4 = ?probe.ipv4,
                ipv6 = ?probe.ipv6,
                "{detail}"
            );
            return Ok(CheckOutcome {
                provider: self.provider.kind().to_string(),
                domain: self.config.domain.clone(),
                probed_ipv4: probe.ipv4,
                probed_ipv6: probe.ipv6,
                changed: false,
                updated: false,
                records: Vec::new(),
                detail,
            });
        }

        let credential_name = self.config.credential_name();
        let secret = self
            .secret_store
            .get(&credential_name)?
            .ok_or_else(|| {
                anyhow!(
                    "未找到 DDNS 凭证 `{credential_name}`，请先运行 `mz-ddns set-secret --name {credential_name}` 写入"
                )
            })?;

        let target_v4 = probe.ipv4.or(self.state.ipv4);
        let target_v6 = probe.ipv6.or(self.state.ipv6);
        let update = AddressUpdate {
            ipv4: target_v4,
            ipv6: target_v6,
            changed_ipv4,
            changed_ipv6,
            ttl: self.config.ttl,
        };
        let outcome = self.provider.update(&self.http, &secret, &update).await?;
        let (updated, records) = match outcome {
            ProviderOutcome::Updated { records } => (true, records),
            ProviderOutcome::NoChange => (false, Vec::new()),
        };

        // 仅在服务商确认成功后写入状态（失败时保留旧状态，下一轮会重试）。
        self.state.ipv4 = target_v4;
        self.state.ipv6 = target_v6;
        self.state.updated_at_ms = now;
        self.state.last_checked_at_ms = now;
        self.state.save(&self.state_path)?;

        let detail = if updated {
            format!("已更新 DDNS 记录: {}", records.join(", "))
        } else {
            "服务商当前记录已与目标地址一致，无需写入".to_string()
        };
        tracing::info!(
            provider = self.provider.kind(),
            domain = %self.config.domain,
            ipv4 = ?target_v4,
            ipv6 = ?target_v6,
            updated,
            "{detail}"
        );
        Ok(CheckOutcome {
            provider: self.provider.kind().to_string(),
            domain: self.config.domain.clone(),
            probed_ipv4: probe.ipv4,
            probed_ipv6: probe.ipv6,
            changed: true,
            updated,
            records,
            detail,
        })
    }
}

/// 指数退避：第 1 次失败 30s，之后翻倍，封顶 15 分钟。
pub fn backoff_delay(consecutive_failures: u32) -> Duration {
    if consecutive_failures == 0 {
        return Duration::ZERO;
    }
    let exponent = consecutive_failures.saturating_sub(1).min(10);
    let secs = BACKOFF_BASE_SECS
        .saturating_mul(1u64 << exponent)
        .min(BACKOFF_MAX_SECS);
    Duration::from_secs(secs)
}

/// 后台循环：启动立即检查、按 `interval_secs` 周期检查、失败指数退避、本地出口地址变化时立即触发。
///
/// `cancel` 收到 `true` 或关闭时退出循环。
pub async fn run_loop(mut updater: DdnsUpdater, mut cancel: watch::Receiver<bool>) -> Result<()> {
    let interval = Duration::from_secs(updater.config.interval_secs.max(1));
    let mut consecutive_failures: u32 = 0;
    let mut next_check = Instant::now();
    let mut local_watch = tokio::time::interval(Duration::from_secs(LOCAL_WATCH_SECS));
    local_watch.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    local_watch.tick().await; // 消耗首次立即触发的 tick
    let mut last_local = local_route_addrs().await;

    loop {
        if *cancel.borrow() {
            break;
        }
        if Instant::now() >= next_check {
            match updater.check_once().await {
                Ok(outcome) => {
                    consecutive_failures = 0;
                    next_check = Instant::now() + interval;
                    if outcome.updated {
                        tracing::info!(
                            provider = %outcome.provider,
                            domain = %outcome.domain,
                            records = %outcome.records.join(", "),
                            "DDNS 更新成功"
                        );
                    } else {
                        tracing::debug!(
                            provider = %outcome.provider,
                            domain = %outcome.domain,
                            detail = %outcome.detail,
                            "DDNS 无需更新"
                        );
                    }
                }
                Err(err) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    let delay = backoff_delay(consecutive_failures);
                    next_check = Instant::now() + delay;
                    tracing::warn!(
                        provider = updater.provider.kind(),
                        domain = %updater.config.domain,
                        failures = consecutive_failures,
                        retry_in_secs = delay.as_secs(),
                        error = %format!("{err:#}"),
                        "DDNS 检查/更新失败，稍后重试"
                    );
                }
            }
            if let Some(local) = local_route_addrs().await {
                last_local = Some(local);
            }
        }

        let sleep = sleep_until(next_check);
        tokio::pin!(sleep);
        tokio::select! {
            _ = &mut sleep => {},
            changed = cancel.changed() => {
                if changed.is_err() || *cancel.borrow() {
                    break;
                }
            }
            _ = local_watch.tick() => {
                if let Some(current) = local_route_addrs().await {
                    if last_local != Some(current) {
                        tracing::info!(
                            provider = updater.provider.kind(),
                            domain = %updater.config.domain,
                            "检测到本地网络出口地址变化，立即检查 DDNS"
                        );
                        last_local = Some(current);
                        next_check = Instant::now();
                    }
                }
            }
        }
    }
    Ok(())
}

/// 探测本机到公网默认路由使用的出口地址（不发包，仅 UDP connect 路由选择）。
async fn local_route_addrs() -> Option<(Option<Ipv4Addr>, Option<Ipv6Addr>)> {
    let v4_socket = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    let _ = v4_socket.connect("1.1.1.1:53").await;
    let v4 = v4_socket
        .local_addr()
        .ok()
        .and_then(|addr| match addr.ip() {
            std::net::IpAddr::V4(ip) => Some(ip),
            _ => None,
        });
    let v6 = match UdpSocket::bind("[::]:0").await {
        Ok(socket) => {
            let _ = socket.connect("[2606:4700:4700::1111]:53").await;
            socket.local_addr().ok().and_then(|addr| match addr.ip() {
                std::net::IpAddr::V6(ip) => Some(ip),
                _ => None,
            })
        }
        Err(_) => None,
    };
    if v4.is_none() && v6.is_none() {
        return None;
    }
    Some((v4, v6))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_is_exponential_and_capped() {
        assert_eq!(backoff_delay(0), Duration::ZERO);
        assert_eq!(backoff_delay(1), Duration::from_secs(30));
        assert_eq!(backoff_delay(2), Duration::from_secs(60));
        assert_eq!(backoff_delay(3), Duration::from_secs(120));
        assert_eq!(backoff_delay(4), Duration::from_secs(240));
        assert_eq!(backoff_delay(5), Duration::from_secs(480));
        assert_eq!(backoff_delay(6), Duration::from_secs(900));
        assert_eq!(backoff_delay(20), Duration::from_secs(900));
    }
}
