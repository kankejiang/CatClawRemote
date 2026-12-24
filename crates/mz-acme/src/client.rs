//! ACME v2（RFC 8555）客户端：账户注册、订单、HTTP-01 授权、最终化与证书下载。

use crate::config::AcmeConfig;
use crate::http01::Http01Responder;
use crate::jws::{b64url_encode, AccountKey};
use anyhow::{anyhow, bail, Context, Result};
use reqwest::header::{HeaderMap, ACCEPT, CONTENT_TYPE};
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::debug;

const CONTENT_TYPE_JOSE: &str = "application/jose+json";
const CONTENT_TYPE_PEM_CHAIN: &str = "application/pem-certificate-chain";

/// 签发得到的证书与对应私钥（私钥仅在内存/本地文件中，不写入日志）。
#[derive(Clone)]
pub struct IssuedCertificate {
    pub cert_pem: String,
    pub key_pem: String,
    pub domains: Vec<String>,
    pub not_after_unix: i64,
}

impl std::fmt::Debug for IssuedCertificate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedCertificate")
            .field("domains", &self.domains)
            .field("not_after_unix", &self.not_after_unix)
            .field("key_pem", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize)]
struct AcmeDirectory {
    #[serde(rename = "newNonce")]
    new_nonce: String,
    #[serde(rename = "newAccount")]
    new_account: String,
    #[serde(rename = "newOrder")]
    new_order: String,
}

#[derive(Debug, Clone, Deserialize)]
struct OrderResponse {
    status: String,
    #[serde(default)]
    authorizations: Vec<String>,
    finalize: String,
    #[serde(default)]
    certificate: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct AuthorizationResponse {
    status: String,
    #[serde(default)]
    challenges: Vec<ChallengeResponse>,
}

#[derive(Debug, Clone, Deserialize)]
struct ChallengeResponse {
    #[serde(rename = "type")]
    kind: String,
    url: String,
    token: String,
}

#[derive(Debug, Deserialize)]
struct AcmeProblem {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    detail: String,
}

struct AcmeResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl AcmeResponse {
    fn header(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .find(|(key, _)| key.as_str().eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.to_str().ok())
            .map(str::to_string)
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    fn json<T: DeserializeOwned>(&self, context: &str) -> Result<T> {
        serde_json::from_slice(&self.body)
            .with_context(|| format!("{context}（HTTP {}）", self.status.as_u16()))
    }
}

/// 构建 ACME HTTP 客户端（rustls + ring provider + 系统信任库）。
pub fn build_http_client() -> Result<reqwest::Client> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .user_agent(format!("mz-acme/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .context("构建 ACME HTTP 客户端失败")
}

/// ACME 客户端（一个实例对应一个账户密钥与一组域名）。
pub struct AcmeClient {
    config: AcmeConfig,
    http: reqwest::Client,
    responder: Arc<Http01Responder>,
    key: AccountKey,
    account_url: Option<String>,
    nonces: Vec<String>,
    directory: Option<AcmeDirectory>,
}

impl AcmeClient {
    pub fn new(
        config: AcmeConfig,
        key: AccountKey,
        responder: Arc<Http01Responder>,
        account_url: Option<String>,
    ) -> Result<Self> {
        let config = config.validated()?;
        let http = build_http_client()?;
        Ok(Self {
            config,
            http,
            responder,
            key,
            account_url,
            nonces: Vec::new(),
            directory: None,
        })
    }

    /// 当前账户 URL（可能为 `None`，表示尚未注册或未持久化）。
    pub fn account_url(&self) -> Option<&str> {
        self.account_url.as_deref()
    }

    /// 确保账户已注册并返回账户 URL（kid）。
    pub async fn ensure_account(&mut self) -> Result<String> {
        let directory = self.ensure_directory().await?;
        if let Some(url) = &self.account_url {
            return Ok(url.clone());
        }
        let mut payload = json!({"termsOfServiceAgreed": true});
        if let Some(email) = &self.config.contact_email {
            payload["contact"] = json!([format!("mailto:{email}")]);
        }
        let response = self
            .post_jws(&directory.new_account, Some(&payload), "application/json")
            .await
            .context("ACME 注册账户失败")?;
        if response.status != StatusCode::CREATED && response.status != StatusCode::OK {
            bail!("ACME 注册账户返回非预期状态: {}", response.status);
        }
        let location = response
            .header("location")
            .ok_or_else(|| anyhow!("ACME 注册账户响应缺少 Location"))?;
        debug!(account = %location, "ACME 账户已就绪");
        self.account_url = Some(location.clone());
        Ok(location)
    }

    /// 执行完整签发流程：newOrder → HTTP-01 授权 → finalize → 下载证书。
    pub async fn obtain_certificate(&mut self) -> Result<IssuedCertificate> {
        let directory = self.ensure_directory().await?;
        let _account = self.ensure_account().await?;

        let identifiers: Vec<Value> = self
            .config
            .domains
            .iter()
            .map(|domain| json!({"type": "dns", "value": domain}))
            .collect();
        let response = self
            .post_jws(
                &directory.new_order,
                Some(&json!({"identifiers": identifiers})),
                "application/json",
            )
            .await
            .context("ACME 创建订单失败")?;
        if response.status != StatusCode::CREATED {
            bail!("ACME newOrder 返回非预期状态: {}", response.status);
        }
        let order_url = response
            .header("location")
            .ok_or_else(|| anyhow!("ACME newOrder 响应缺少 Location"))?;
        let order: OrderResponse = response.json("解析 ACME 订单失败")?;
        if order.authorizations.is_empty() {
            bail!("ACME 订单缺少授权 URL");
        }
        if order.finalize.trim().is_empty() {
            bail!("ACME 订单缺少 finalize URL");
        }

        for auth_url in &order.authorizations {
            self.solve_authorization(auth_url)
                .await
                .with_context(|| format!("ACME 域名授权失败: {auth_url}"))?;
        }

        // 授权完成后订单进入 ready（若已 valid 说明存在未匹配私钥的已完成订单，不能复用）。
        let ready = self.wait_order(&order_url, &["ready"]).await?;
        if ready.status != "ready" {
            bail!("ACME 订单状态不是 ready: {}", ready.status);
        }

        // 生成证书私钥与 CSR（SAN 包含所有域名）。
        let cert_key = rcgen::KeyPair::generate().context("生成 TLS 证书私钥失败")?;
        let params = rcgen::CertificateParams::new(self.config.domains.clone())
            .context("构造证书 CSR 参数失败")?;
        let csr = params
            .serialize_request(&cert_key)
            .context("生成 CSR 失败")?;
        let csr_b64 = b64url_encode(csr.der().as_ref());
        let response = self
            .post_jws(
                &ready.finalize,
                Some(&json!({"csr": csr_b64})),
                "application/json",
            )
            .await
            .context("ACME 提交 CSR（finalize）失败")?;
        let mut finalized: OrderResponse = response.json("解析 ACME finalize 响应失败")?;
        if finalized.status != "valid" {
            finalized = self.wait_order(&order_url, &["valid"]).await?;
        }
        let certificate_url = finalized
            .certificate
            .ok_or_else(|| anyhow!("ACME 订单 valid 但缺少 certificate URL"))?;
        let cert_response = self
            .post_jws(&certificate_url, None, CONTENT_TYPE_PEM_CHAIN)
            .await
            .context("下载 ACME 证书失败")?;
        let cert_pem = cert_response.text();
        if !cert_pem.contains("BEGIN CERTIFICATE") {
            bail!("ACME 返回的证书不是有效 PEM");
        }
        let not_after_unix = crate::manager::certificate_not_after(&cert_pem)
            .context("解析 ACME 返回的证书有效期失败")?;
        let key_pem = cert_key.serialize_pem();
        Ok(IssuedCertificate {
            cert_pem,
            key_pem,
            domains: self.config.domains.clone(),
            not_after_unix,
        })
    }

    async fn ensure_directory(&mut self) -> Result<AcmeDirectory> {
        if let Some(directory) = &self.directory {
            return Ok(directory.clone());
        }
        let response = self
            .http
            .get(&self.config.directory_url)
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(|err| anyhow!("获取 ACME 目录失败: {}", err.without_url()))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|err| anyhow!("读取 ACME 目录响应失败: {}", err.without_url()))?;
        if !status.is_success() {
            bail!("获取 ACME 目录失败（HTTP {}）", status.as_u16());
        }
        let directory: AcmeDirectory =
            serde_json::from_slice(&body).context("解析 ACME 目录响应失败")?;
        if directory.new_nonce.trim().is_empty()
            || directory.new_account.trim().is_empty()
            || directory.new_order.trim().is_empty()
        {
            bail!("ACME 目录缺少必要端点");
        }
        self.directory = Some(directory.clone());
        Ok(directory)
    }

    async fn take_nonce(&mut self) -> Result<String> {
        if let Some(nonce) = self.nonces.pop() {
            return Ok(nonce);
        }
        let directory = self.ensure_directory().await?;
        let response = self
            .http
            .head(&directory.new_nonce)
            .send()
            .await
            .map_err(|err| anyhow!("获取 ACME nonce 失败: {}", err.without_url()))?;
        if !response.status().is_success() {
            bail!(
                "获取 ACME nonce 失败（HTTP {}）",
                response.status().as_u16()
            );
        }
        let nonce = response
            .headers()
            .get("replay-nonce")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| anyhow!("ACME nonce 响应缺少 Replay-Nonce"))?;
        Ok(nonce.to_string())
    }

    async fn post_jws(
        &mut self,
        url: &str,
        payload: Option<&Value>,
        accept: &str,
    ) -> Result<AcmeResponse> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let nonce = self.take_nonce().await?;
            let mut protected = json!({
                "alg": "ES256",
                "nonce": nonce,
                "url": url,
            });
            match &self.account_url {
                Some(kid) => protected["kid"] = json!(kid),
                None => protected["jwk"] = self.key.jwk_value(),
            }
            let body = self.key.sign_jws(&protected, payload)?;
            let response = self
                .http
                .post(url)
                .header(CONTENT_TYPE, CONTENT_TYPE_JOSE)
                .header(ACCEPT, accept)
                .body(body)
                .send()
                .await
                .map_err(|err| anyhow!("ACME 请求失败: {}", err.without_url()))?;
            let status = response.status();
            let headers = response.headers().clone();
            if let Some(nonce) = headers
                .get("replay-nonce")
                .and_then(|value| value.to_str().ok())
            {
                self.nonces.push(nonce.to_string());
            }
            let body = response
                .bytes()
                .await
                .map_err(|err| anyhow!("读取 ACME 响应失败: {}", err.without_url()))?
                .to_vec();
            if status.is_success() {
                return Ok(AcmeResponse {
                    status,
                    headers,
                    body,
                });
            }
            let problem: Option<AcmeProblem> = serde_json::from_slice(&body).ok();
            let kind = problem.as_ref().map(|p| p.kind.as_str()).unwrap_or("");
            if kind.ends_with(":badNonce") && attempt < 3 {
                debug!("ACME 返回 badNonce，刷新 nonce 后重试");
                continue;
            }
            let detail = problem
                .map(|p| format!("{} ({})", p.detail, p.kind))
                .unwrap_or_else(|| body.iter().take(200).map(|b| *b as char).collect());
            bail!("ACME 请求失败（HTTP {}）: {detail}", status.as_u16());
        }
    }

    async fn solve_authorization(&mut self, auth_url: &str) -> Result<()> {
        let response = self.post_jws(auth_url, None, "application/json").await?;
        let auth: AuthorizationResponse = response.json("解析 ACME 授权失败")?;
        if auth.status == "valid" {
            return Ok(());
        }
        if auth.status == "invalid" {
            bail!("ACME 授权状态为 invalid");
        }
        let challenge = auth
            .challenges
            .iter()
            .find(|challenge| challenge.kind == "http-01")
            .ok_or_else(|| anyhow!("ACME 授权中没有 http-01 质询"))?;
        let token = challenge.token.clone();
        if token.is_empty()
            || token
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        {
            bail!("ACME http-01 token 非法");
        }
        let challenge_url = challenge.url.clone();
        let key_authorization = format!("{token}.{}", self.key.thumbprint());
        self.responder.add_token(&token, &key_authorization);

        let outcome = async {
            let _ = self
                .post_jws(&challenge_url, Some(&json!({})), "application/json")
                .await
                .context("触发 ACME http-01 质询失败")?;
            let deadline = Instant::now() + Duration::from_secs(self.config.poll_timeout_secs);
            loop {
                let response = self.post_jws(auth_url, None, "application/json").await?;
                let state: AuthorizationResponse = response.json("解析 ACME 授权状态失败")?;
                match state.status.as_str() {
                    "valid" => return Ok(()),
                    "invalid" | "revoked" | "deactivated" | "expired" => {
                        bail!("ACME HTTP-01 质询失败: {}", state.status);
                    }
                    _ => {}
                }
                if Instant::now() >= deadline {
                    bail!("等待 ACME 授权超时（当前 {}）", state.status);
                }
                tokio::time::sleep(Duration::from_millis(self.config.poll_interval_ms)).await;
            }
        }
        .await;
        self.responder.remove_token(&token);
        outcome
    }

    async fn wait_order(
        &mut self,
        order_url: &str,
        accept_statuses: &[&str],
    ) -> Result<OrderResponse> {
        let deadline = Instant::now() + Duration::from_secs(self.config.poll_timeout_secs);
        loop {
            let response = self.post_jws(order_url, None, "application/json").await?;
            let order: OrderResponse = response.json("解析 ACME 订单状态失败")?;
            if accept_statuses.contains(&order.status.as_str()) {
                return Ok(order);
            }
            if matches!(
                order.status.as_str(),
                "invalid" | "deactivated" | "expired" | "revoked"
            ) {
                bail!("ACME 订单状态异常: {}", order.status);
            }
            if Instant::now() >= deadline {
                bail!("等待 ACME 订单状态超时（当前 {}）", order.status);
            }
            tokio::time::sleep(Duration::from_millis(self.config.poll_interval_ms)).await;
        }
    }
}

pub(crate) fn now_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}
