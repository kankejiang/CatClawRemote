//! 双栈域名解析与 Happy Eyeballs v2（RFC 8305）。
//!
//! - 使用 `hickory-resolver` 并发查询 A + AAAA，内置 TTL 缓存（可按需覆盖 TTL 上下限）；
//! - 支持 `force_refresh` 清除缓存后重新解析（连接失败时使用）；
//! - 支持可选 DoH（Cloudflare / Google）；
//! - `happy_eyeballs_connect` 按 RFC 8305 实现：IPv6 优先、地址族交替、连接尝试间隔 250ms，
//!   前一尝试失败后立即启动下一个地址；
//! - 自动跳过 IPv6 link-local（`fe80::/10`）地址。

use anyhow::{anyhow, bail, Context, Result};
use futures_util::stream::{FuturesUnordered, StreamExt};
use hickory_resolver::config::{
    ConnectionConfig, LookupIpStrategy, NameServerConfig, ResolveHosts, ResolverConfig,
    ResolverOpts, CLOUDFLARE, GOOGLE,
};
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::{Resolver, TokioResolver};
use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{sleep_until, Instant};

/// RFC 8305 推荐的解析延迟（毫秒级 A/AAAA 交错解析；本实现由 hickory 并发查询 A+AAAA）。
pub const HAPPY_EYEBALLS_RESOLUTION_DELAY: Duration = Duration::from_millis(50);
/// RFC 8305 推荐的连接尝试间隔（250ms）。
pub const HAPPY_EYEBALLS_ATTEMPT_DELAY: Duration = Duration::from_millis(250);
/// 单个地址连接尝试超时。
pub const HAPPY_EYEBALLS_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// DNS-over-HTTPS 提供方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DohProvider {
    #[default]
    Cloudflare,
    Google,
}

impl DohProvider {
    fn resolver_config(self) -> ResolverConfig {
        match self {
            Self::Cloudflare => ResolverConfig::https(&CLOUDFLARE),
            Self::Google => ResolverConfig::https(&GOOGLE),
        }
    }
}

/// 解析器配置（默认使用系统 DNS 配置，无 DoH）。
#[derive(Clone, Debug)]
pub struct ResolverSettings {
    /// `Some` 时改用对应 DoH 提供方，不读取系统 DNS 配置。
    pub doh: Option<DohProvider>,
    pub timeout: Duration,
    pub attempts: usize,
    pub cache_size: usize,
    /// 正向响应 TTL 下限（默认遵循 DNS 记录自身 TTL）。
    pub positive_min_ttl: Option<Duration>,
    /// 正向响应 TTL 上限（默认遵循 DNS 记录自身 TTL）。
    pub positive_max_ttl: Option<Duration>,
    /// 是否在 DNS 查询前读取系统 hosts 文件（测试中可关闭）。
    pub use_hosts_file: bool,
}

impl Default for ResolverSettings {
    fn default() -> Self {
        Self {
            doh: None,
            timeout: Duration::from_secs(3),
            attempts: 2,
            cache_size: 32,
            positive_min_ttl: None,
            positive_max_ttl: None,
            use_hosts_file: true,
        }
    }
}

impl ResolverSettings {
    fn apply(&self, options: &mut ResolverOpts) {
        options.ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
        options.timeout = self.timeout;
        options.attempts = self.attempts.max(1);
        options.cache_size = self.cache_size.max(1) as u64;
        options.positive_min_ttl = self.positive_min_ttl;
        options.positive_max_ttl = self.positive_max_ttl;
        options.use_hosts_file = if self.use_hosts_file {
            ResolveHosts::Auto
        } else {
            ResolveHosts::Never
        };
    }
}

/// 一次域名解析结果（按地址族分开保留，供展示与 Happy Eyeballs 排序）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedHost {
    pub host: String,
    pub ipv4: Vec<Ipv4Addr>,
    pub ipv6: Vec<Ipv6Addr>,
}

impl ResolvedHost {
    pub fn new(host: impl Into<String>, ipv4: Vec<Ipv4Addr>, ipv6: Vec<Ipv6Addr>) -> Self {
        Self {
            host: host.into(),
            ipv4,
            ipv6,
        }
    }

    pub fn from_literal(ip: IpAddr) -> Self {
        match ip {
            IpAddr::V4(v4) => Self {
                host: ip.to_string(),
                ipv4: vec![v4],
                ipv6: Vec::new(),
            },
            IpAddr::V6(v6) => Self {
                host: ip.to_string(),
                ipv4: Vec::new(),
                ipv6: vec![v6],
            },
        }
    }

    /// 本地回环域名：同时给出 IPv6 与 IPv4，交由 Happy Eyeballs 选择可用协议栈。
    pub fn localhost() -> Self {
        Self {
            host: "localhost".to_string(),
            ipv4: vec![Ipv4Addr::LOCALHOST],
            ipv6: vec![Ipv6Addr::LOCALHOST],
        }
    }

    pub fn is_ip_literal(&self) -> bool {
        self.host.parse::<IpAddr>().is_ok()
    }

    pub fn is_empty(&self) -> bool {
        self.ipv4.is_empty() && self.ipv6.is_empty()
    }

    /// 按 RFC 8305 生成连接地址顺序：IPv6 优先，族间交替（v6[0], v4[0], v6[1], v4[1]…）。
    pub fn happy_eyeballs_order(&self) -> Vec<IpAddr> {
        let mut ordered = Vec::with_capacity(self.ipv6.len() + self.ipv4.len());
        let count = self.ipv6.len().max(self.ipv4.len());
        for i in 0..count {
            if let Some(v6) = self.ipv6.get(i) {
                ordered.push(IpAddr::V6(*v6));
            }
            if let Some(v4) = self.ipv4.get(i) {
                ordered.push(IpAddr::V4(*v4));
            }
        }
        ordered
    }

    pub fn socket_addrs(&self, port: u16) -> Vec<SocketAddr> {
        self.happy_eyeballs_order()
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect()
    }
}

/// 双栈 DNS 解析器（hickory-resolver，带 TTL 缓存）。
pub struct DualStackResolver {
    resolver: TokioResolver,
}

impl DualStackResolver {
    /// 使用系统 DNS 配置创建（`/etc/resolv.conf` 或 Windows 网络配置）。
    pub fn system() -> Result<Self> {
        Self::with_settings(ResolverSettings::default())
    }

    pub fn with_settings(settings: ResolverSettings) -> Result<Self> {
        let resolver = if let Some(provider) = settings.doh {
            let mut builder = Resolver::builder_with_config(
                provider.resolver_config(),
                TokioRuntimeProvider::default(),
            );
            settings.apply(builder.options_mut());
            builder.build().context("构建 DoH DNS 解析器失败")?
        } else {
            let mut builder = TokioResolver::builder_tokio().context("读取系统 DNS 配置失败")?;
            settings.apply(builder.options_mut());
            builder.build().context("构建系统 DNS 解析器失败")?
        };
        Ok(Self { resolver })
    }

    /// 使用指定上游 DNS 服务器（UDP）创建解析器（单元测试/自建 DNS 场景）。
    pub fn with_nameservers(servers: &[SocketAddr], settings: ResolverSettings) -> Result<Self> {
        if servers.is_empty() {
            bail!("至少需要一个上游 DNS 服务器");
        }
        let name_servers: Vec<NameServerConfig> = servers
            .iter()
            .map(|server| {
                let mut connection = ConnectionConfig::udp();
                connection.port = server.port();
                NameServerConfig::new(server.ip(), true, vec![connection])
            })
            .collect();
        let config = ResolverConfig::from_name_servers(name_servers);
        let mut builder = Resolver::builder_with_config(config, TokioRuntimeProvider::default());
        settings.apply(builder.options_mut());
        Ok(Self {
            resolver: builder.build().context("构建自定义 DNS 解析器失败")?,
        })
    }

    /// 解析主机；`force_refresh` 为真时先清空 TTL 缓存再查询（连接失败后强制重解析）。
    pub async fn resolve(&self, host: &str, force_refresh: bool) -> Result<ResolvedHost> {
        let host = host.trim().trim_end_matches('.');
        if host.is_empty() {
            bail!("解析主机名为空");
        }
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(ResolvedHost::from_literal(ip));
        }
        if host.eq_ignore_ascii_case("localhost") {
            return Ok(ResolvedHost::localhost());
        }
        if force_refresh {
            self.resolver.clear_cache();
        }
        let lookup = self
            .resolver
            .lookup_ip(host)
            .await
            .with_context(|| format!("DNS 解析失败: {host}"))?;
        let mut ipv4 = Vec::new();
        let mut ipv6 = Vec::new();
        for ip in lookup.iter() {
            match ip {
                IpAddr::V4(v4) => {
                    if !ipv4.contains(&v4) {
                        ipv4.push(v4);
                    }
                }
                IpAddr::V6(v6) => {
                    // 排除 IPv6 link-local（fe80::/10）与未指定地址，避免无效候选。
                    if !v6.is_unicast_link_local() && !v6.is_unspecified() && !ipv6.contains(&v6) {
                        ipv6.push(v6);
                    }
                }
            }
        }
        let resolved = ResolvedHost::new(host.to_string(), ipv4, ipv6);
        if resolved.is_empty() {
            bail!("域名没有可用 IPv4/IPv6 地址: {host}");
        }
        Ok(resolved)
    }
}

/// Happy Eyeballs 参数。
#[derive(Clone, Copy, Debug)]
pub struct HappyEyeballsConfig {
    /// 相邻连接尝试启动间隔（RFC 8305 建议 250ms）。
    pub attempt_delay: Duration,
    /// 单个地址连接超时。
    pub connect_timeout: Duration,
    /// 解析延迟（保留给分阶段解析场景；并发 A+AAAA 查询时通常无需等待）。
    pub resolution_delay: Duration,
}

impl Default for HappyEyeballsConfig {
    fn default() -> Self {
        Self {
            attempt_delay: HAPPY_EYEBALLS_ATTEMPT_DELAY,
            connect_timeout: HAPPY_EYEBALLS_CONNECT_TIMEOUT,
            resolution_delay: HAPPY_EYEBALLS_RESOLUTION_DELAY,
        }
    }
}

/// 按 Happy Eyeballs 策略并发/错峰尝试连接，先成功者胜出。
///
/// - 第一个地址立即开始，随后每 `attempt_delay` 启动下一个地址；
/// - 某次尝试失败/超时后立即启动下一个地址（不等待间隔）；
/// - 任一尝试成功即返回，其余尝试被取消；
/// - 全部失败时返回包含各地址失败原因的错误。
pub async fn happy_eyeballs_connect<F, Fut, T, E>(
    addrs: Vec<SocketAddr>,
    config: HappyEyeballsConfig,
    connect: F,
) -> Result<T>
where
    F: Fn(SocketAddr) -> Fut,
    Fut: Future<Output = Result<T, E>>,
    E: fmt::Display,
{
    if addrs.is_empty() {
        bail!("Happy Eyeballs 没有可用地址");
    }
    let total = addrs.len();
    let mut pending: VecDeque<SocketAddr> = addrs.into_iter().collect();
    let mut in_flight = FuturesUnordered::new();
    let mut next_launch = Instant::now();
    let mut failures: Vec<String> = Vec::new();

    loop {
        while let Some(addr) = pending.front().copied() {
            if !in_flight.is_empty() && Instant::now() < next_launch {
                break;
            }
            pending.pop_front();
            let attempt = connect(addr);
            let timeout = config.connect_timeout;
            in_flight.push(async move {
                let outcome = tokio::time::timeout(timeout, attempt).await;
                (addr, outcome)
            });
            next_launch = Instant::now() + config.attempt_delay;
        }

        if in_flight.is_empty() {
            if pending.is_empty() {
                break;
            }
            // 理论上不可达：尚有地址但尚未到启动时间，等待后重试。
            sleep_until(next_launch).await;
            continue;
        }

        let has_pending = !pending.is_empty();
        let launch_in_future = has_pending && Instant::now() < next_launch;
        tokio::select! {
            biased;
            result = in_flight.next() => {
                match result {
                    Some((_addr, Ok(Ok(value)))) => return Ok(value),
                    Some((addr, Ok(Err(err)))) => {
                        tracing::debug!(%addr, %err, "Happy Eyeballs 连接尝试失败");
                        failures.push(format!("{addr}: {err}"));
                        next_launch = Instant::now();
                    }
                    Some((addr, Err(_))) => {
                        tracing::debug!(%addr, "Happy Eyeballs 连接尝试超时");
                        failures.push(format!("{addr}: 连接超时"));
                        next_launch = Instant::now();
                    }
                    None => break,
                }
            }
            _ = sleep_until(next_launch), if launch_in_future => {}
        }
    }

    Err(anyhow!(
        "全部 {total} 个地址连接失败: {}",
        failures.join("; ")
    ))
}

/// 使用 Happy Eyeballs 连接 TCP（设置 `TCP_NODELAY`）。
pub async fn connect_tcp_happy_eyeballs(
    addrs: Vec<SocketAddr>,
    config: HappyEyeballsConfig,
) -> Result<TcpStream> {
    let stream = happy_eyeballs_connect(addrs, config, TcpStream::connect).await?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hickory_resolver::proto::op::{Message, ResponseCode};
    use hickory_resolver::proto::rr::rdata::{A, AAAA};
    use hickory_resolver::proto::rr::{RData, Record, RecordType};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::net::UdpSocket;

    #[derive(Clone, Default)]
    struct MockDnsAnswers {
        ipv4: Vec<Ipv4Addr>,
        ipv6: Vec<Ipv6Addr>,
        ttl: u32,
    }

    struct MockDnsServer {
        addr: SocketAddr,
        answers: Arc<Mutex<MockDnsAnswers>>,
        queries: Arc<AtomicUsize>,
        task: tokio::task::JoinHandle<()>,
    }

    impl MockDnsServer {
        async fn start(initial: MockDnsAnswers) -> Self {
            let socket = UdpSocket::bind("127.0.0.1:0")
                .await
                .expect("绑定 mock DNS 失败");
            let addr = socket.local_addr().unwrap();
            let answers = Arc::new(Mutex::new(initial));
            let queries = Arc::new(AtomicUsize::new(0));
            let answers_bg = Arc::clone(&answers);
            let queries_bg = Arc::clone(&queries);
            let task = tokio::spawn(async move {
                let mut buf = [0u8; 1500];
                loop {
                    let Ok((len, src)) = socket.recv_from(&mut buf).await else {
                        break;
                    };
                    queries_bg.fetch_add(1, Ordering::SeqCst);
                    let Ok(request) = Message::from_vec(&buf[..len]) else {
                        continue;
                    };
                    let Some(query) = request.queries.first().cloned() else {
                        continue;
                    };
                    let mut response =
                        Message::response(request.metadata.id, request.metadata.op_code);
                    response.metadata.recursion_desired = request.metadata.recursion_desired;
                    response.metadata.recursion_available = true;
                    response.metadata.response_code = ResponseCode::NoError;
                    let answers = answers_bg.lock().unwrap().clone();
                    let name = query.name().clone();
                    match query.query_type() {
                        RecordType::A => {
                            for ip in answers.ipv4 {
                                response.add_answer(Record::from_rdata(
                                    name.clone(),
                                    answers.ttl,
                                    RData::A(A(ip)),
                                ));
                            }
                        }
                        RecordType::AAAA => {
                            for ip in answers.ipv6 {
                                response.add_answer(Record::from_rdata(
                                    name.clone(),
                                    answers.ttl,
                                    RData::AAAA(AAAA(ip)),
                                ));
                            }
                        }
                        _ => {}
                    }
                    response.add_query(query);
                    if let Ok(bytes) = response.to_vec() {
                        let _ = socket.send_to(&bytes, src).await;
                    }
                }
            });
            Self {
                addr,
                answers,
                queries,
                task,
            }
        }

        fn set_answers(&self, next: MockDnsAnswers) {
            *self.answers.lock().unwrap() = next;
        }

        fn query_count(&self) -> usize {
            self.queries.load(Ordering::SeqCst)
        }
    }

    impl Drop for MockDnsServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    fn test_settings() -> ResolverSettings {
        ResolverSettings {
            timeout: Duration::from_secs(1),
            attempts: 1,
            cache_size: 32,
            use_hosts_file: false,
            ..Default::default()
        }
    }

    #[test]
    fn happy_eyeballs_order_interleaves_ipv6_and_ipv4() {
        let resolved = ResolvedHost::new(
            "example.test",
            vec![Ipv4Addr::new(10, 0, 0, 1), Ipv4Addr::new(10, 0, 0, 2)],
            vec![
                "2408:8207::1".parse().unwrap(),
                "2408:8207::2".parse().unwrap(),
                "2408:8207::3".parse().unwrap(),
            ],
        );
        let order = resolved.happy_eyeballs_order();
        assert_eq!(
            order,
            vec![
                "2408:8207::1".parse::<IpAddr>().unwrap(),
                "10.0.0.1".parse::<IpAddr>().unwrap(),
                "2408:8207::2".parse::<IpAddr>().unwrap(),
                "10.0.0.2".parse::<IpAddr>().unwrap(),
                "2408:8207::3".parse::<IpAddr>().unwrap(),
            ]
        );
        let v4_only = ResolvedHost::new("v4.test", vec![Ipv4Addr::new(192, 0, 2, 1)], Vec::new());
        assert_eq!(
            v4_only.happy_eyeballs_order(),
            vec!["192.0.2.1".parse::<IpAddr>().unwrap()]
        );
        let literal = ResolvedHost::from_literal("2001:db8::5".parse().unwrap());
        assert!(literal.is_ip_literal());
        assert!(literal.ipv4.is_empty());
        assert_eq!(literal.ipv6.len(), 1);
    }

    #[tokio::test]
    async fn happy_eyeballs_starts_ipv4_after_delay_when_ipv6_hangs() {
        let v6: SocketAddr = "[2001:db8::1]:443".parse().unwrap();
        let v4: SocketAddr = "192.0.2.10:443".parse().unwrap();
        let config = HappyEyeballsConfig {
            attempt_delay: Duration::from_millis(30),
            connect_timeout: Duration::from_millis(200),
            resolution_delay: HAPPY_EYEBALLS_RESOLUTION_DELAY,
        };
        let started = Instant::now();
        let result = happy_eyeballs_connect(vec![v6, v4], config, |addr| async move {
            if addr.is_ipv6() {
                tokio::time::sleep(Duration::from_secs(2)).await;
                Ok::<&'static str, String>("v6")
            } else {
                tokio::time::sleep(Duration::from_millis(5)).await;
                Ok("v4")
            }
        })
        .await
        .expect("应回退到 IPv4 成功");
        assert_eq!(result, "v4");
        assert!(
            started.elapsed() < Duration::from_millis(150),
            "IPv4 应在 attempt_delay 后启动并胜出，而不是等待 IPv6 超时: {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn happy_eyeballs_retries_next_address_immediately_after_failure() {
        let first: SocketAddr = "192.0.2.1:443".parse().unwrap();
        let second: SocketAddr = "192.0.2.2:443".parse().unwrap();
        let config = HappyEyeballsConfig {
            attempt_delay: Duration::from_millis(500),
            connect_timeout: Duration::from_secs(1),
            resolution_delay: HAPPY_EYEBALLS_RESOLUTION_DELAY,
        };
        let started = Instant::now();
        let result = happy_eyeballs_connect(vec![first, second], config, |addr| async move {
            if addr == first {
                Err::<&'static str, String>("connection refused".to_string())
            } else {
                Ok("second")
            }
        })
        .await
        .expect("失败后应立即尝试下一个地址");
        assert_eq!(result, "second");
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "失败后不应等待 500ms 间隔: {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn happy_eyeballs_reports_error_when_all_addresses_fail() {
        let addrs: Vec<SocketAddr> = vec![
            "192.0.2.1:443".parse().unwrap(),
            "192.0.2.2:443".parse().unwrap(),
        ];
        let config = HappyEyeballsConfig {
            attempt_delay: Duration::from_millis(10),
            connect_timeout: Duration::from_secs(1),
            resolution_delay: HAPPY_EYEBALLS_RESOLUTION_DELAY,
        };
        let err = happy_eyeballs_connect(addrs, config, |addr| async move {
            Err::<(), String>(format!("{} 不可达", addr.ip()))
        })
        .await
        .expect_err("全部失败应返回错误");
        let text = format!("{err:#}");
        assert!(
            text.contains("192.0.2.1") && text.contains("192.0.2.2"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn connect_tcp_happy_eyeballs_reaches_listener() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accept = tokio::spawn(async move {
            let (_stream, _addr) = listener.accept().await.unwrap();
        });
        // 先取一个未监听的回环端口制造立即失败，再连接真实监听地址。
        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed_listener.local_addr().unwrap().port();
        drop(closed_listener);

        let stream = connect_tcp_happy_eyeballs(
            vec![
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), closed_port),
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            ],
            HappyEyeballsConfig {
                attempt_delay: Duration::from_millis(300),
                connect_timeout: Duration::from_secs(1),
                resolution_delay: HAPPY_EYEBALLS_RESOLUTION_DELAY,
            },
        )
        .await
        .expect("TCP Happy Eyeballs 应连接成功");
        assert!(stream.nodelay().unwrap_or(false) || stream.peer_addr().is_ok());
        accept.await.unwrap();
    }

    #[tokio::test]
    async fn resolver_queries_a_and_aaaa_caches_ttl_and_force_refresh() {
        let server = MockDnsServer::start(MockDnsAnswers {
            ipv4: vec![Ipv4Addr::new(10, 0, 0, 10)],
            ipv6: vec!["2408:8207::10".parse().unwrap()],
            ttl: 1,
        })
        .await;
        let resolver = DualStackResolver::with_nameservers(&[server.addr], test_settings())
            .expect("创建解析器失败");

        let first = resolver
            .resolve("desktop.example.test", false)
            .await
            .expect("双栈解析失败");
        assert_eq!(first.ipv4, vec![Ipv4Addr::new(10, 0, 0, 10)]);
        assert_eq!(
            first.ipv6,
            vec!["2408:8207::10".parse::<Ipv6Addr>().unwrap()]
        );
        assert_eq!(
            first.happy_eyeballs_order()[0],
            IpAddr::V6("2408:8207::10".parse().unwrap()),
            "Happy Eyeballs 应优先 IPv6"
        );
        let queries_after_first = server.query_count();
        assert!(
            queries_after_first >= 2,
            "应并发查询 A 与 AAAA: {queries_after_first}"
        );

        // TTL 缓存命中：短时间内重复解析不应再次查询上游 DNS。
        let cached = resolver
            .resolve("desktop.example.test", false)
            .await
            .expect("缓存解析失败");
        assert_eq!(cached, first);
        assert_eq!(server.query_count(), queries_after_first);

        // 连接失败后强制刷新：清缓存并拿到更新后的记录（AAAA 仅此一次为空 -> A-only）。
        server.set_answers(MockDnsAnswers {
            ipv4: vec![Ipv4Addr::new(10, 0, 0, 20)],
            ipv6: Vec::new(),
            ttl: 1,
        });
        let refreshed = resolver
            .resolve("desktop.example.test", true)
            .await
            .expect("强制刷新解析失败");
        assert_eq!(refreshed.ipv4, vec![Ipv4Addr::new(10, 0, 0, 20)]);
        assert!(
            refreshed.ipv6.is_empty(),
            "AAAA 为空时应正常返回 A-only 结果"
        );
        assert!(server.query_count() > queries_after_first);

        // TTL 过期后自动重新查询。
        let queries_before_expiry = server.query_count();
        server.set_answers(MockDnsAnswers {
            ipv4: vec![Ipv4Addr::new(10, 0, 0, 30)],
            ipv6: Vec::new(),
            ttl: 60,
        });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let after_ttl = resolver
            .resolve("desktop.example.test", false)
            .await
            .expect("TTL 过期后解析失败");
        assert_eq!(after_ttl.ipv4, vec![Ipv4Addr::new(10, 0, 0, 30)]);
        assert!(server.query_count() > queries_before_expiry);
    }

    #[tokio::test]
    async fn resolver_supports_aaaa_only_and_skips_link_local() {
        let server = MockDnsServer::start(MockDnsAnswers {
            ipv4: Vec::new(),
            ipv6: vec!["fe80::1".parse().unwrap(), "2408:8207::20".parse().unwrap()],
            ttl: 60,
        })
        .await;
        let resolver =
            DualStackResolver::with_nameservers(&[server.addr], test_settings()).unwrap();
        let resolved = resolver
            .resolve("v6.example.test", false)
            .await
            .expect("AAAA-only 解析失败");
        assert!(resolved.ipv4.is_empty());
        assert_eq!(
            resolved.ipv6,
            vec!["2408:8207::20".parse::<Ipv6Addr>().unwrap()],
            "应排除 IPv6 link-local 地址"
        );
    }

    #[tokio::test]
    async fn resolver_handles_literals_localhost_and_doh_builder() {
        let server = MockDnsServer::start(MockDnsAnswers {
            ipv4: vec![Ipv4Addr::new(203, 0, 113, 9)],
            ipv6: Vec::new(),
            ttl: 60,
        })
        .await;
        let resolver =
            DualStackResolver::with_nameservers(&[server.addr], test_settings()).unwrap();
        let literal = resolver.resolve("10.0.0.110", false).await.unwrap();
        assert_eq!(literal.ipv4, vec![Ipv4Addr::new(10, 0, 0, 110)]);
        let localhost = resolver.resolve("localhost", false).await.unwrap();
        assert_eq!(localhost.ipv4, vec![Ipv4Addr::LOCALHOST]);
        assert_eq!(localhost.ipv6, vec![Ipv6Addr::LOCALHOST]);
        assert_eq!(
            server.query_count(),
            0,
            "IP 字面量与 localhost 不应查询上游 DNS"
        );

        // DoH 配置可成功构造（不在单元测试中发起外网请求）。
        let resolver = DualStackResolver::with_settings(ResolverSettings {
            doh: Some(DohProvider::Cloudflare),
            ..Default::default()
        })
        .expect("Cloudflare DoH 解析器应可构造");
        assert!(resolver
            .resolve("127.0.0.1", false)
            .await
            .unwrap()
            .is_ip_literal());
    }
}
