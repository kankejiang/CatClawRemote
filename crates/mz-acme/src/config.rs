//! ACME 配置（JSON）与校验。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const LETSENCRYPT_DIRECTORY_URL: &str = "https://acme-v02.api.letsencrypt.org/directory";
pub const DEFAULT_HTTP_CHALLENGE_BIND: &str = "0.0.0.0:80";
pub const DEFAULT_RENEW_BEFORE_DAYS: u32 = 30;
pub const DEFAULT_POLL_TIMEOUT_SECS: u64 = 120;
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 1000;
pub const DEFAULT_RENEWAL_CHECK_SECS: u64 = 12 * 3600;

/// ACME（RFC 8555）签发与续期配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcmeConfig {
    /// ACME 目录 URL（默认 Let's Encrypt 生产环境；测试可指向本地模拟 CA）。
    #[serde(default = "default_directory_url")]
    pub directory_url: String,
    /// 证书 SAN 域名列表（至少一个；HTTP-01 不支持通配符）。
    pub domains: Vec<String>,
    /// 账户联系邮箱（可选）。
    #[serde(default)]
    pub contact_email: Option<String>,
    /// HTTP-01 质询响应服务器监听地址（默认 `0.0.0.0:80`）。
    #[serde(default = "default_http_challenge_bind")]
    pub http_challenge_bind: String,
    /// 证书剩余有效期少于该天数时续期（默认 30 天）。
    #[serde(default = "default_renew_before_days")]
    pub renew_before_days: u32,
    /// 等待授权/订单状态变为 valid 的超时秒数。
    #[serde(default = "default_poll_timeout_secs")]
    pub poll_timeout_secs: u64,
    /// 轮询授权/订单状态的间隔毫秒数。
    #[serde(default = "default_poll_interval_ms")]
    pub poll_interval_ms: u64,
    /// 后台续期检查周期秒数（默认 12 小时）。
    #[serde(default = "default_renewal_check_secs")]
    pub renewal_check_secs: u64,
}

fn default_directory_url() -> String {
    LETSENCRYPT_DIRECTORY_URL.to_string()
}

fn default_http_challenge_bind() -> String {
    DEFAULT_HTTP_CHALLENGE_BIND.to_string()
}

fn default_renew_before_days() -> u32 {
    DEFAULT_RENEW_BEFORE_DAYS
}

fn default_poll_timeout_secs() -> u64 {
    DEFAULT_POLL_TIMEOUT_SECS
}

fn default_poll_interval_ms() -> u64 {
    DEFAULT_POLL_INTERVAL_MS
}

fn default_renewal_check_secs() -> u64 {
    DEFAULT_RENEWAL_CHECK_SECS
}

impl AcmeConfig {
    pub fn from_json_str(input: &str) -> Result<Self> {
        let config: Self = serde_json::from_str(input).context("解析 ACME 配置 JSON 失败")?;
        config.validated()
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("读取 ACME 配置文件失败: {}", path.display()))?;
        Self::from_json_str(&raw)
            .with_context(|| format!("校验 ACME 配置文件失败: {}", path.display()))
    }

    pub fn to_json_pretty(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("序列化 ACME 配置失败")
    }

    pub fn validated(mut self) -> Result<Self> {
        let directory = self.directory_url.trim().trim_end_matches('/').to_string();
        if !(directory.starts_with("https://") || directory.starts_with("http://")) {
            bail!("directory_url 必须以 https:// 或 http:// 开头");
        }
        if directory.chars().any(|c| c.is_whitespace()) {
            bail!("directory_url 不能包含空白");
        }
        self.directory_url = directory;

        let mut domains = Vec::new();
        for raw in &self.domains {
            let domain = raw.trim().trim_end_matches('.').to_ascii_lowercase();
            if domain.is_empty() {
                bail!("domains 不能包含空域名");
            }
            if domain.contains('*') {
                bail!("HTTP-01 不支持通配符域名: {domain}");
            }
            if domain.chars().any(|c| c.is_whitespace() || c.is_control())
                || !domain
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
            {
                bail!("非法域名: {raw}");
            }
            if !domain.contains('.') {
                bail!("域名必须包含点号: {domain}");
            }
            if !domains.contains(&domain) {
                domains.push(domain);
            }
        }
        if domains.is_empty() {
            bail!("domains 至少需要一个域名");
        }
        self.domains = domains;

        if let Some(email) = &self.contact_email {
            let trimmed = email.trim();
            if !trimmed.contains('@') || trimmed.chars().any(|c| c.is_whitespace()) {
                bail!("contact_email 格式无效");
            }
            self.contact_email = Some(trimmed.to_string());
        }
        self.http_challenge_bind = self.http_challenge_bind.trim().to_string();
        if self.http_challenge_bind.is_empty()
            || self.http_challenge_bind.chars().any(|c| c.is_whitespace())
        {
            bail!("http_challenge_bind 无效");
        }
        if self.renew_before_days == 0 {
            bail!("renew_before_days 必须大于 0");
        }
        if self.poll_timeout_secs == 0 {
            bail!("poll_timeout_secs 必须大于 0");
        }
        if self.poll_interval_ms == 0 {
            bail!("poll_interval_ms 必须大于 0");
        }
        if self.renewal_check_secs == 0 {
            bail!("renewal_check_secs 必须大于 0");
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes_config() {
        let config = AcmeConfig::from_json_str(
            r#"{
                "domains": ["PC.Example.COM."],
                "contact_email": "ops@example.com",
                "http_challenge_bind": "127.0.0.1:8080",
                "directory_url": "https://acme.example/directory/"
            }"#,
        )
        .unwrap();
        assert_eq!(config.domains, vec!["pc.example.com".to_string()]);
        assert_eq!(config.directory_url, "https://acme.example/directory");
        assert_eq!(config.renew_before_days, DEFAULT_RENEW_BEFORE_DAYS);
        assert_eq!(config.poll_timeout_secs, DEFAULT_POLL_TIMEOUT_SECS);
    }

    #[test]
    fn rejects_invalid_configs() {
        assert!(AcmeConfig::from_json_str(r#"{"domains":[]}"#).is_err());
        assert!(AcmeConfig::from_json_str(r#"{"domains":["*.example.com"]}"#).is_err());
        assert!(AcmeConfig::from_json_str(r#"{"domains":["localhost"]}"#).is_err());
        assert!(AcmeConfig::from_json_str(
            r#"{"domains":["pc.example.com"],"directory_url":"ftp://acme.example"}"#
        )
        .is_err());
        assert!(AcmeConfig::from_json_str(
            r#"{"domains":["pc.example.com"],"contact_email":"not-an-email"}"#
        )
        .is_err());
        assert!(AcmeConfig::from_json_str(
            r#"{"domains":["pc.example.com"],"directory_url":"https://acme.example","unknown":1}"#
        )
        .is_err());
    }
}
