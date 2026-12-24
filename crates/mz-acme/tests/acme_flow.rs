//! 本地模拟 ACME CA（RFC 8555）端到端测试：JWS 验签、HTTP-01 质询、CSR 签发证书链、复用与续期。

use mz_acme::{ensure_certificate_with_responder, AcmeConfig, Http01Responder};
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose,
};

use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use time::{Duration as TimeDuration, OffsetDateTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

// ---------------------------------------------------------------------------
// 辅助
// ---------------------------------------------------------------------------

fn b64url(data: impl AsRef<[u8]>) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn b64url_decode(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text.trim().trim_end_matches('='))
        .expect("base64url 解码失败")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mz-acme-it-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建临时目录失败");
    dir
}

fn now_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// 极简 HTTP 请求解析
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> Option<RecordedRequest> {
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
    let path = parts.next()?.to_string();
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
    Some(RecordedRequest {
        method,
        path,
        body: buf[body_start..body_end].to_vec(),
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

async fn http_get(addr: SocketAddr, path: &str, host: &str) -> std::io::Result<(u16, String)> {
    let mut stream = TcpStream::connect(addr).await?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await?;
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((status, body.to_string()))
}

// ---------------------------------------------------------------------------
// 模拟 ACME CA
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct MockReport {
    requests: Vec<String>,
    jws_verified: usize,
    new_accounts: usize,
    new_orders: usize,
    challenge_validations: usize,
    certs_issued: usize,
    last_error: Option<String>,
}

struct MockOrder {
    domain: String,
    status: String,
    auth_status: String,
    challenge_status: String,
    token: String,
    cert_pem: Option<String>,
}

struct MockState {
    base_url: String,
    challenge_addr: SocketAddr,
    ca_pem: String,
    issuer: CertifiedIssuer<'static, KeyPair>,
    cert_validity_days: i64,
    nonces: HashSet<String>,
    used_nonces: HashSet<String>,
    counter: u64,
    account_kid: String,
    account_thumbprint: Option<String>,
    account_public_key: Option<Vec<u8>>,
    orders: HashMap<u64, MockOrder>,
    report: Arc<Mutex<MockReport>>,
}

struct MockResponse {
    status: u16,
    content_type: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockResponse {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            headers: Vec::new(),
            body: serde_json::to_vec(&value).unwrap(),
        }
    }

    fn problem(status: u16, kind: &str, detail: &str) -> Self {
        Self::json(
            status,
            json!({
                "type": format!("urn:ietf:params:acme:error:{kind}"),
                "detail": detail,
                "status": status,
            }),
        )
    }
}

struct MockAcmeServer {
    base_url: String,
    report: Arc<Mutex<MockReport>>,
    task: JoinHandle<()>,
}

impl MockAcmeServer {
    async fn start(challenge_addr: SocketAddr, cert_validity_days: i64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定 mock ACME 失败");
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        let mut ca_params = CertificateParams::default();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "Mock ACME Intermediate");
        ca_params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
        ];
        let ca_key = KeyPair::generate().expect("生成 CA 密钥失败");
        let issuer: CertifiedIssuer<'static, KeyPair> =
            CertifiedIssuer::self_signed(ca_params, ca_key).expect("生成 mock CA 失败");
        let ca_pem = issuer.pem();

        let report = Arc::new(Mutex::new(MockReport::default()));
        let mut state = MockState {
            base_url: base_url.clone(),
            challenge_addr,
            ca_pem,
            issuer,
            cert_validity_days,
            nonces: HashSet::new(),
            used_nonces: HashSet::new(),
            counter: 0,
            account_kid: format!("{base_url}/acct/1"),
            account_thumbprint: None,
            account_public_key: None,
            orders: HashMap::new(),
            report: Arc::clone(&report),
        };
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                if let Some(request) = read_http_request(&mut stream).await {
                    let nonce = {
                        state.counter += 1;
                        let nonce = format!("nonce-{}", state.counter);
                        state.nonces.insert(nonce.clone());
                        nonce
                    };
                    {
                        let mut report = state.report.lock().unwrap();
                        report
                            .requests
                            .push(format!("{} {}", request.method, request.path));
                    }
                    let mut response = match handle_request(&mut state, &request).await {
                        Ok(response) => response,
                        Err((status, kind, detail)) => {
                            state.report.lock().unwrap().last_error =
                                Some(format!("{status} {kind}: {detail}"));
                            MockResponse::problem(status, kind, &detail)
                        }
                    };
                    response.headers.push(("Replay-Nonce".to_string(), nonce));
                    let reason = if response.status < 300 { "OK" } else { "ERR" };
                    let mut head = format!(
                        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        response.status,
                        response.content_type,
                        response.body.len()
                    );
                    for (name, value) in response.headers {
                        head.push_str(&format!("{name}: {value}\r\n"));
                    }
                    head.push_str("\r\n");
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&response.body).await;
                    let _ = stream.shutdown().await;
                }
            }
        });
        Self {
            base_url,
            report,
            task,
        }
    }

    fn report(&self) -> MockReport {
        self.report.lock().unwrap().clone()
    }
}

impl Drop for MockAcmeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type MockResult<T> = std::result::Result<T, (u16, &'static str, String)>;

async fn handle_request(state: &mut MockState, req: &RecordedRequest) -> MockResult<MockResponse> {
    let path = req.path.split('?').next().unwrap_or(&req.path).to_string();
    if req.method == "GET" && path == "/directory" {
        return Ok(MockResponse::json(
            200,
            json!({
                "newNonce": format!("{}/new-nonce", state.base_url),
                "newAccount": format!("{}/new-account", state.base_url),
                "newOrder": format!("{}/new-order", state.base_url),
                "meta": {"termsOfService": format!("{}/tos", state.base_url)}
            }),
        ));
    }
    if (req.method == "HEAD" || req.method == "GET") && path == "/new-nonce" {
        return Ok(MockResponse {
            status: 200,
            content_type: "application/json",
            headers: Vec::new(),
            body: Vec::new(),
        });
    }
    if req.method != "POST" {
        return Err((
            405,
            "malformed",
            format!("method not allowed: {}", req.method),
        ));
    }

    if path == "/new-account" {
        let (protected, payload) = verify_jws(state, req, false)?;
        let Some(jwk) = protected.get("jwk") else {
            return Err((400, "malformed", "new-account 需要 jwk".to_string()));
        };
        let (public_key, thumbprint) = jwk_to_public_key(jwk)?;
        if state.account_public_key.is_none() {
            state.account_public_key = Some(public_key);
            state.account_thumbprint = Some(thumbprint);
            state.report.lock().unwrap().new_accounts += 1;
        } else if state.account_thumbprint.as_deref() != Some(thumbprint.as_str()) {
            return Err((409, "malformed", "账户密钥不一致".to_string()));
        }
        let _ = payload;
        let mut response = MockResponse::json(
            201,
            json!({"status": "valid", "orders": format!("{}/orders", state.base_url)}),
        );
        response
            .headers
            .push(("Location".to_string(), state.account_kid.clone()));
        return Ok(response);
    }

    if path == "/new-order" {
        let (_protected, payload) = verify_jws(state, req, true)?;
        let payload =
            payload.ok_or_else(|| (400, "malformed", "new-order 缺少 payload".to_string()))?;
        let domain = payload["identifiers"][0]["value"]
            .as_str()
            .ok_or_else(|| (400, "malformed", "identifiers 缺少域名".to_string()))?
            .to_string();
        state.counter += 1;
        let id = state.counter;
        let token = format!("token-{id}");
        state.orders.insert(
            id,
            MockOrder {
                domain,
                status: "pending".to_string(),
                auth_status: "pending".to_string(),
                challenge_status: "pending".to_string(),
                token,
                cert_pem: None,
            },
        );
        state.report.lock().unwrap().new_orders += 1;
        let mut response = MockResponse::json(201, order_json(state, id));
        response.headers.push((
            "Location".to_string(),
            format!("{}/order/{id}", state.base_url),
        ));
        return Ok(response);
    }

    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (req.method.as_str(), segments.as_slice()) {
        ("POST", ["order", id]) => {
            let id: u64 = parse_id(id)?;
            check_post_as_get(state, req)?;
            Ok(MockResponse::json(200, order_json(state, id)))
        }
        ("POST", ["authz", id]) => {
            let id: u64 = parse_id(id)?;
            check_post_as_get(state, req)?;
            let order = state
                .orders
                .get(&id)
                .ok_or_else(|| (404, "malformed", "authz 不存在".to_string()))?;
            Ok(MockResponse::json(
                200,
                json!({
                    "status": order.auth_status,
                    "identifier": {"type": "dns", "value": order.domain},
                    "challenges": [{
                        "type": "http-01",
                        "url": format!("{}/challenge/{id}", state.base_url),
                        "token": order.token,
                        "status": order.challenge_status,
                    }]
                }),
            ))
        }
        ("POST", ["challenge", id]) => {
            let id: u64 = parse_id(id)?;
            let (_protected, payload) = verify_jws(state, req, true)?;
            if payload.is_none() {
                return Err((400, "malformed", "challenge 响应需要 payload".to_string()));
            }
            let (token, domain) = {
                let order = state
                    .orders
                    .get(&id)
                    .ok_or_else(|| (404, "malformed", "challenge 不存在".to_string()))?;
                (order.token.clone(), order.domain.clone())
            };
            let path = format!("/.well-known/acme-challenge/{token}");
            let expected = format!(
                "{token}.{}",
                state.account_thumbprint.as_deref().unwrap_or("")
            );
            let valid = match http_get(state.challenge_addr, &path, &domain).await {
                Ok((200, body)) => body.trim() == expected,
                _ => false,
            };
            {
                let order = state.orders.get_mut(&id).unwrap();
                if valid {
                    order.challenge_status = "valid".to_string();
                    order.auth_status = "valid".to_string();
                    order.status = "ready".to_string();
                } else {
                    order.challenge_status = "invalid".to_string();
                    order.auth_status = "invalid".to_string();
                    order.status = "invalid".to_string();
                }
            }
            if valid {
                state.report.lock().unwrap().challenge_validations += 1;
            }
            let order = state.orders.get(&id).unwrap();
            Ok(MockResponse::json(
                200,
                json!({
                    "type": "http-01",
                    "url": format!("{}/challenge/{id}", state.base_url),
                    "token": order.token,
                    "status": order.challenge_status,
                }),
            ))
        }
        ("POST", ["finalize", id]) => {
            let id: u64 = parse_id(id)?;
            let (_protected, payload) = verify_jws(state, req, true)?;
            let payload =
                payload.ok_or_else(|| (400, "malformed", "finalize 缺少 payload".to_string()))?;
            let csr_b64 = payload["csr"]
                .as_str()
                .ok_or_else(|| (400, "malformed", "finalize 缺少 csr".to_string()))?;
            let status = state
                .orders
                .get(&id)
                .map(|o| o.status.clone())
                .ok_or_else(|| (404, "malformed", "订单不存在".to_string()))?;
            if status != "ready" {
                return Err((
                    403,
                    "orderNotReady",
                    format!("订单状态不是 ready: {status}"),
                ));
            }
            let csr_der =
                rustls_pki_types::CertificateSigningRequestDer::from(b64url_decode(csr_b64));
            let mut csr = rcgen::CertificateSigningRequestParams::from_der(&csr_der)
                .map_err(|err| (400, "badCSR", format!("解析 CSR 失败: {err}")))?;
            let now = OffsetDateTime::now_utc();
            csr.params.not_before = now - TimeDuration::days(1);
            csr.params.not_after = now + TimeDuration::days(state.cert_validity_days);
            csr.params.key_usages = vec![
                KeyUsagePurpose::DigitalSignature,
                KeyUsagePurpose::KeyEncipherment,
            ];
            csr.params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            let leaf = csr
                .signed_by(&*state.issuer)
                .map_err(|err| (500, "serverInternal", format!("签发证书失败: {err}")))?;
            let chain = format!("{}{}", leaf.pem(), state.ca_pem);
            {
                let order = state.orders.get_mut(&id).unwrap();
                order.status = "valid".to_string();
                order.cert_pem = Some(chain);
            }
            state.report.lock().unwrap().certs_issued += 1;
            Ok(MockResponse::json(200, order_json(state, id)))
        }
        ("POST", ["cert", id]) => {
            let id: u64 = parse_id(id)?;
            check_post_as_get(state, req)?;
            let chain = state
                .orders
                .get(&id)
                .and_then(|o| o.cert_pem.clone())
                .ok_or_else(|| (404, "malformed", "证书不存在".to_string()))?;
            Ok(MockResponse {
                status: 200,
                content_type: "application/pem-certificate-chain",
                headers: Vec::new(),
                body: chain.into_bytes(),
            })
        }
        _ => Err((404, "malformed", format!("未知 ACME 路径: {path}"))),
    }
}

fn parse_id(raw: &str) -> MockResult<u64> {
    raw.parse::<u64>()
        .map_err(|_| (400, "malformed", format!("非法 ID: {raw}")))
}

fn order_json(state: &MockState, id: u64) -> Value {
    let order = &state.orders[&id];
    let mut value = json!({
        "status": order.status,
        "identifiers": [{"type": "dns", "value": order.domain}],
        "authorizations": [format!("{}/authz/{id}", state.base_url)],
        "finalize": format!("{}/finalize/{id}", state.base_url),
    });
    if order.status == "valid" {
        value["certificate"] = json!(format!("{}/cert/{id}", state.base_url));
    }
    value
}

fn check_post_as_get(state: &mut MockState, req: &RecordedRequest) -> MockResult<()> {
    let (_protected, payload) = verify_jws(state, req, true)?;
    if payload.is_some() {
        return Err((400, "malformed", "POST-as-GET 必须为空 payload".to_string()));
    }
    Ok(())
}

fn jwk_to_public_key(jwk: &Value) -> MockResult<(Vec<u8>, String)> {
    if jwk["kty"].as_str() != Some("EC") || jwk["crv"].as_str() != Some("P-256") {
        return Err((400, "malformed", "只支持 P-256 JWK".to_string()));
    }
    let x_str = jwk["x"]
        .as_str()
        .ok_or_else(|| (400, "malformed", "JWK 缺少 x".to_string()))?;
    let y_str = jwk["y"]
        .as_str()
        .ok_or_else(|| (400, "malformed", "JWK 缺少 y".to_string()))?;
    let x = b64url_decode(x_str);
    let y = b64url_decode(y_str);
    if x.len() != 32 || y.len() != 32 {
        return Err((400, "malformed", "JWK 坐标长度错误".to_string()));
    }
    let mut public = Vec::with_capacity(65);
    public.push(0x04);
    public.extend_from_slice(&x);
    public.extend_from_slice(&y);
    let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x_str}","y":"{y_str}"}}"#);
    let thumbprint = b64url(Sha256::digest(canonical.as_bytes()));
    Ok((public, thumbprint))
}

fn verify_jws(
    state: &mut MockState,
    req: &RecordedRequest,
    require_kid: bool,
) -> MockResult<(Value, Option<Value>)> {
    let body: Value = serde_json::from_slice(&req.body)
        .map_err(|err| (400, "malformed", format!("JWS 请求体不是 JSON: {err}")))?;
    let protected_b64 = body["protected"]
        .as_str()
        .ok_or_else(|| (400, "malformed", "JWS 缺少 protected".to_string()))?;
    let payload_b64 = body["payload"]
        .as_str()
        .ok_or_else(|| (400, "malformed", "JWS 缺少 payload".to_string()))?;
    let signature_b64 = body["signature"]
        .as_str()
        .ok_or_else(|| (400, "malformed", "JWS 缺少 signature".to_string()))?;
    let protected: Value = serde_json::from_slice(&b64url_decode(protected_b64))
        .map_err(|err| (400, "malformed", format!("解析 protected 失败: {err}")))?;
    if protected["alg"].as_str() != Some("ES256") {
        return Err((400, "badSignatureAlgorithm", "仅支持 ES256".to_string()));
    }
    let expected_url = format!("{}{}", state.base_url, req.path);
    if protected["url"].as_str() != Some(expected_url.as_str()) {
        return Err((
            400,
            "malformed",
            format!("JWS url 不匹配: {:?}", protected["url"]),
        ));
    }
    let nonce = protected["nonce"]
        .as_str()
        .ok_or_else(|| (400, "malformed", "JWS 缺少 nonce".to_string()))?
        .to_string();
    if !state.nonces.remove(&nonce) {
        return Err((400, "badNonce", "nonce 无效或已使用".to_string()));
    }
    state.used_nonces.insert(nonce);

    let public_key = if let Some(jwk) = protected.get("jwk") {
        if require_kid {
            return Err((400, "malformed", "该端点必须使用 kid".to_string()));
        }
        jwk_to_public_key(jwk)?.0
    } else {
        if protected["kid"].as_str() != Some(state.account_kid.as_str()) {
            return Err((400, "accountDoesNotExist", "未知账户 kid".to_string()));
        }
        state
            .account_public_key
            .clone()
            .ok_or_else(|| (400, "accountDoesNotExist", "账户尚未注册".to_string()))?
    };

    let signature = b64url_decode(signature_b64);
    if signature.len() != 64 {
        return Err((400, "malformed", "ES256 签名长度错误".to_string()));
    }
    let signing_input = format!("{protected_b64}.{payload_b64}");
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &public_key)
        .verify(signing_input.as_bytes(), &signature)
        .map_err(|_| (400, "malformed", "JWS 签名验证失败".to_string()))?;
    state.report.lock().unwrap().jws_verified += 1;

    let payload = if payload_b64.is_empty() {
        None
    } else {
        let bytes = b64url_decode(payload_b64);
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|err| (400, "malformed", format!("解析 payload 失败: {err}")))?;
        Some(value)
    };
    Ok((protected, payload))
}

// ---------------------------------------------------------------------------
// 测试用例
// ---------------------------------------------------------------------------

fn acme_config(base_url: &str, renew_before_days: u32) -> AcmeConfig {
    AcmeConfig::from_json_str(&format!(
        r#"{{
            "directory_url": "{base_url}/directory",
            "domains": ["pc.example.test"],
            "contact_email": "ops@example.test",
            "http_challenge_bind": "127.0.0.1:0",
            "renew_before_days": {renew_before_days},
            "poll_timeout_secs": 10,
            "poll_interval_ms": 20,
            "renewal_check_secs": 3600
        }}"#
    ))
    .expect("配置应有效")
}

#[tokio::test]
async fn issues_chain_reuses_valid_certificate_and_persists_account() {
    let responder = Arc::new(Http01Responder::start("127.0.0.1:0").await.unwrap());
    let challenge_addr = responder.local_addr();
    let mock = MockAcmeServer::start(challenge_addr, 60).await;
    let config = acme_config(&mock.base_url, 30);
    let dir = temp_dir("issue");

    let first = ensure_certificate_with_responder(&config, &dir, Arc::clone(&responder))
        .await
        .expect("首次签发应成功");
    assert!(first.issued);
    assert_eq!(first.domains, vec!["pc.example.test".to_string()]);
    assert!(first.days_remaining >= 59 && first.days_remaining <= 60);
    let cert_pem = std::fs::read_to_string(&first.cert_path).unwrap();
    let key_pem = std::fs::read_to_string(&first.key_path).unwrap();
    assert_eq!(
        cert_pem.matches("BEGIN CERTIFICATE").count(),
        2,
        "应返回叶证书+中间证书链"
    );
    assert!(key_pem.contains("BEGIN PRIVATE KEY"));
    assert!(first.key_path.ends_with("direct-key.pem"));
    assert!(first.cert_path.ends_with("direct-cert.pem"));
    // 签发结果可直接构造 rustls 服务端配置（证书链与私钥匹配）。
    {
        use rustls_pki_types::pem::PemObject;
        let certs: Vec<rustls_pki_types::CertificateDer<'static>> =
            rustls_pki_types::CertificateDer::pem_slice_iter(cert_pem.as_bytes())
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
        assert_eq!(certs.len(), 2);
        let key = rustls_pki_types::PrivateKeyDer::from_pem_slice(key_pem.as_bytes()).unwrap();
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("ACME 证书链与私钥应能构造 rustls 服务端配置");
        let _ = config;
    }
    let account_path = dir.join("acme-account.json");
    let account = std::fs::read_to_string(&account_path).unwrap();
    assert!(account.contains("BEGIN PRIVATE KEY"));
    assert!(account.contains(&mock.base_url));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let key_mode = std::fs::metadata(&first.key_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let account_mode = std::fs::metadata(&account_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(key_mode, 0o600);
        assert_eq!(account_mode, 0o600);
    }
    let report = mock.report();
    assert_eq!(report.last_error, None);
    assert_eq!(report.new_accounts, 1);
    assert_eq!(report.new_orders, 1);
    assert_eq!(report.challenge_validations, 1);
    assert_eq!(report.certs_issued, 1);
    assert!(
        report.jws_verified >= 6,
        "newAccount/newOrder/authz/challenge/order/finalize/cert 均应验证 JWS"
    );

    // 已有有效证书：直接复用，不与 CA 交互。
    let requests_before = report.requests.len();
    let second = ensure_certificate_with_responder(&config, &dir, Arc::clone(&responder))
        .await
        .expect("复用应成功");
    assert!(!second.issued);
    assert_eq!(second.not_after_unix, first.not_after_unix);
    let report_after = mock.report();
    assert_eq!(
        report_after.requests.len(),
        requests_before,
        "复用有效证书不应发起 ACME 请求"
    );
    assert_eq!(report_after.certs_issued, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renews_certificate_within_renew_window_and_reuses_account_key() {
    let responder = Arc::new(Http01Responder::start("127.0.0.1:0").await.unwrap());
    let challenge_addr = responder.local_addr();
    // 证书只有 10 天有效期，续期窗口 30 天 → 第二次 ensure 必须重新签发。
    let mock = MockAcmeServer::start(challenge_addr, 10).await;
    let config = acme_config(&mock.base_url, 30);
    let dir = temp_dir("renew");

    let first = ensure_certificate_with_responder(&config, &dir, Arc::clone(&responder))
        .await
        .expect("首次签发应成功");
    assert!(first.issued);
    assert!(first.days_remaining >= 9 && first.days_remaining <= 10);
    let key_before = std::fs::read_to_string(&first.key_path).unwrap();

    let renewed = ensure_certificate_with_responder(&config, &dir, Arc::clone(&responder))
        .await
        .expect("临近过期应重新签发");
    assert!(renewed.issued);
    assert!(renewed.days_remaining >= 9 && renewed.days_remaining <= 10);
    let key_after = std::fs::read_to_string(&renewed.key_path).unwrap();
    assert_ne!(key_before, key_after, "续期应生成新的证书私钥");
    let report = mock.report();
    assert_eq!(report.new_accounts, 1, "续期应复用已持久化账户密钥");
    assert_eq!(report.new_orders, 2);
    assert_eq!(report.challenge_validations, 2);
    assert_eq!(report.certs_issued, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn existing_corrupt_certificate_triggers_reissue() {
    let responder = Arc::new(Http01Responder::start("127.0.0.1:0").await.unwrap());
    let challenge_addr = responder.local_addr();
    let mock = MockAcmeServer::start(challenge_addr, 60).await;
    let config = acme_config(&mock.base_url, 30);
    let dir = temp_dir("corrupt");
    std::fs::write(dir.join("direct-cert.pem"), "not a cert").unwrap();
    std::fs::write(
        dir.join("direct-key.pem"),
        "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----\n",
    )
    .unwrap();
    let result = ensure_certificate_with_responder(&config, &dir, Arc::clone(&responder))
        .await
        .expect("损坏证书应触发重新签发");
    assert!(result.issued);
    let cert_pem = std::fs::read_to_string(&result.cert_path).unwrap();
    assert!(cert_pem.contains("BEGIN CERTIFICATE"));
    assert_eq!(mock.report().certs_issued, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_validate_prints_summary_without_secrets() {
    let dir = temp_dir("cli");
    let path = dir.join("acme.json");
    std::fs::write(
        &path,
        json!({
            "directory_url": "https://acme.example/directory",
            "domains": ["pc.example.test", "www.example.test"],
            "http_challenge_bind": "127.0.0.1:8080",
            "renew_before_days": 30
        })
        .to_string(),
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_mz-acme"))
        .args(["validate", "--config"])
        .arg(&path)
        .output()
        .expect("运行 mz-acme validate 失败");
    assert!(output.status.success(), "validate 应成功: {output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("domains=pc.example.test,www.example.test"));
    assert!(stdout.contains("challenge_bind=127.0.0.1:8080"));
    assert!(stdout.contains("renew_before_days=30"));
    assert!(!stdout.contains("PRIVATE KEY"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn certificate_not_after_parses_generated_certificate() {
    // 使用 rcgen 生成一张已知有效期的证书，校验 x509 解析与剩余天数计算。
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec!["pc.example.test".to_string()]).unwrap();
    params.not_before = OffsetDateTime::now_utc() - TimeDuration::days(1);
    params.not_after = OffsetDateTime::now_utc() + TimeDuration::days(45);
    let cert = params.self_signed(&key).unwrap();
    let not_after = mz_acme::certificate_not_after(&cert.pem()).unwrap();
    let days = mz_acme::days_remaining(not_after);
    assert!((44..=45).contains(&days), "days={days}");
    assert!(not_after > now_unix_secs());
}
