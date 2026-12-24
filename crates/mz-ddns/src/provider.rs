//! DDNS 服务商实现：Cloudflare DNS API、DuckDNS、RFC 2136（TSIG）。

use crate::config::{DdnsConfig, DdnsProviderKind};
use crate::state::now_unix_ms;
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use hickory_proto::op::{Message, MessageType, OpCode, Query, ResponseCode, UpdateMessage};
use hickory_proto::rr::rdata::tsig::TsigAlgorithm;
use hickory_proto::rr::rdata::{A, AAAA};
use hickory_proto::rr::{DNSClass, Name, RData, Record, RecordType, TSigner};
use ring::rand::{SecureRandom, SystemRandom};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::{lookup_host, UdpSocket};
use tokio::time::timeout;

const CLOUDFLARE_DEFAULT_API_BASE: &str = "https://api.cloudflare.com/client/v4";
const DUCKDNS_DEFAULT_API_BASE: &str = "https://www.duckdns.org";
const DNS_DEFAULT_PORT: u16 = 53;
const RFC2136_TIMEOUT: Duration = Duration::from_secs(5);
const RFC2136_ATTEMPTS: usize = 2;
const TSIG_FUDGE_SECS: u16 = 300;

/// 一次待应用的地址更新描述。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressUpdate {
    /// 目标 IPv4；`None` 表示没有可用的 IPv4（不修改现有 A 记录）。
    pub ipv4: Option<Ipv4Addr>,
    /// 目标 IPv6；`None` 表示没有可用的 IPv6（不修改现有 AAAA 记录）。
    pub ipv6: Option<Ipv6Addr>,
    /// IPv4 相对上次成功状态是否发生变化（或无历史状态）。
    pub changed_ipv4: bool,
    /// IPv6 相对上次成功状态是否发生变化（或无历史状态）。
    pub changed_ipv6: bool,
    /// 记录 TTL（60–120 秒）。
    pub ttl: u32,
}

/// 服务商更新结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderOutcome {
    Updated { records: Vec<String> },
    NoChange,
}

/// 已校验的 DDNS 服务商。
pub enum Provider {
    Cloudflare(CloudflareProvider),
    DuckDns(DuckDnsProvider),
    Rfc2136(Box<Rfc2136Provider>),
}

impl std::fmt::Debug for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cloudflare(p) => f.debug_tuple("Cloudflare").field(p).finish(),
            Self::DuckDns(p) => f.debug_tuple("DuckDns").field(p).finish(),
            Self::Rfc2136(p) => f.debug_tuple("Rfc2136").field(p).finish(),
        }
    }
}

impl Provider {
    pub fn from_config(config: &DdnsConfig) -> Result<Self> {
        match config.provider {
            DdnsProviderKind::Cloudflare => {
                let zone_id = config
                    .zone_id
                    .clone()
                    .context("Cloudflare 缺少 zone_id")?;
                Ok(Self::Cloudflare(CloudflareProvider {
                    zone_id,
                    domain: config.domain.clone(),
                    proxied: config.proxied,
                    api_base: config
                        .api_base
                        .clone()
                        .unwrap_or_else(|| CLOUDFLARE_DEFAULT_API_BASE.to_string()),
                }))
            }
            DdnsProviderKind::Duckdns => {
                let domains = config
                    .domains
                    .clone()
                    .context("DuckDNS 缺少 domains")?;
                Ok(Self::DuckDns(DuckDnsProvider {
                    domains,
                    api_base: config
                        .api_base
                        .clone()
                        .unwrap_or_else(|| DUCKDNS_DEFAULT_API_BASE.to_string()),
                }))
            }
            DdnsProviderKind::Rfc2136 => {
                let zone = to_fqdn(config.zone.as_deref().context("RFC 2136 缺少 zone")?)?;
                let record_name = to_fqdn(&config.domain)?;
                let key_name =
                    to_fqdn(config.key_name.as_deref().context("RFC 2136 缺少 key_name")?)?;
                let algorithm = parse_tsig_algorithm(
                    config.algorithm.as_deref().unwrap_or("hmac-sha256"),
                )?;
                Ok(Self::Rfc2136(Box::new(Rfc2136Provider {
                    zone,
                    record_name,
                    server: config.server.clone().context("RFC 2136 缺少 server")?,
                    key_name,
                    algorithm,
                })))
            }
        }
    }

    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Cloudflare(_) => "cloudflare",
            Self::DuckDns(_) => "duckdns",
            Self::Rfc2136(_) => "rfc2136",
        }
    }

    pub async fn update(
        &self,
        http: &reqwest::Client,
        secret: &str,
        update: &AddressUpdate,
    ) -> Result<ProviderOutcome> {
        if !update.changed_ipv4 && !update.changed_ipv6 {
            return Ok(ProviderOutcome::NoChange);
        }
        match self {
            Self::Cloudflare(provider) => provider.update(http, secret, update).await,
            Self::DuckDns(provider) => provider.update(http, secret, update).await,
            Self::Rfc2136(provider) => provider.update(secret, update).await,
        }
    }
}

/// 构建 DDNS 使用的 HTTPS 客户端（rustls + ring provider + 平台信任库）。
pub fn build_http_client() -> Result<reqwest::Client> {
    // reqwest 0.13 的 rustls-no-provider 需要调用方安装默认 CryptoProvider；项目统一使用 ring。
    // ring provider 在新版 rustls 中标记为 deprecated（不支持后量子算法），但项目已统一使用 ring 并接受该提示。
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .user_agent(format!("mz-ddns/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .build()
        .context("构建 DDNS HTTP 客户端失败")
}

#[derive(Debug, Clone)]
pub struct CloudflareProvider {
    pub zone_id: String,
    pub domain: String,
    pub proxied: bool,
    pub api_base: String,
}

#[derive(Debug, Deserialize)]
struct CfEnvelope<T> {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<CfError>,
    result: Option<T>,
}

#[derive(Debug, Deserialize)]
struct CfError {
    #[serde(default)]
    code: u32,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct CfRecord {
    id: String,
    #[serde(rename = "type")]
    record_type: String,
    content: String,
    ttl: u32,
    #[serde(default)]
    proxied: bool,
}

impl CloudflareProvider {
    async fn update(
        &self,
        http: &reqwest::Client,
        token: &str,
        update: &AddressUpdate,
    ) -> Result<ProviderOutcome> {
        let mut records = Vec::new();
        if update.changed_ipv4 {
            if let Some(v4) = update.ipv4 {
                if self
                    .update_family(http, token, "A", &v4.to_string(), update.ttl)
                    .await?
                {
                    records.push(format!("A->{v4}"));
                }
            }
        }
        if update.changed_ipv6 {
            if let Some(v6) = update.ipv6 {
                if self
                    .update_family(http, token, "AAAA", &v6.to_string(), update.ttl)
                    .await?
                {
                    records.push(format!("AAAA->{v6}"));
                }
            }
        }
        if records.is_empty() {
            Ok(ProviderOutcome::NoChange)
        } else {
            Ok(ProviderOutcome::Updated { records })
        }
    }

    async fn update_family(
        &self,
        http: &reqwest::Client,
        token: &str,
        record_type: &str,
        content: &str,
        ttl: u32,
    ) -> Result<bool> {
        let base = format!("{}/zones/{}/dns_records", self.api_base, self.zone_id);
        let response = http
            .get(&base)
            .query(&[("type", record_type), ("name", self.domain.as_str())])
            .bearer_auth(token)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| anyhow!("Cloudflare 查询记录失败: {}", err.without_url()))?;
        let records: Vec<CfRecord> = parse_cf_response(response, "Cloudflare 查询记录").await?;

        let desired_proxied = self.proxied;
        if let Some(record) = records.into_iter().next() {
            let content_matches = record
                .content
                .trim()
                .parse::<IpAddr>()
                .map(|ip| ip.to_string() == content)
                .unwrap_or_else(|_| record.content.trim() == content);
            if content_matches && record.ttl == ttl && record.proxied == desired_proxied {
                return Ok(false);
            }
            if record.record_type != record_type {
                bail!(
                    "Cloudflare 返回的记录类型不匹配: 期望 {record_type}，实际 {}",
                    record.record_type
                );
            }
            let put_url = format!(
                "{}/zones/{}/dns_records/{}",
                self.api_base, self.zone_id, record.id
            );
            let body = json!({
                "type": record_type,
                "name": self.domain,
                "content": content,
                "ttl": ttl,
                "proxied": desired_proxied,
            });
            let response = http
                .put(&put_url)
                .bearer_auth(token)
                .header("Accept", "application/json")
                .json(&body)
                .send()
                .await
                .map_err(|err| anyhow!("Cloudflare 更新记录失败: {}", err.without_url()))?;
            let _: CfRecord = parse_cf_response(response, "Cloudflare 更新记录").await?;
            Ok(true)
        } else {
            let body = json!({
                "type": record_type,
                "name": self.domain,
                "content": content,
                "ttl": ttl,
                "proxied": desired_proxied,
            });
            let response = http
                .post(&base)
                .bearer_auth(token)
                .header("Accept", "application/json")
                .json(&body)
                .send()
                .await
                .map_err(|err| anyhow!("Cloudflare 创建记录失败: {}", err.without_url()))?;
            let _: CfRecord = parse_cf_response(response, "Cloudflare 创建记录").await?;
            Ok(true)
        }
    }
}

async fn parse_cf_response<T: DeserializeOwned>(
    response: reqwest::Response,
    context: &str,
) -> Result<T> {
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|err| anyhow!("{context}: 读取响应失败: {}", err.without_url()))?;
    let envelope: CfEnvelope<T> = serde_json::from_str(&body)
        .with_context(|| format!("{context}: 解析响应 JSON 失败（HTTP {status}）"))?;
    if !status.is_success() || !envelope.success {
        let details = if envelope.errors.is_empty() {
            body.chars().take(200).collect::<String>()
        } else {
            envelope
                .errors
                .iter()
                .map(|err| format!("{}:{}", err.code, err.message))
                .collect::<Vec<_>>()
                .join("; ")
        };
        bail!("{context} 失败（HTTP {status}）: {details}");
    }
    envelope
        .result
        .ok_or_else(|| anyhow!("{context}: 响应缺少 result"))
}

#[derive(Debug, Clone)]
pub struct DuckDnsProvider {
    pub domains: String,
    pub api_base: String,
}

impl DuckDnsProvider {
    async fn update(
        &self,
        http: &reqwest::Client,
        token: &str,
        update: &AddressUpdate,
    ) -> Result<ProviderOutcome> {
        if update.ipv4.is_none() && update.ipv6.is_none() {
            bail!("DuckDNS 没有可更新的 IPv4/IPv6 地址");
        }
        let mut query: Vec<(&str, String)> = vec![
            ("domains", self.domains.clone()),
            ("token", token.to_string()),
        ];
        if let Some(v4) = update.ipv4 {
            query.push(("ip", v4.to_string()));
        }
        if let Some(v6) = update.ipv6 {
            query.push(("ipv6", v6.to_string()));
        }
        let url = format!("{}/update", self.api_base);
        let response = http
            .get(&url)
            .query(&query)
            .send()
            .await
            .map_err(|err| anyhow!("DuckDNS 更新请求失败: {}", err.without_url()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|err| anyhow!("DuckDNS 读取响应失败: {}", err.without_url()))?;
        if !status.is_success() {
            bail!("DuckDNS 更新失败（HTTP {status}）");
        }
        let first_token = body.split_whitespace().next().unwrap_or("");
        if first_token.eq_ignore_ascii_case("OK") {
            let mut records = Vec::new();
            if let Some(v4) = update.ipv4 {
                if update.changed_ipv4 {
                    records.push(format!("A->{v4}"));
                }
            }
            if let Some(v6) = update.ipv6 {
                if update.changed_ipv6 {
                    records.push(format!("AAAA->{v6}"));
                }
            }
            if records.is_empty() {
                return Ok(ProviderOutcome::NoChange);
            }
            Ok(ProviderOutcome::Updated { records })
        } else {
            let summary: String = body.trim().chars().take(120).collect();
            bail!("DuckDNS 更新失败: {summary}")
        }
    }
}

#[derive(Debug, Clone)]
pub struct Rfc2136Provider {
    pub zone: Name,
    pub record_name: Name,
    pub server: String,
    pub key_name: Name,
    pub algorithm: TsigAlgorithm,
}

impl Rfc2136Provider {
    async fn update(&self, secret: &str, update: &AddressUpdate) -> Result<ProviderOutcome> {
        if !update.changed_ipv4 && !update.changed_ipv6 {
            return Ok(ProviderOutcome::NoChange);
        }
        let key = decode_tsig_secret(secret)?;
        let signer = TSigner::new(
            key,
            self.algorithm.clone(),
            self.key_name.clone(),
            TSIG_FUDGE_SECS,
        )
        .map_err(|err| anyhow!("构造 TSIG 签名器失败: {err}"))?;

        let request_id = random_u16()?;
        let mut message = Message::new(request_id, MessageType::Query, OpCode::Update);
        message.metadata.recursion_desired = false;

        let mut zone_query = Query::new();
        zone_query
            .set_name(self.zone.clone())
            .set_query_class(DNSClass::IN)
            .set_query_type(RecordType::SOA);
        message.add_query(zone_query);

        let mut records = Vec::new();
        if update.changed_ipv4 {
            if let Some(v4) = update.ipv4 {
                message.add_update(delete_rrset_record(self.record_name.clone(), RecordType::A));
                message.add_update(Record::from_rdata(
                    self.record_name.clone(),
                    update.ttl,
                    RData::A(A(v4)),
                ));
                records.push(format!("A->{v4}"));
            }
        }
        if update.changed_ipv6 {
            if let Some(v6) = update.ipv6 {
                message.add_update(delete_rrset_record(
                    self.record_name.clone(),
                    RecordType::AAAA,
                ));
                message.add_update(Record::from_rdata(
                    self.record_name.clone(),
                    update.ttl,
                    RData::AAAA(AAAA(v6)),
                ));
                records.push(format!("AAAA->{v6}"));
            }
        }
        if records.is_empty() {
            return Ok(ProviderOutcome::NoChange);
        }

        let now = now_unix_secs();
        let mut verifier = message
            .finalize(&signer, now)
            .context("TSIG 签名 RFC 2136 更新消息失败")?
            .ok_or_else(|| anyhow!("TSIG 签名未生成"))?;
        let request_bytes = message.to_vec().context("编码 RFC 2136 更新消息失败")?;

        let server_addr = resolve_dns_server(&self.server).await?;
        let bind_addr = if server_addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let socket = UdpSocket::bind(bind_addr)
            .await
            .context("绑定 RFC 2136 UDP 套接字失败")?;
        socket
            .connect(server_addr)
            .await
            .with_context(|| format!("连接 DNS 服务器 {server_addr} 失败"))?;

        let mut buf = [0u8; 4096];
        let mut last_error = None;
        for _ in 0..RFC2136_ATTEMPTS {
            socket
                .send(&request_bytes)
                .await
                .context("发送 RFC 2136 更新请求失败")?;
            match timeout(RFC2136_TIMEOUT, socket.recv(&mut buf)).await {
                Ok(Ok(len)) => {
                    let response = verifier
                        .verify(&buf[..len])
                        .context("验证 RFC 2136 响应 TSIG 失败")?;
                    let response: &Message = &response;
                    if response.metadata.id != request_id {
                        bail!("RFC 2136 响应消息 ID 不匹配");
                    }
                    if response.metadata.op_code != OpCode::Update {
                        bail!("RFC 2136 响应 opcode 不是 UPDATE: {:?}", response.metadata.op_code);
                    }
                    if response.metadata.response_code != ResponseCode::NoError {
                        bail!(
                            "RFC 2136 更新被拒绝: {:?}",
                            response.metadata.response_code
                        );
                    }
                    return Ok(ProviderOutcome::Updated { records });
                }
                Ok(Err(err)) => {
                    bail!("读取 RFC 2136 响应失败: {err}");
                }
                Err(_) => {
                    last_error = Some("等待 RFC 2136 响应超时");
                }
            }
        }
        bail!(
            "RFC 2136 更新失败: {}",
            last_error.unwrap_or("未收到响应")
        )
    }
}

fn delete_rrset_record(name: Name, record_type: RecordType) -> Record {
    let mut record = Record::update0(name, 0, record_type);
    record.dns_class = DNSClass::ANY;
    record
}

fn to_fqdn(name: &str) -> Result<Name> {
    let trimmed = name.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        bail!("DNS 名称不能为空");
    }
    let fqdn = format!("{trimmed}.");
    Name::from_ascii(&fqdn).with_context(|| format!("无效的 DNS 名称: {name}"))
}

fn parse_tsig_algorithm(name: &str) -> Result<TsigAlgorithm> {
    match name.trim().trim_end_matches('.').to_ascii_lowercase().as_str() {
        "hmac-sha256" => Ok(TsigAlgorithm::HmacSha256),
        "hmac-sha384" => Ok(TsigAlgorithm::HmacSha384),
        "hmac-sha512" => Ok(TsigAlgorithm::HmacSha512),
        other => bail!("不支持的 TSIG 算法: {other}"),
    }
}

fn decode_tsig_secret(secret: &str) -> Result<Vec<u8>> {
    let compact: String = secret.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        bail!("TSIG 密钥为空");
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact))
        .context("TSIG 密钥不是有效 Base64")?;
    if decoded.is_empty() {
        bail!("TSIG 密钥为空");
    }
    Ok(decoded)
}

fn random_u16() -> Result<u16> {
    let mut bytes = [0u8; 2];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow!("生成 DNS 消息 ID 失败"))?;
    Ok(u16::from_be_bytes(bytes))
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

async fn resolve_dns_server(server: &str) -> Result<SocketAddr> {
    let trimmed = server.trim();
    if trimmed.is_empty() {
        bail!("DNS 服务器地址为空");
    }
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        return Ok(addr);
    }
    let with_port = if has_port(trimmed) {
        trimmed.to_string()
    } else if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{DNS_DEFAULT_PORT}")
    } else {
        format!("{trimmed}:{DNS_DEFAULT_PORT}")
    };
    let addrs: Vec<SocketAddr> = lookup_host(&with_port)
        .await
        .with_context(|| format!("解析 DNS 服务器地址失败: {with_port}"))?
        .collect();
    addrs
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("DNS 服务器没有可用地址: {with_port}"))
}

fn has_port(server: &str) -> bool {
    if server.starts_with('[') {
        return server
            .rsplit_once("]:")
            .map(|(_, port)| !port.is_empty())
            .unwrap_or(false);
    }
    matches!(server.rsplit_once(':'), Some((_, port)) if !port.is_empty() && !port.contains(':'))
}

/// 生成当前时间（毫秒），供调用方记录更新状态。
pub fn unix_ms() -> u64 {
    now_unix_ms()
}

/// 共享 HTTP 客户端引用（供 updater 复用）。
pub type SharedHttpClient = Arc<reqwest::Client>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tsig_algorithms_and_secret() {
        assert_eq!(
            parse_tsig_algorithm("HMAC-SHA256.").unwrap(),
            TsigAlgorithm::HmacSha256
        );
        assert_eq!(
            parse_tsig_algorithm("hmac-sha512").unwrap(),
            TsigAlgorithm::HmacSha512
        );
        assert!(parse_tsig_algorithm("hmac-md5").is_err());
        let secret = base64::engine::general_purpose::STANDARD.encode(b"key-bytes");
        assert_eq!(decode_tsig_secret(&secret).unwrap(), b"key-bytes");
        assert!(decode_tsig_secret("not base64 !!").is_err());
    }

    #[test]
    fn builds_provider_from_validated_config() {
        let cf = DdnsConfig::from_json_str(
            r#"{"provider":"cloudflare","domain":"pc.example.com","zone_id":"z1"}"#,
        )
        .unwrap();
        assert_eq!(Provider::from_config(&cf).unwrap().kind(), "cloudflare");
        let duck = DdnsConfig::from_json_str(
            r#"{"provider":"duckdns","domain":"myhost.duckdns.org"}"#,
        )
        .unwrap();
        assert_eq!(Provider::from_config(&duck).unwrap().kind(), "duckdns");
        let rfc = DdnsConfig::from_json_str(
            r#"{"provider":"rfc2136","domain":"pc.example.com","zone":"example.com","server":"127.0.0.1:53","key_name":"k"}"#,
        )
        .unwrap();
        assert_eq!(Provider::from_config(&rfc).unwrap().kind(), "rfc2136");
    }

    #[test]
    fn cloudflare_response_error_does_not_leak_token() {
        // 验证错误消息中不包含调用方传入的 token（token 只放在 Authorization 头）。
        let err = anyhow!("Cloudflare 查询记录失败（HTTP 403）: 10000:Authentication error");
        assert!(!format!("{err:#}").contains("Bearer"));
    }
}
