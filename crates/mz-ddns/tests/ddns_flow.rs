//! 本地模拟 STUN / HTTP API / RFC 2136 / DNS 的 DDNS 端到端测试。

use hickory_proto::op::{Message, OpCode, ResponseCode};
use hickory_proto::rr::rdata::tsig::TsigAlgorithm;
use hickory_proto::rr::rdata::{A, AAAA};
use hickory_proto::rr::{DNSClass, Name, RData, Record, RecordType, TSigResponseContext, TSigner};
use mz_core::resolver::{DualStackResolver, ResolverSettings};
use mz_ddns::{DdnsConfig, DdnsUpdater, MemorySecretStore, StunProbeConfig};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::task::JoinHandle;

const MAGIC_COOKIE: u32 = 0x2112_A442;
const BINDING_RESPONSE: u16 = 0x0101;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

// ---------------------------------------------------------------------------
// 通用测试辅助
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct SharedLog(Arc<Mutex<Vec<u8>>>);

impl SharedLog {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).to_string()
    }
}

impl Write for SharedLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedLog {
    type Writer = SharedLog;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mz-ddns-it-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建测试临时目录失败");
    dir
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// 模拟 STUN 服务器
// ---------------------------------------------------------------------------

struct MockStun {
    addr: SocketAddr,
    ip: Arc<Mutex<IpAddr>>,
    task: JoinHandle<()>,
}

impl MockStun {
    async fn start(bind: &str, initial: IpAddr) -> Option<Self> {
        let socket = UdpSocket::bind(bind).await.ok()?;
        let addr = socket.local_addr().ok()?;
        let ip = Arc::new(Mutex::new(initial));
        let ip_bg = Arc::clone(&ip);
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
                let mapped = *ip_bg.lock().unwrap();
                let response = build_stun_response(&txid, mapped, 54321);
                let _ = socket.send_to(&response, src).await;
            }
        });
        Some(Self { addr, ip, task })
    }

    fn set_ip(&self, ip: IpAddr) {
        *self.ip.lock().unwrap() = ip;
    }

    fn url(&self) -> String {
        self.addr.to_string()
    }
}

impl Drop for MockStun {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn build_stun_response(txid: &[u8; 12], ip: IpAddr, port: u16) -> Vec<u8> {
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
    let mut out = Vec::new();
    out.extend_from_slice(&BINDING_RESPONSE.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
    out.extend_from_slice(txid);
    out.extend_from_slice(&ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
    out.extend_from_slice(&(value.len() as u16).to_be_bytes());
    out.extend_from_slice(&value);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    let attr_len = (out.len() - 20) as u16;
    out[2..4].copy_from_slice(&attr_len.to_be_bytes());
    out
}

// ---------------------------------------------------------------------------
// 轻量 HTTP/1.1 模拟服务器
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl RecordedRequest {
    fn query_value(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn json_body(&self) -> Value {
        serde_json::from_slice(&self.body).expect("请求体不是有效 JSON")
    }
}

type MockHttpHandler = dyn Fn(&RecordedRequest) -> (u16, String) + Send + Sync;

struct MockHttp {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    task: JoinHandle<()>,
}

impl MockHttp {
    async fn start<F>(handler: F) -> Self
    where
        F: Fn(&RecordedRequest) -> (u16, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定 mock HTTP 失败");
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<MockHttpHandler> = Arc::new(handler);
        let requests_bg = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let requests = Arc::clone(&requests_bg);
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    if let Some(request) = read_http_request(&mut stream).await {
                        requests.lock().unwrap().push(request.clone());
                        let (status, body) = handler(&request);
                        let reason = if status == 200 { "OK" } else { "ERR" };
                        let response = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                    }
                });
            }
        });
        Self {
            addr,
            requests,
            task,
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for MockHttp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> Option<RecordedRequest> {
    let mut buf = Vec::new();
    let header_end = loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos;
        }
        let mut chunk = [0u8; 4096];
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 256 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?;
    let (path, query_raw) = target
        .split_once('?')
        .map(|(p, q)| (p.to_string(), q.to_string()))
        .unwrap_or_else(|| (target.to_string(), String::new()));
    let query = query_raw
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decode(key), percent_decode(value))
        })
        .collect();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let body_start = header_end + 4;
    while buf.len() < body_start + content_length {
        let mut chunk = [0u8; 4096];
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body_end = (body_start + content_length).min(buf.len());
    let body = buf[body_start..body_end].to_vec();
    Some(RecordedRequest {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = hex_val(bytes[i + 1]);
                let lo = hex_val(bytes[i + 2]);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Cloudflare 模拟
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct CfRecord {
    id: String,
    rtype: String,
    name: String,
    content: String,
    ttl: u32,
    proxied: bool,
}

impl CfRecord {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "type": self.rtype,
            "name": self.name,
            "content": self.content,
            "ttl": self.ttl,
            "proxied": self.proxied,
        })
    }
}

#[derive(Default)]
struct CfMockState {
    records: Vec<CfRecord>,
    fail: bool,
    next_id: u32,
}

async fn spawn_cloudflare_mock(initial: Vec<CfRecord>) -> (MockHttp, Arc<Mutex<CfMockState>>) {
    let state = Arc::new(Mutex::new(CfMockState {
        records: initial,
        fail: false,
        next_id: 100,
    }));
    let state_bg = Arc::clone(&state);
    let http = MockHttp::start(move |req| {
        let mut state = state_bg.lock().unwrap();
        if req.headers.get("authorization").map(String::as_str) != Some("Bearer test-cf-token-secret") {
            return (
                403,
                json!({"success": false, "errors": [{"code": 10000, "message": "Authentication error"}], "result": null}).to_string(),
            );
        }
        if state.fail {
            return (
                500,
                json!({"success": false, "errors": [{"code": 500, "message": "mock failure"}], "result": null}).to_string(),
            );
        }
        let prefix = "/client/v4/zones/zone-1/dns_records";
        if req.method == "GET" && req.path == prefix {
            let record_type = req.query_value("type").unwrap_or("");
            let name = req.query_value("name").unwrap_or("");
            let matched: Vec<Value> = state
                .records
                .iter()
                .filter(|record| record.rtype == record_type && record.name == name)
                .map(CfRecord::to_json)
                .collect();
            return (
                200,
                json!({"success": true, "errors": [], "result": matched}).to_string(),
            );
        }
        if req.method == "PUT" {
            if let Some(id) = req.path.strip_prefix(&format!("{prefix}/")) {
                let body = req.json_body();
                let Some(record) = state.records.iter_mut().find(|record| record.id == id) else {
                    return (
                        404,
                        json!({"success": false, "errors": [{"code": 81044, "message": "Record not found"}], "result": null}).to_string(),
                    );
                };
                record.rtype = body["type"].as_str().unwrap_or(&record.rtype).to_string();
                record.content = body["content"].as_str().unwrap_or(&record.content).to_string();
                record.ttl = body["ttl"].as_u64().unwrap_or(record.ttl as u64) as u32;
                record.proxied = body["proxied"].as_bool().unwrap_or(record.proxied);
                return (
                    200,
                    json!({"success": true, "errors": [], "result": record.to_json()}).to_string(),
                );
            }
        }
        if req.method == "POST" && req.path == prefix {
            let body = req.json_body();
            state.next_id += 1;
            let record = CfRecord {
                id: format!("rec-{}", state.next_id),
                rtype: body["type"].as_str().unwrap_or("A").to_string(),
                name: body["name"].as_str().unwrap_or("").to_string(),
                content: body["content"].as_str().unwrap_or("").to_string(),
                ttl: body["ttl"].as_u64().unwrap_or(120) as u32,
                proxied: body["proxied"].as_bool().unwrap_or(false),
            };
            state.records.push(record.clone());
            return (
                200,
                json!({"success": true, "errors": [], "result": record.to_json()}).to_string(),
            );
        }
        (
            404,
            json!({"success": false, "errors": [{"code": 404, "message": "not found"}], "result": null}).to_string(),
        )
    })
    .await;
    (http, state)
}

// ---------------------------------------------------------------------------
// RFC 2136 模拟服务器
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Debug)]
struct MockZone {
    a: Option<(Ipv4Addr, u32)>,
    aaaa: Option<(Ipv6Addr, u32)>,
    updates: Vec<Vec<Record>>,
}

struct MockDnsUpdate {
    addr: SocketAddr,
    zone: Arc<Mutex<MockZone>>,
    requests: Arc<Mutex<usize>>,
    task: JoinHandle<()>,
}

impl MockDnsUpdate {
    async fn start(key_secret: &[u8], key_name: &str) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("绑定 mock DNS 失败");
        let addr = socket.local_addr().unwrap();
        let signer = TSigner::new(
            key_secret.to_vec(),
            TsigAlgorithm::HmacSha256,
            Name::from_ascii(key_name).expect("key name"),
            300,
        )
        .expect("TSIGNer");
        let zone = Arc::new(Mutex::new(MockZone::default()));
        let zone_bg = Arc::clone(&zone);
        let requests = Arc::new(Mutex::new(0usize));
        let requests_bg = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            loop {
                let Ok((len, src)) = socket.recv_from(&mut buf).await else {
                    break;
                };
                *requests_bg.lock().unwrap() += 1;
                let Ok(message) = Message::from_vec(&buf[..len]) else {
                    continue;
                };
                if signer.verify_message_byte(&buf[..len], None, true).is_err() {
                    let mut response = Message::response(message.metadata.id, OpCode::Update);
                    response.metadata.response_code = ResponseCode::NotAuth;
                    if let Ok(bytes) = response.to_vec() {
                        let _ = socket.send_to(&bytes, src).await;
                    }
                    continue;
                }
                let request_mac = message
                    .signature()
                    .map(|sig| sig.data.mac.clone())
                    .unwrap_or_default();
                {
                    let mut zone = zone_bg.lock().unwrap();
                    zone.updates.push(message.authorities.clone());
                    for record in &message.authorities {
                        match (&record.data, record.dns_class) {
                            (RData::Update0(RecordType::A), DNSClass::ANY) => zone.a = None,
                            (RData::Update0(RecordType::AAAA), DNSClass::ANY) => zone.aaaa = None,
                            (RData::A(A(ip)), DNSClass::IN) => {
                                zone.a = Some((*ip, record.ttl));
                            }
                            (RData::AAAA(AAAA(ip)), DNSClass::IN) => {
                                zone.aaaa = Some((*ip, record.ttl));
                            }
                            _ => {}
                        }
                    }
                }
                let mut response = Message::response(message.metadata.id, OpCode::Update);
                response.metadata.response_code = ResponseCode::NoError;
                response.metadata.authoritative = true;
                let Ok(unsigned) = response.to_vec() else {
                    continue;
                };
                let context = TSigResponseContext::new(
                    message.metadata.id,
                    now_secs(),
                    signer.clone(),
                    request_mac,
                    None,
                );
                let Ok(tsig) = context.sign(&unsigned) else {
                    continue;
                };
                response.set_signature(tsig);
                if let Ok(bytes) = response.to_vec() {
                    let _ = socket.send_to(&bytes, src).await;
                }
            }
        });
        Self {
            addr,
            zone,
            requests,
            task,
        }
    }

    fn request_count(&self) -> usize {
        *self.requests.lock().unwrap()
    }
}

impl Drop for MockDnsUpdate {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// ---------------------------------------------------------------------------
// 模拟权威 DNS（用于验证 TTL 缓存与记录生效）
// ---------------------------------------------------------------------------

type MockDnsAnswers = (Option<Ipv4Addr>, Option<Ipv6Addr>, u32);

struct MockDnsServer {
    addr: SocketAddr,
    answers: Arc<Mutex<MockDnsAnswers>>,
    task: JoinHandle<()>,
}

impl MockDnsServer {
    async fn start(initial: MockDnsAnswers) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("绑定 mock DNS 失败");
        let addr = socket.local_addr().unwrap();
        let answers = Arc::new(Mutex::new(initial));
        let answers_bg = Arc::clone(&answers);
        let task = tokio::spawn(async move {
            let mut buf = [0u8; 1500];
            loop {
                let Ok((len, src)) = socket.recv_from(&mut buf).await else {
                    break;
                };
                let Ok(request) = Message::from_vec(&buf[..len]) else {
                    continue;
                };
                let Some(query) = request.queries.first().cloned() else {
                    continue;
                };
                let mut response = Message::response(request.metadata.id, request.metadata.op_code);
                response.metadata.recursion_desired = request.metadata.recursion_desired;
                response.metadata.recursion_available = true;
                response.metadata.response_code = ResponseCode::NoError;
                let (v4, v6, ttl) = *answers_bg.lock().unwrap();
                match query.query_type() {
                    RecordType::A => {
                        if let Some(ip) = v4 {
                            response.add_answer(Record::from_rdata(
                                query.name().clone(),
                                ttl,
                                RData::A(A(ip)),
                            ));
                        }
                    }
                    RecordType::AAAA => {
                        if let Some(ip) = v6 {
                            response.add_answer(Record::from_rdata(
                                query.name().clone(),
                                ttl,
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
            task,
        }
    }

    fn set(&self, v4: Option<Ipv4Addr>, v6: Option<Ipv6Addr>, ttl: u32) {
        *self.answers.lock().unwrap() = (v4, v6, ttl);
    }
}

impl Drop for MockDnsServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// ---------------------------------------------------------------------------
// 测试用例
// ---------------------------------------------------------------------------

fn fast_stun() -> StunProbeConfig {
    StunProbeConfig {
        timeout: Duration::from_millis(500),
        attempts: 1,
    }
}

#[tokio::test]
async fn cloudflare_updates_a_and_aaaa_only_on_change_and_redacts_logs() {
    let logs = SharedLog::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(logs.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let v4_stun = MockStun::start("127.0.0.1:0", "203.0.113.10".parse().unwrap())
        .await
        .expect("启动 IPv4 mock STUN 失败");
    let v6_stun = MockStun::start("[::1]:0", "2001:db8::10".parse().unwrap()).await;

    let initial = vec![
        CfRecord {
            id: "rec-a".into(),
            rtype: "A".into(),
            name: "pc.example.com".into(),
            content: "198.51.100.1".into(),
            ttl: 120,
            proxied: false,
        },
        CfRecord {
            id: "rec-aaaa".into(),
            rtype: "AAAA".into(),
            name: "pc.example.com".into(),
            content: "2001:db8::1".into(),
            ttl: 120,
            proxied: false,
        },
    ];
    let (mock, cf_state) = spawn_cloudflare_mock(initial).await;
    let dir = temp_dir("cf");
    let state_file = dir.join("state.json");
    let mut stun_v6: Vec<String> = Vec::new();
    if let Some(server) = &v6_stun {
        stun_v6.push(server.url());
    }
    let config = DdnsConfig::from_json_str(&format!(
        r#"{{
            "provider": "cloudflare",
            "domain": "pc.example.com",
            "zone_id": "zone-1",
            "ttl": 120,
            "proxied": false,
            "api_base": "{}/client/v4",
            "stun_ipv4": ["{}"],
            "stun_ipv6": [{}],
            "state_file": {}
        }}"#,
        mock.base_url(),
        v4_stun.url(),
        stun_v6
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(","),
        serde_json::to_string(&state_file).unwrap()
    ))
    .expect("配置应通过校验");
    let store = Arc::new(
        MemorySecretStore::new()
            .with_secret("ddns:cloudflare:pc.example.com", "test-cf-token-secret"),
    );
    let mut updater = DdnsUpdater::new(config.clone(), store.clone())
        .expect("创建更新器失败")
        .with_stun_config(fast_stun());

    let first = updater.check_once().await.expect("首次更新应成功");
    assert!(first.changed);
    assert!(first.updated);
    assert_eq!(first.probed_ipv4, Some("203.0.113.10".parse().unwrap()));
    assert!(first.records.contains(&"A->203.0.113.10".to_string()));
    let requests = mock.requests();
    let methods: Vec<(String, String)> = requests
        .iter()
        .map(|req| (req.method.clone(), req.path.clone()))
        .collect();
    assert!(requests
        .iter()
        .all(|req| req.headers.get("authorization").map(String::as_str)
            == Some("Bearer test-cf-token-secret")));
    assert!(methods.contains(&("GET".into(), "/client/v4/zones/zone-1/dns_records".into())));
    assert!(methods.contains(&(
        "PUT".into(),
        "/client/v4/zones/zone-1/dns_records/rec-a".into()
    )));
    let put_a = requests
        .iter()
        .find(|req| req.method == "PUT" && req.path.ends_with("/rec-a"))
        .unwrap();
    let body = put_a.json_body();
    assert_eq!(body["content"], "203.0.113.10");
    assert_eq!(body["ttl"], 120);
    assert_eq!(body["type"], "A");
    assert_eq!(body["proxied"], false);
    {
        let state = cf_state.lock().unwrap();
        assert_eq!(state.records[0].content, "203.0.113.10");
        if v6_stun.is_some() {
            assert_eq!(state.records[1].content, "2001:db8::10");
            assert!(first.records.contains(&"AAAA->2001:db8::10".to_string()));
            assert!(methods
                .iter()
                .any(|(m, p)| m == "PUT" && p.ends_with("/rec-aaaa")));
        }
    }
    let saved = std::fs::read_to_string(&state_file).unwrap();
    assert!(saved.contains("203.0.113.10"));
    if v6_stun.is_some() {
        assert!(saved.contains("2001:db8::10"));
    }

    // 地址未变化：不调用服务商（请求数保持不变）。
    let before = mock.request_count();
    let second = updater.check_once().await.expect("第二次检查应成功");
    assert!(!second.changed);
    assert!(!second.updated);
    assert_eq!(
        mock.request_count(),
        before,
        "地址未变化时不应发起 HTTP 请求"
    );

    // 仅 IPv4 变化：只更新 A 记录，不触碰 AAAA。
    v4_stun.set_ip("203.0.113.20".parse().unwrap());
    let before = mock.request_count();
    let third = updater.check_once().await.expect("IPv4 变化更新应成功");
    assert!(third.changed && third.updated);
    assert_eq!(third.records, vec!["A->203.0.113.20".to_string()]);
    let new_requests = mock.requests()[before..].to_vec();
    assert_eq!(new_requests.len(), 2, "应只有 GET A + PUT A 两个请求");
    assert!(new_requests
        .iter()
        .all(|req| req.query_value("type") != Some("AAAA")));
    assert!(new_requests.iter().any(|req| req.path.ends_with("/rec-a")));
    assert_eq!(updater.state().ipv4, Some("203.0.113.20".parse().unwrap()));

    // 模拟重启：复用状态文件，相同地址不应更新。
    let restarted = DdnsUpdater::new(config.clone(), store.clone())
        .unwrap()
        .with_stun_config(fast_stun());
    let before = mock.request_count();
    let mut restarted = restarted;
    let fourth = restarted.check_once().await.unwrap();
    assert!(!fourth.changed);
    assert_eq!(mock.request_count(), before);

    // 服务商失败：返回错误、状态不前进、错误信息不含 token。
    v4_stun.set_ip("203.0.113.30".parse().unwrap());
    cf_state.lock().unwrap().fail = true;
    let err = restarted.check_once().await.unwrap_err();
    let err_text = format!("{err:#}");
    assert!(!err_text.contains("test-cf-token-secret"));
    assert!(!err_text.to_ascii_lowercase().contains("bearer"));
    assert_eq!(
        restarted.state().ipv4,
        Some("203.0.113.20".parse().unwrap())
    );

    cf_state.lock().unwrap().fail = false;
    let recovered = restarted.check_once().await.unwrap();
    assert!(recovered.updated);
    assert_eq!(
        restarted.state().ipv4,
        Some("203.0.113.30".parse().unwrap())
    );

    let log_text = logs.text();
    assert!(!log_text.is_empty(), "应捕获到 DDNS 日志");
    assert!(!log_text.contains("test-cf-token-secret"));
    assert!(!log_text.to_ascii_lowercase().contains("bearer"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn duckdns_updates_on_change_and_errors_do_not_leak_token() {
    let logs = SharedLog::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(logs.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let v4_stun = MockStun::start("127.0.0.1:0", "198.51.100.50".parse().unwrap())
        .await
        .expect("启动 IPv4 mock STUN 失败");
    let fail = Arc::new(Mutex::new(false));
    let fail_bg = Arc::clone(&fail);
    let mock = MockHttp::start(move |req| {
        if req.path != "/update" {
            return (404, "KO".to_string());
        }
        if req.query_value("domains") != Some("myhome") {
            return (200, "KO".to_string());
        }
        if req.query_value("token") != Some("duck-secret-token-xyz") {
            return (200, "KO".to_string());
        }
        if req.query_value("ip").is_none() {
            return (200, "KO".to_string());
        }
        if *fail_bg.lock().unwrap() {
            return (200, "KO".to_string());
        }
        (200, "OK".to_string())
    })
    .await;

    let dir = temp_dir("duck");
    let config = DdnsConfig::from_json_str(&format!(
        r#"{{
            "provider": "duckdns",
            "domain": "myhome.duckdns.org",
            "ttl": 60,
            "api_base": "{}",
            "stun_ipv4": ["{}"],
            "stun_ipv6": [],
            "state_file": {}
        }}"#,
        mock.base_url(),
        v4_stun.url(),
        serde_json::to_string(&dir.join("state.json")).unwrap()
    ))
    .unwrap();
    let store = Arc::new(
        MemorySecretStore::new()
            .with_secret("ddns:duckdns:myhome.duckdns.org", "duck-secret-token-xyz"),
    );
    let mut updater = DdnsUpdater::new(config, store)
        .unwrap()
        .with_stun_config(fast_stun());

    let first = updater.check_once().await.unwrap();
    assert!(first.changed && first.updated);
    assert_eq!(first.records, vec!["A->198.51.100.50".to_string()]);
    let requests = mock.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].query_value("domains"), Some("myhome"));
    assert_eq!(
        requests[0].query_value("token"),
        Some("duck-secret-token-xyz")
    );
    assert_eq!(requests[0].query_value("ip"), Some("198.51.100.50"));
    assert!(requests[0].query_value("ipv6").is_none());

    let before = mock.request_count();
    let second = updater.check_once().await.unwrap();
    assert!(!second.changed);
    assert_eq!(mock.request_count(), before);

    v4_stun.set_ip("198.51.100.60".parse().unwrap());
    let third = updater.check_once().await.unwrap();
    assert!(third.updated);
    let last = mock.requests().last().cloned().unwrap();
    assert_eq!(last.query_value("ip"), Some("198.51.100.60"));

    // DuckDNS 返回 KO：报错且不泄露 token。
    v4_stun.set_ip("198.51.100.70".parse().unwrap());
    *fail.lock().unwrap() = true;
    let err = updater.check_once().await.unwrap_err();
    let err_text = format!("{err:#}");
    assert!(err_text.contains("DuckDNS"));
    assert!(!err_text.contains("duck-secret-token-xyz"));

    let log_text = logs.text();
    assert!(!log_text.contains("duck-secret-token-xyz"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rfc2136_tsig_updates_changed_rrset_and_preserves_other_family() {
    let key = b"0123456789abcdef".to_vec();
    let key_b64 = base64_encode(&key);
    let v4_stun = MockStun::start("127.0.0.1:0", "203.0.113.80".parse().unwrap())
        .await
        .expect("启动 IPv4 mock STUN 失败");
    let v6_stun = MockStun::start("[::1]:0", "2001:db8::80".parse().unwrap()).await;
    let dns = MockDnsUpdate::start(&key, "ddns-key.").await;
    let dir = temp_dir("rfc2136");
    let mut stun_v6: Vec<String> = Vec::new();
    if let Some(server) = &v6_stun {
        stun_v6.push(server.url());
    }
    let config = DdnsConfig::from_json_str(&format!(
        r#"{{
            "provider": "rfc2136",
            "domain": "pc.example.com",
            "zone": "example.com",
            "server": "{}",
            "key_name": "ddns-key",
            "algorithm": "hmac-sha256",
            "ttl": 90,
            "stun_ipv4": ["{}"],
            "stun_ipv6": [{}],
            "state_file": {}
        }}"#,
        dns.addr,
        v4_stun.url(),
        stun_v6
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(","),
        serde_json::to_string(&dir.join("state.json")).unwrap()
    ))
    .unwrap();
    let store =
        Arc::new(MemorySecretStore::new().with_secret("ddns:rfc2136:pc.example.com", key_b64));
    let mut updater = DdnsUpdater::new(config, store)
        .unwrap()
        .with_stun_config(fast_stun());

    let first = updater
        .check_once()
        .await
        .expect("首次 RFC 2136 更新应成功");
    assert!(first.changed && first.updated);
    assert!(first.records.contains(&"A->203.0.113.80".to_string()));
    {
        let zone = dns.zone.lock().unwrap();
        assert_eq!(zone.a, Some(("203.0.113.80".parse().unwrap(), 90)));
        if v6_stun.is_some() {
            assert_eq!(zone.aaaa, Some(("2001:db8::80".parse().unwrap(), 90)));
            assert!(first.records.contains(&"AAAA->2001:db8::80".to_string()));
        }
        assert_eq!(zone.updates.len(), 1);
    }

    let before = dns.request_count();
    let second = updater.check_once().await.unwrap();
    assert!(!second.changed);
    assert_eq!(
        dns.request_count(),
        before,
        "地址未变化时不应发送 DNS UPDATE"
    );

    // 仅 IPv4 变化：UPDATE 中只有 A 的删除+新增，保留 AAAA。
    v4_stun.set_ip("203.0.113.90".parse().unwrap());
    let third = updater.check_once().await.expect("IPv4 变化更新应成功");
    assert!(third.changed && third.updated);
    assert_eq!(third.records, vec!["A->203.0.113.90".to_string()]);
    {
        let zone = dns.zone.lock().unwrap();
        assert_eq!(zone.a, Some(("203.0.113.90".parse().unwrap(), 90)));
        if v6_stun.is_some() {
            assert_eq!(zone.aaaa, Some(("2001:db8::80".parse().unwrap(), 90)));
        }
        let last_update = zone.updates.last().unwrap();
        assert!(last_update.iter().any(
            |r| matches!(r.data, RData::Update0(RecordType::A)) && r.dns_class == DNSClass::ANY
        ));
        assert!(last_update.iter().any(|r| matches!(r.data, RData::A(A(ip)) if ip == "203.0.113.90".parse::<Ipv4Addr>().unwrap())));
        assert!(!last_update
            .iter()
            .any(|r| matches!(r.data, RData::Update0(RecordType::AAAA) | RData::AAAA(_))));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rfc2136_rejects_bad_tsig_response() {
    let v4_stun = MockStun::start("127.0.0.1:0", "203.0.113.99".parse().unwrap())
        .await
        .expect("启动 IPv4 mock STUN 失败");
    // 服务端使用不同密钥：客户端请求验签失败，服务端返回 NotAuth（无 TSIG），客户端应报错。
    let dns = MockDnsUpdate::start(b"different-key-000", "ddns-key.").await;
    let dir = temp_dir("rfc2136-bad");
    let config = DdnsConfig::from_json_str(&format!(
        r#"{{
            "provider": "rfc2136",
            "domain": "pc.example.com",
            "zone": "example.com",
            "server": "{}",
            "key_name": "ddns-key",
            "stun_ipv4": ["{}"],
            "stun_ipv6": [],
            "state_file": {}
        }}"#,
        dns.addr,
        v4_stun.url(),
        serde_json::to_string(&dir.join("state.json")).unwrap()
    ))
    .unwrap();
    let store = Arc::new(MemorySecretStore::new().with_secret(
        "ddns:rfc2136:pc.example.com",
        base64_encode(b"0123456789abcdef"),
    ));
    let mut updater = DdnsUpdater::new(config, store)
        .unwrap()
        .with_stun_config(fast_stun());
    let err = updater.check_once().await.unwrap_err();
    assert!(format!("{err:#}").to_ascii_uppercase().contains("TSIG"));
    assert_eq!(dns.request_count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn resolver_sees_new_address_within_two_ttl_after_ddns_update() {
    let dns = MockDnsServer::start((
        Some("198.51.100.10".parse().unwrap()),
        None,
        1, // 1 秒 TTL，便于在测试中验证 2 个 TTL 内生效
    ))
    .await;
    let resolver = DualStackResolver::with_nameservers(
        &[dns.addr],
        ResolverSettings {
            use_hosts_file: false,
            timeout: Duration::from_secs(2),
            attempts: 1,
            ..Default::default()
        },
    )
    .expect("创建 resolver 失败");
    let old = resolver.resolve("pc.example.com", false).await.unwrap();
    assert_eq!(old.ipv4, vec!["198.51.100.10".parse::<Ipv4Addr>().unwrap()]);

    // 模拟 DDNS 更新后权威 DNS 记录变化。
    dns.set(Some("203.0.113.111".parse().unwrap()), None, 1);
    tokio::time::sleep(Duration::from_millis(2300)).await;
    let new = resolver.resolve("pc.example.com", false).await.unwrap();
    assert_eq!(new.ipv4, vec!["203.0.113.111".parse::<Ipv4Addr>().unwrap()]);

    // 失败强制刷新会清空缓存并立即取到新地址。
    dns.set(Some("203.0.113.112".parse().unwrap()), None, 1);
    let forced = resolver.resolve("pc.example.com", true).await.unwrap();
    assert_eq!(
        forced.ipv4,
        vec!["203.0.113.112".parse::<Ipv4Addr>().unwrap()]
    );
}

#[tokio::test]
async fn missing_secret_returns_clear_error_without_network_update() {
    let v4_stun = MockStun::start("127.0.0.1:0", "203.0.113.120".parse().unwrap())
        .await
        .expect("启动 IPv4 mock STUN 失败");
    let dir = temp_dir("missing-secret");
    let config: DdnsConfig = DdnsConfig::from_json_str(&format!(
        r#"{{
            "provider": "duckdns",
            "domain": "nohome.duckdns.org",
            "stun_ipv4": ["{}"],
            "stun_ipv6": [],
            "state_file": {}
        }}"#,
        v4_stun.url(),
        serde_json::to_string(&dir.join("state.json")).unwrap()
    ))
    .unwrap();
    let store = Arc::new(MemorySecretStore::new());
    let mut updater = DdnsUpdater::new(config, store)
        .unwrap()
        .with_stun_config(fast_stun());
    let err = updater.check_once().await.unwrap_err();
    let text = format!("{err:#}");
    assert!(text.contains("ddns:duckdns:nohome.duckdns.org"));
    assert!(!Path::new(&dir.join("state.json")).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[tokio::test]
async fn run_loop_checks_immediately_and_stops_on_cancel() {
    let v4_stun = MockStun::start("127.0.0.1:0", "203.0.113.130".parse().unwrap())
        .await
        .expect("启动 IPv4 mock STUN 失败");
    let mock = MockHttp::start(|req| {
        if req.path == "/update"
            && req.query_value("token") == Some("loop-token-secret")
            && req.query_value("ip") == Some("203.0.113.130")
        {
            (200, "OK".to_string())
        } else {
            (200, "KO".to_string())
        }
    })
    .await;
    let dir = temp_dir("run-loop");
    let config = DdnsConfig::from_json_str(&format!(
        r#"{{
            "provider": "duckdns",
            "domain": "loophome.duckdns.org",
            "ttl": 60,
            "interval_secs": 1,
            "api_base": "{}",
            "stun_ipv4": ["{}"],
            "stun_ipv6": [],
            "state_file": {}
        }}"#,
        mock.base_url(),
        v4_stun.url(),
        serde_json::to_string(&dir.join("state.json")).unwrap()
    ))
    .unwrap();
    let store = Arc::new(
        MemorySecretStore::new()
            .with_secret("ddns:duckdns:loophome.duckdns.org", "loop-token-secret"),
    );
    let updater = DdnsUpdater::new(config, store)
        .unwrap()
        .with_stun_config(fast_stun());
    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(mz_ddns::run_loop(updater, cancel_rx));

    let mut waited = 0;
    while mock.request_count() == 0 && waited < 80 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        waited += 1;
    }
    assert_eq!(mock.request_count(), 1, "run_loop 启动后应立即执行一次检查");
    let _ = cancel_tx.send(true);
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .expect("run_loop 应在取消信号后及时退出")
        .expect("run_loop 任务 panic")
        .expect("run_loop 返回错误");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(mock.request_count(), 1, "取消后不应继续发起更新");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_validate_and_secret_roundtrip() {
    use std::process::{Command, Stdio};
    let dir = temp_dir("cli");
    let config_path = dir.join("ddns.json");
    let config_json = json!({
        "provider": "duckdns",
        "domain": "clihome.duckdns.org",
        "ttl": 60,
        "stun_ipv4": ["127.0.0.1:3478"],
        "stun_ipv6": []
    });
    std::fs::write(&config_path, config_json.to_string()).unwrap();
    let bin = env!("CARGO_BIN_EXE_mz-ddns");

    let output = Command::new(bin)
        .args(["validate", "--config"])
        .arg(&config_path)
        .output()
        .expect("运行 mz-ddns validate 失败");
    assert!(output.status.success(), "validate 应成功: {output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("provider=duckdns"));
    assert!(stdout.contains("domain=clihome.duckdns.org"));
    assert!(stdout.contains("credential=ddns:duckdns:clihome.duckdns.org"));

    let store_path = dir.join("secrets.json");
    let mut child = Command::new(bin)
        .args([
            "set-secret",
            "--name",
            "ddns:duckdns:clihome.duckdns.org",
            "--store",
        ])
        .arg(&store_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("启动 mz-ddns set-secret 失败");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"cli-token-secret-value\n")
        .unwrap();
    let output = child.wait_with_output().expect("等待 set-secret 结束");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("已保存凭证"));
    assert!(!stdout.contains("cli-token-secret-value"));

    let output = Command::new(bin)
        .args([
            "delete-secret",
            "--name",
            "ddns:duckdns:clihome.duckdns.org",
            "--store",
        ])
        .arg(&store_path)
        .output()
        .expect("运行 delete-secret 失败");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("已删除凭证"));
    let _ = std::fs::remove_dir_all(&dir);
}
