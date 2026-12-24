//! STUN 公网地址探测（RFC 5389，UDP Binding 请求，支持 IPv4 / IPv6）。

use anyhow::{anyhow, bail, Context, Result};
use ring::rand::{SecureRandom, SystemRandom};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use tokio::net::{lookup_host, UdpSocket};
use tokio::time::timeout;

pub const MAGIC_COOKIE: u32 = 0x2112_A442;
pub const BINDING_REQUEST: u16 = 0x0001;
pub const BINDING_RESPONSE: u16 = 0x0101;
pub const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
pub const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
pub const ATTR_ERROR_CODE: u16 = 0x0009;
pub const DEFAULT_STUN_PORT: u16 = 3478;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);
pub const DEFAULT_ATTEMPTS: usize = 2;

/// 地址族。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpFamily {
    V4,
    V6,
}

impl IpFamily {
    fn bind_addr(self) -> &'static str {
        match self {
            Self::V4 => "0.0.0.0:0",
            Self::V6 => "[::]:0",
        }
    }

    fn matches(self, ip: IpAddr) -> bool {
        matches!(
            (self, ip),
            (Self::V4, IpAddr::V4(_)) | (Self::V6, IpAddr::V6(_))
        )
    }
}

/// STUN 探测参数。
#[derive(Debug, Clone, Copy)]
pub struct StunProbeConfig {
    pub timeout: Duration,
    pub attempts: usize,
}

impl Default for StunProbeConfig {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            attempts: DEFAULT_ATTEMPTS,
        }
    }
}

/// 双栈探测结果：任一地址族失败不影响另一族；错误列表已脱敏（不含凭证）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DualStackProbe {
    pub ipv4: Option<Ipv4Addr>,
    pub ipv6: Option<Ipv6Addr>,
    pub errors: Vec<String>,
}

impl DualStackProbe {
    pub fn is_empty(&self) -> bool {
        self.ipv4.is_none() && self.ipv6.is_none()
    }
}

/// 并分别探测 IPv4 / IPv6 公网地址；列表为空表示关闭该族探测。
pub async fn probe_dual_stack(
    v4_servers: &[String],
    v6_servers: &[String],
    config: StunProbeConfig,
) -> DualStackProbe {
    let mut result = DualStackProbe::default();
    if !v4_servers.is_empty() {
        match probe_public_ip(v4_servers, IpFamily::V4, config).await {
            Ok(IpAddr::V4(ip)) => result.ipv4 = Some(ip),
            Ok(other) => result
                .errors
                .push(format!("IPv4 探测返回了非预期地址: {other}")),
            Err(err) => result.errors.push(format!("IPv4 探测失败: {err:#}")),
        }
    }
    if !v6_servers.is_empty() {
        match probe_public_ip(v6_servers, IpFamily::V6, config).await {
            Ok(IpAddr::V6(ip)) => result.ipv6 = Some(ip),
            Ok(other) => result
                .errors
                .push(format!("IPv6 探测返回了非预期地址: {other}")),
            Err(err) => result.errors.push(format!("IPv6 探测失败: {err:#}")),
        }
    }
    result
}

/// 依次尝试 STUN 服务器，返回映射到的公网地址。
pub async fn probe_public_ip(
    servers: &[String],
    family: IpFamily,
    config: StunProbeConfig,
) -> Result<IpAddr> {
    if servers.is_empty() {
        bail!("未配置 STUN 服务器");
    }
    let attempts = config.attempts.max(1);
    let mut failures = Vec::new();
    for server in servers {
        let addrs = match resolve_server(server, family).await {
            Ok(addrs) => addrs,
            Err(err) => {
                failures.push(format!("{server}: {err:#}"));
                continue;
            }
        };
        for addr in addrs {
            let mut last_err = None;
            for _ in 0..attempts {
                match probe_one(addr, family, config.timeout).await {
                    Ok(ip) => return Ok(ip),
                    Err(err) => last_err = Some(err),
                }
            }
            if let Some(err) = last_err {
                failures.push(format!("{server}: {err:#}"));
            }
        }
    }
    Err(anyhow!(
        "所有 STUN 服务器均探测失败: {}",
        failures.join("; ")
    ))
}

async fn resolve_server(server: &str, family: IpFamily) -> Result<Vec<SocketAddr>> {
    let trimmed = server.trim();
    if trimmed.is_empty() {
        bail!("STUN 服务器地址为空");
    }
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        if family.matches(addr.ip()) {
            return Ok(vec![addr]);
        }
        bail!("STUN 服务器地址族不匹配");
    }
    let with_port = if has_port(trimmed) {
        trimmed.to_string()
    } else if trimmed.contains(':') && !trimmed.starts_with('[') {
        // 裸 IPv6 字面量
        format!("[{trimmed}]:{DEFAULT_STUN_PORT}")
    } else {
        format!("{trimmed}:{DEFAULT_STUN_PORT}")
    };
    let addrs: Vec<SocketAddr> = lookup_host(&with_port)
        .await
        .with_context(|| format!("解析 STUN 服务器地址失败: {with_port}"))?
        .filter(|addr| family.matches(addr.ip()))
        .collect();
    if addrs.is_empty() {
        bail!("STUN 服务器没有匹配地址族的解析结果: {with_port}");
    }
    Ok(addrs)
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

async fn probe_one(
    addr: SocketAddr,
    family: IpFamily,
    timeout_duration: Duration,
) -> Result<IpAddr> {
    let socket = UdpSocket::bind(family.bind_addr())
        .await
        .with_context(|| format!("绑定本地 {} UDP 套接字失败", family_name(family)))?;
    socket
        .connect(addr)
        .await
        .with_context(|| format!("连接 STUN 服务器 {addr} 失败"))?;

    let mut txid = [0u8; 12];
    SystemRandom::new()
        .fill(&mut txid)
        .map_err(|_| anyhow!("生成 STUN 事务 ID 失败"))?;
    let request = encode_binding_request(&txid);
    socket.send(&request).await.context("发送 STUN 请求失败")?;

    let mut buf = [0u8; 1500];
    let len = timeout(timeout_duration, socket.recv(&mut buf))
        .await
        .map_err(|_| anyhow!("等待 STUN 响应超时（{} ms）", timeout_duration.as_millis()))?
        .context("接收 STUN 响应失败")?;
    parse_binding_response(&buf[..len], &txid)
        .with_context(|| format!("解析来自 {addr} 的 STUN 响应失败"))
}

fn family_name(family: IpFamily) -> &'static str {
    match family {
        IpFamily::V4 => "IPv4",
        IpFamily::V6 => "IPv6",
    }
}

/// 构造 20 字节 STUN Binding Request（无属性）。
pub fn encode_binding_request(txid: &[u8; 12]) -> [u8; 20] {
    let mut out = [0u8; 20];
    out[0..2].copy_from_slice(&BINDING_REQUEST.to_be_bytes());
    out[2..4].copy_from_slice(&0u16.to_be_bytes());
    out[4..8].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
    out[8..20].copy_from_slice(txid);
    out
}

/// 解析 STUN Binding Response，校验事务 ID 并提取映射地址（优先 XOR-MAPPED-ADDRESS）。
pub fn parse_binding_response(packet: &[u8], txid: &[u8; 12]) -> Result<IpAddr> {
    if packet.len() < 20 {
        bail!("STUN 响应长度不足（{} 字节）", packet.len());
    }
    let msg_type = u16::from_be_bytes([packet[0], packet[1]]);
    if msg_type != BINDING_RESPONSE {
        bail!("STUN 消息类型不是 Binding Response: 0x{msg_type:04x}");
    }
    let cookie = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
    if cookie != MAGIC_COOKIE {
        bail!("STUN magic cookie 不匹配");
    }
    if &packet[8..20] != txid {
        bail!("STUN 事务 ID 不匹配");
    }
    let attr_len = u16::from_be_bytes([packet[2], packet[3]]) as usize;
    let end = 20usize
        .checked_add(attr_len)
        .ok_or_else(|| anyhow!("STUN 属性长度溢出"))?;
    if end > packet.len() {
        bail!(
            "STUN 响应被截断（声明 {end} 字节，实际 {} 字节）",
            packet.len()
        );
    }

    let mut offset = 20;
    let mut xor_mapped = None;
    let mut mapped = None;
    let mut error_code = None;
    while offset + 4 <= end {
        let attr_type = u16::from_be_bytes([packet[offset], packet[offset + 1]]);
        let len = u16::from_be_bytes([packet[offset + 2], packet[offset + 3]]) as usize;
        offset += 4;
        if offset + len > end {
            bail!("STUN 属性 {attr_type:#06x} 长度越界");
        }
        let value = &packet[offset..offset + len];
        match attr_type {
            ATTR_XOR_MAPPED_ADDRESS => {
                xor_mapped = Some(parse_xor_mapped(value, txid)?);
            }
            ATTR_MAPPED_ADDRESS => {
                mapped = Some(parse_mapped(value)?);
            }
            ATTR_ERROR_CODE if value.len() >= 4 => {
                let class = (value[2] & 0x07) as u16;
                let number = value[3] as u16;
                let code = class * 100 + number;
                let reason = String::from_utf8_lossy(&value[4..]).trim().to_string();
                error_code = Some(format!("STUN 错误 {code} {reason}"));
            }
            _ => {}
        }
        let padded = (len + 3) & !3;
        offset += padded;
    }
    if let Some(code) = error_code {
        bail!("{code}");
    }
    xor_mapped
        .or(mapped)
        .ok_or_else(|| anyhow!("STUN 响应缺少映射地址属性"))
}

fn parse_xor_mapped(value: &[u8], txid: &[u8; 12]) -> Result<IpAddr> {
    if value.len() < 4 {
        bail!("XOR-MAPPED-ADDRESS 长度不足");
    }
    let family = value[1];
    let port = u16::from_be_bytes([value[2], value[3]]) ^ ((MAGIC_COOKIE >> 16) as u16);
    let cookie = MAGIC_COOKIE.to_be_bytes();
    match family {
        0x01 => {
            if value.len() < 8 {
                bail!("XOR-MAPPED-ADDRESS IPv4 长度不足");
            }
            let mut ip = [0u8; 4];
            for i in 0..4 {
                ip[i] = value[4 + i] ^ cookie[i];
            }
            Ok(IpAddr::V4(Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3])))
        }
        0x02 => {
            if value.len() < 20 {
                bail!("XOR-MAPPED-ADDRESS IPv6 长度不足");
            }
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&cookie);
            mask[4..].copy_from_slice(txid);
            let mut ip = [0u8; 16];
            for i in 0..16 {
                ip[i] = value[4 + i] ^ mask[i];
            }
            Ok(IpAddr::V6(Ipv6Addr::from(ip)))
        }
        other => bail!("未知的 STUN 地址族: 0x{other:02x} (端口 {port})"),
    }
}

fn parse_mapped(value: &[u8]) -> Result<IpAddr> {
    if value.len() < 4 {
        bail!("MAPPED-ADDRESS 长度不足");
    }
    match value[1] {
        0x01 => {
            if value.len() < 8 {
                bail!("MAPPED-ADDRESS IPv4 长度不足");
            }
            Ok(IpAddr::V4(Ipv4Addr::new(
                value[4], value[5], value[6], value[7],
            )))
        }
        0x02 => {
            if value.len() < 20 {
                bail!("MAPPED-ADDRESS IPv6 长度不足");
            }
            let mut ip = [0u8; 16];
            ip.copy_from_slice(&value[4..20]);
            Ok(IpAddr::V6(Ipv6Addr::from(ip)))
        }
        other => bail!("未知的 STUN 地址族: 0x{other:02x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::UdpSocket;

    fn encode_xor_mapped(ip: IpAddr, port: u16, txid: &[u8; 12]) -> Vec<u8> {
        let mut value = vec![0u8, 0];
        match ip {
            IpAddr::V4(v4) => {
                value[1] = 0x01;
                value.extend_from_slice(&(port ^ ((MAGIC_COOKIE >> 16) as u16)).to_be_bytes());
                for (byte, mask) in v4.octets().into_iter().zip(MAGIC_COOKIE.to_be_bytes()) {
                    value.push(byte ^ mask);
                }
            }
            IpAddr::V6(v6) => {
                value[1] = 0x02;
                value.extend_from_slice(&(port ^ ((MAGIC_COOKIE >> 16) as u16)).to_be_bytes());
                let octets = v6.octets();
                for (byte, mask) in octets[..4].iter().zip(MAGIC_COOKIE.to_be_bytes()) {
                    value.push(*byte ^ mask);
                }
                for (byte, mask) in octets[4..].iter().zip(txid.iter()) {
                    value.push(*byte ^ *mask);
                }
            }
        }
        value
    }

    fn build_response(txid: &[u8; 12], ip: IpAddr, port: u16) -> Vec<u8> {
        let value = encode_xor_mapped(ip, port, txid);
        let mut out = Vec::new();
        out.extend_from_slice(&BINDING_RESPONSE.to_be_bytes());
        let attr_len = (4 + value.len()) as u16;
        out.extend_from_slice(&attr_len.to_be_bytes());
        out.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        out.extend_from_slice(txid);
        out.extend_from_slice(&ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
        out.extend_from_slice(&(value.len() as u16).to_be_bytes());
        out.extend_from_slice(&value);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        let len = (out.len() - 20) as u16;
        out[2..4].copy_from_slice(&len.to_be_bytes());
        out
    }

    #[test]
    fn parses_ipv4_and_ipv6_xor_mapped_addresses() {
        let txid = [9u8; 12];
        let v4 = build_response(&txid, "203.0.113.7".parse().unwrap(), 40500);
        assert_eq!(
            parse_binding_response(&v4, &txid).unwrap(),
            "203.0.113.7".parse::<IpAddr>().unwrap()
        );
        let v6_ip: IpAddr = "2001:db8::1234".parse().unwrap();
        let v6 = build_response(&txid, v6_ip, 40501);
        assert_eq!(parse_binding_response(&v6, &txid).unwrap(), v6_ip);
    }

    #[test]
    fn rejects_wrong_transaction_id_and_truncated_response() {
        let txid = [1u8; 12];
        let response = build_response(&txid, "198.51.100.1".parse().unwrap(), 1234);
        assert!(parse_binding_response(&response, &[2u8; 12]).is_err());
        assert!(parse_binding_response(&response[..15], &txid).is_err());
        let mut bad_type = response.clone();
        bad_type[0] = 0x02;
        assert!(parse_binding_response(&bad_type, &txid).is_err());
    }

    async fn spawn_mock_stun(
        bind: &str,
        mapped: IpAddr,
    ) -> (SocketAddr, tokio::task::JoinHandle<()>) {
        let socket = UdpSocket::bind(bind).await.expect("绑定 mock STUN 失败");
        let addr = socket.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            loop {
                let Ok((len, src)) = socket.recv_from(&mut buf).await else {
                    break;
                };
                if len < 20 {
                    continue;
                }
                let mut txid = [0u8; 12];
                txid.copy_from_slice(&buf[8..20]);
                let response = build_response(&txid, mapped, 54321);
                let _ = socket.send_to(&response, src).await;
            }
        });
        (addr, task)
    }

    #[tokio::test]
    async fn probes_mock_ipv4_stun_server() {
        let mapped: IpAddr = "203.0.113.42".parse().unwrap();
        let (addr, task) = spawn_mock_stun("127.0.0.1:0", mapped).await;
        let ip = probe_public_ip(
            &[addr.to_string()],
            IpFamily::V4,
            StunProbeConfig {
                timeout: Duration::from_millis(500),
                attempts: 1,
            },
        )
        .await
        .expect("探测 IPv4 应成功");
        assert_eq!(ip, mapped);
        task.abort();
    }

    #[tokio::test]
    async fn probes_mock_ipv6_stun_server_or_skips_without_ipv6() {
        let mapped: IpAddr = "2001:db8::4242".parse().unwrap();
        let Ok(socket) = UdpSocket::bind("[::1]:0").await else {
            eprintln!("当前环境无 IPv6 回环，跳过 IPv6 STUN 实测");
            return;
        };
        let _ = socket.local_addr().unwrap();
        drop(socket);
        let (addr, task) = spawn_mock_stun("[::1]:0", mapped).await;
        let ip = probe_public_ip(
            &[addr.to_string()],
            IpFamily::V6,
            StunProbeConfig {
                timeout: Duration::from_millis(500),
                attempts: 1,
            },
        )
        .await
        .expect("探测 IPv6 应成功");
        assert_eq!(ip, mapped);
        task.abort();
    }

    #[tokio::test]
    async fn reports_timeout_error() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        // 不启动响应任务，直接超时。
        let err = probe_public_ip(
            &[addr.to_string()],
            IpFamily::V4,
            StunProbeConfig {
                timeout: Duration::from_millis(80),
                attempts: 1,
            },
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("超时"));
    }
}
