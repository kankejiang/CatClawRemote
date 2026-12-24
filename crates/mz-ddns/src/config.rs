//! DDNS 配置与校验（T3.11）。
//!
//! 配置文件为 JSON，**不保存明文凭证**：只通过 `credential_name` 引用凭据存储中的条目
//! （Windows 使用 DPAPI 加密文件，Linux 使用 0600 权限文件，测试使用内存存储）。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 默认记录 TTL（秒）；ADR-0002 要求 60–120 秒。
pub const DEFAULT_TTL_SECS: u32 = 120;
pub const MIN_TTL_SECS: u32 = 60;
pub const MAX_TTL_SECS: u32 = 120;
/// 默认轮询间隔（秒）。
pub const DEFAULT_INTERVAL_SECS: u64 = 300;
/// 默认 STUN 服务器（双栈域名；IPv4/IPv6 分别解析后探测）。
pub const DEFAULT_STUN_SERVER: &str = "stun.cloudflare.com:3478";
/// 本地地址变化检测间隔（秒）；检测到变化时立即触发一次 DDNS 检查。
pub const LOCAL_WATCH_SECS: u64 = 15;

/// DDNS 服务商类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DdnsProviderKind {
    Cloudflare,
    Duckdns,
    Rfc2136,
}

impl DdnsProviderKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cloudflare => "cloudflare",
            Self::Duckdns => "duckdns",
            Self::Rfc2136 => "rfc2136",
        }
    }
}

/// 被控端 DDNS 配置（JSON 序列化；字段均为非敏感配置）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DdnsConfig {
    pub provider: DdnsProviderKind,
    /// 主记录域名，例如 `pc.example.com` 或 `myhost.duckdns.org`。
    pub domain: String,
    /// 记录 TTL（60–120 秒）。
    #[serde(default = "default_ttl_secs")]
    pub ttl: u32,
    /// 周期探测间隔（秒，默认 300）。
    #[serde(default = "default_interval_secs")]
    pub interval_secs: u64,
    /// 凭证存储条目名；`None` 时使用 `ddns:<provider>:<domain>`。
    #[serde(default)]
    pub credential_name: Option<String>,
    /// API 地址覆盖（自建代理/测试用）；`None` 使用各服务商官方地址。
    #[serde(default)]
    pub api_base: Option<String>,
    /// Cloudflare Zone ID。
    #[serde(default)]
    pub zone_id: Option<String>,
    /// Cloudflare 是否启用 CDN 代理（DDNS 直连场景通常必须为 false）。
    #[serde(default)]
    pub proxied: bool,
    /// DuckDNS 子域名列表（逗号分隔）；`None` 时从 `domain` 去掉 `.duckdns.org` 推导。
    #[serde(default)]
    pub domains: Option<String>,
    /// RFC 2136 区域名（例如 `example.com`）。
    #[serde(default)]
    pub zone: Option<String>,
    /// RFC 2136 主 DNS 服务器地址（`ip:port` 或 `host:port`，默认端口 53）。
    #[serde(default)]
    pub server: Option<String>,
    /// RFC 2136 TSIG 密钥名。
    #[serde(default)]
    pub key_name: Option<String>,
    /// RFC 2136 TSIG 算法：`hmac-sha256`（默认）/ `hmac-sha384` / `hmac-sha512`。
    #[serde(default)]
    pub algorithm: Option<String>,
    /// IPv4 STUN 服务器列表；`None` 使用默认；空列表关闭 IPv4 探测。
    #[serde(default)]
    pub stun_ipv4: Option<Vec<String>>,
    /// IPv6 STUN 服务器列表；`None` 使用默认；空列表关闭 IPv6 探测（如无 IPv6 网络）。
    #[serde(default)]
    pub stun_ipv6: Option<Vec<String>>,
    /// 状态文件（记录最近成功更新的公网地址）；`None` 使用默认目录。
    #[serde(default)]
    pub state_file: Option<PathBuf>,
}

fn default_ttl_secs() -> u32 {
    DEFAULT_TTL_SECS
}

fn default_interval_secs() -> u64 {
    DEFAULT_INTERVAL_SECS
}

impl DdnsConfig {
    /// 从 JSON 字符串解析配置并规范化/校验。
    pub fn from_json_str(input: &str) -> Result<Self> {
        let config: Self = serde_json::from_str(input).context("解析 DDNS 配置 JSON 失败")?;
        config.validated()
    }

    /// 从文件读取并校验配置。
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("读取 DDNS 配置文件失败: {}", path.display()))?;
        Self::from_json_str(&raw)
            .with_context(|| format!("校验 DDNS 配置文件失败: {}", path.display()))
    }

    /// 输出格式化 JSON（不含任何凭证）。
    pub fn to_json_pretty(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("序列化 DDNS 配置失败")
    }

    /// 规范化并校验配置。
    pub fn validated(mut self) -> Result<Self> {
        self.domain = normalize_name(&self.domain);
        if self.domain.is_empty() {
            bail!("domain 不能为空");
        }
        if self
            .domain
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        {
            bail!("domain 不能包含空白或控制字符");
        }
        if !(MIN_TTL_SECS..=MAX_TTL_SECS).contains(&self.ttl) {
            bail!(
                "ttl 必须在 {MIN_TTL_SECS}–{MAX_TTL_SECS} 秒之间（当前 {}）",
                self.ttl
            );
        }
        if self.interval_secs == 0 {
            bail!("interval_secs 必须大于 0");
        }
        if let Some(api_base) = &self.api_base {
            let trimmed = api_base.trim().trim_end_matches('/').to_string();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                bail!("api_base 必须以 http:// 或 https:// 开头");
            }
            if trimmed.chars().any(|c| c.is_whitespace()) {
                bail!("api_base 不能包含空白");
            }
            self.api_base = Some(trimmed);
        }
        if let Some(name) = &self.credential_name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                bail!("credential_name 不能为空字符串");
            }
            self.credential_name = Some(trimmed.to_string());
        }
        self.stun_ipv4 = normalize_list(self.stun_ipv4, "stun_ipv4")?;
        self.stun_ipv6 = normalize_list(self.stun_ipv6, "stun_ipv6")?;

        match self.provider {
            DdnsProviderKind::Cloudflare => {
                self.require_non_empty(self.zone_id.as_deref(), "zone_id")?;
                self.zone_id = Some(self.zone_id.as_deref().unwrap().trim().to_string());
            }
            DdnsProviderKind::Duckdns => {
                if let Some(domains) = &self.domains {
                    let trimmed = domains.trim().to_string();
                    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace()) {
                        bail!("domains 必须为非空、以逗号分隔的子域名");
                    }
                    self.domains = Some(trimmed);
                } else {
                    let derived = self
                        .domain
                        .strip_suffix(".duckdns.org")
                        .or_else(|| self.domain.strip_suffix(".duckdns.com"))
                        .unwrap_or(&self.domain)
                        .to_string();
                    if derived.is_empty() {
                        bail!("无法从 domain 推导 DuckDNS 子域名，请显式配置 domains");
                    }
                    self.domains = Some(derived);
                }
            }
            DdnsProviderKind::Rfc2136 => {
                self.require_non_empty(self.zone.as_deref(), "zone")?;
                self.require_non_empty(self.server.as_deref(), "server")?;
                self.require_non_empty(self.key_name.as_deref(), "key_name")?;
                self.zone = Some(normalize_name(self.zone.as_deref().unwrap()));
                if self.zone.as_deref().unwrap().is_empty() {
                    bail!("zone 规范化后为空");
                }
                self.server = Some(self.server.as_deref().unwrap().trim().to_string());
                self.key_name = Some(normalize_name(self.key_name.as_deref().unwrap()));
                if self.key_name.as_deref().unwrap().is_empty() {
                    bail!("key_name 规范化后为空");
                }
                let algorithm = self
                    .algorithm
                    .as_deref()
                    .unwrap_or("hmac-sha256")
                    .trim()
                    .trim_end_matches('.')
                    .to_ascii_lowercase();
                match algorithm.as_str() {
                    "hmac-sha256" | "hmac-sha384" | "hmac-sha512" => {
                        self.algorithm = Some(algorithm);
                    }
                    other => bail!(
                        "不支持的 TSIG 算法: {other}（支持 hmac-sha256/hmac-sha384/hmac-sha512）"
                    ),
                }
            }
        }
        Ok(self)
    }

    fn require_non_empty(&self, value: Option<&str>, field: &str) -> Result<()> {
        match value.map(str::trim) {
            Some(v) if !v.is_empty() => Ok(()),
            _ => bail!("provider={} 需要配置 {field}", self.provider.as_str()),
        }
    }

    /// 凭证存储条目名（未显式配置时按 provider + domain 生成）。
    pub fn credential_name(&self) -> String {
        self.credential_name
            .clone()
            .unwrap_or_else(|| format!("ddns:{}:{}", self.provider.as_str(), self.domain))
    }

    /// Cloudflare API 基础地址（默认官方 v4 API）。
    pub fn cloudflare_api_base(&self) -> &str {
        self.api_base
            .as_deref()
            .unwrap_or("https://api.cloudflare.com/client/v4")
    }

    /// DuckDNS 更新地址（默认官方地址）。
    pub fn duckdns_api_base(&self) -> &str {
        self.api_base
            .as_deref()
            .unwrap_or("https://www.duckdns.org")
    }

    /// 状态文件路径。
    pub fn state_path(&self) -> PathBuf {
        self.state_file.clone().unwrap_or_else(|| {
            default_ddns_dir().join(format!("state-{}.json", sanitize_name(&self.domain)))
        })
    }

    /// IPv4 STUN 服务器列表（空列表表示关闭）。
    pub fn stun_servers_v4(&self) -> Vec<String> {
        self.stun_ipv4
            .clone()
            .unwrap_or_else(|| vec![DEFAULT_STUN_SERVER.to_string()])
    }

    /// IPv6 STUN 服务器列表（空列表表示关闭）。
    pub fn stun_servers_v6(&self) -> Vec<String> {
        self.stun_ipv6
            .clone()
            .unwrap_or_else(|| vec![DEFAULT_STUN_SERVER.to_string()])
    }
}

fn normalize_name(value: &str) -> String {
    value.trim().trim_end_matches('.').to_ascii_lowercase()
}

fn normalize_list(value: Option<Vec<String>>, field: &str) -> Result<Option<Vec<String>>> {
    let Some(items) = value else {
        return Ok(None);
    };
    let mut normalized = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim().to_string();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace()) {
            bail!("{field} 包含空的或非法的服务器地址");
        }
        normalized.push(trimmed);
    }
    Ok(Some(normalized))
}

fn sanitize_name(domain: &str) -> String {
    domain
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// 默认 DDNS 配置目录（Windows `%LOCALAPPDATA%\CatClawRemote\ddns`，Linux `~/.config/catclaw-remote/ddns`）。
pub fn default_ddns_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("CatClawRemote").join("ddns");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("catclaw-remote")
                .join("ddns");
        }
    }
    PathBuf::from(".catclaw-remote").join("ddns")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_cloudflare_config_and_normalizes() {
        let config = DdnsConfig::from_json_str(
            r#"{
                "provider": "cloudflare",
                "domain": " PC.Example.COM. ",
                "zone_id": "zone-123",
                "ttl": 90,
                "api_base": "https://api.example.test/v4/"
            }"#,
        )
        .expect("配置应通过校验");
        assert_eq!(config.domain, "pc.example.com");
        assert_eq!(config.ttl, 90);
        assert_eq!(config.interval_secs, DEFAULT_INTERVAL_SECS);
        assert_eq!(
            config.api_base.as_deref(),
            Some("https://api.example.test/v4")
        );
        assert_eq!(config.credential_name(), "ddns:cloudflare:pc.example.com");
        assert!(config.stun_servers_v4().iter().any(|s| s.contains("stun")));
        let debug = format!("{config:?}");
        assert!(!debug.contains("token"));
    }

    #[test]
    fn rejects_invalid_ttl_and_missing_provider_fields() {
        let base = |extra: &str| {
            format!(
                r#"{{"provider":"cloudflare","domain":"pc.example.com","zone_id":"z" {extra}}}"#
            )
        };
        assert!(DdnsConfig::from_json_str(&base(r#", "ttl": 59"#)).is_err());
        assert!(DdnsConfig::from_json_str(&base(r#", "ttl": 121"#)).is_err());
        assert!(DdnsConfig::from_json_str(&base(r#", "ttl": 60"#)).is_ok());
        assert!(DdnsConfig::from_json_str(&base(r#", "ttl": 120"#)).is_ok());

        let missing_zone = r#"{"provider":"cloudflare","domain":"pc.example.com"}"#;
        assert!(DdnsConfig::from_json_str(missing_zone).is_err());

        let missing_duck = r#"{"provider":"duckdns","domain":"bad host.duckdns.org"}"#;
        assert!(DdnsConfig::from_json_str(missing_duck).is_err());

        let rfc_missing =
            r#"{"provider":"rfc2136","domain":"pc.example.com","zone":"example.com"}"#;
        assert!(DdnsConfig::from_json_str(rfc_missing).is_err());
    }

    #[test]
    fn derives_duckdns_and_rfc2136_fields() {
        let duck =
            DdnsConfig::from_json_str(r#"{"provider":"duckdns","domain":"myhome.duckdns.org"}"#)
                .unwrap();
        assert_eq!(duck.domains.as_deref(), Some("myhome"));
        assert_eq!(duck.duckdns_api_base(), "https://www.duckdns.org");
        assert_eq!(
            duck.state_path().file_name().unwrap().to_str().unwrap(),
            "state-myhome.duckdns.org.json"
        );

        let rfc = DdnsConfig::from_json_str(
            r#"{
                "provider":"rfc2136",
                "domain":"pc.example.com",
                "zone":"Example.COM.",
                "server":"127.0.0.1:5353",
                "key_name":"ddns-key.",
                "stun_ipv6": [],
                "ttl": 60
            }"#,
        )
        .unwrap();
        assert_eq!(rfc.zone.as_deref(), Some("example.com"));
        assert_eq!(rfc.key_name.as_deref(), Some("ddns-key"));
        assert_eq!(rfc.algorithm.as_deref(), Some("hmac-sha256"));
        assert_eq!(rfc.stun_servers_v6().len(), 0);
        assert_eq!(rfc.stun_servers_v4().len(), 1);
    }
}
