//! 轻量信令 WebSocket 客户端（支持明文 `ws://` 与直连 `wss://` + 证书指纹固定校验）。

use anyhow::{anyhow, bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use mz_core::resolver::{
    connect_tcp_happy_eyeballs, DualStackResolver, HappyEyeballsConfig, ResolverSettings,
};
use mz_core::{Envelope, ErrorPayload};
use serde::Serialize;
use std::net::{IpAddr, SocketAddr};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use uuid::Uuid;

trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

type WsStream = WebSocketStream<Box<dyn AsyncStream>>;

pub struct SignalClient {
    stream: WsStream,
}

impl SignalClient {
    /// 连接 `ws://` 地址（明文局域网 PoC）。`wss://` 请使用 [`connect_pinned`](Self::connect_pinned)。
    pub async fn connect(url: &str) -> Result<Self> {
        Self::connect_inner(url, None, ResolverSettings::default()).await
    }

    /// 连接 `wss://` 地址，并固定校验证书 SHA-256 指纹（与服务端持久化证书一致）。
    pub async fn connect_pinned(url: &str, fingerprint: &str) -> Result<Self> {
        Self::connect_inner(url, Some(fingerprint), ResolverSettings::default()).await
    }

    /// 使用自定义双栈解析设置连接（例如启用 DoH、调整 DNS 超时/TTL 缓存）。
    pub async fn connect_with_settings(
        url: &str,
        fingerprint: Option<&str>,
        resolver_settings: ResolverSettings,
    ) -> Result<Self> {
        Self::connect_inner(url, fingerprint, resolver_settings).await
    }

    async fn connect_inner(
        url: &str,
        fingerprint: Option<&str>,
        resolver_settings: ResolverSettings,
    ) -> Result<Self> {
        let (tls, host, port) = parse_ws_url(url)?;
        let resolver = match DualStackResolver::with_settings(resolver_settings) {
            Ok(resolver) => Some(resolver),
            Err(err) => {
                tracing::warn!(%err, "初始化 hickory DNS 解析器失败，回退系统解析");
                None
            }
        };
        let mut connected: Option<TcpStream> = None;
        let mut last_error: Option<anyhow::Error> = None;
        let attempts = if resolver.is_some() { 2 } else { 1 };
        for attempt in 0..attempts {
            let addrs: Vec<SocketAddr> = if let Some(resolver) = &resolver {
                match resolver.resolve(&host, attempt > 0).await {
                    Ok(resolved) => {
                        tracing::debug!(
                            host = %resolved.host,
                            ipv4 = ?resolved.ipv4,
                            ipv6 = ?resolved.ipv6,
                            "信令主机 DNS 解析完成"
                        );
                        resolved.socket_addrs(port)
                    }
                    Err(err) => {
                        last_error = Some(err);
                        if attempt == 0 {
                            tracing::warn!(%host, "DNS 解析失败，强制刷新缓存后重试");
                            continue;
                        }
                        break;
                    }
                }
            } else {
                match tokio::net::lookup_host((host.as_str(), port)).await {
                    Ok(addrs) => addrs.collect(),
                    Err(err) => {
                        last_error = Some(anyhow!("系统 DNS 解析失败: {err}"));
                        break;
                    }
                }
            };
            if addrs.is_empty() {
                last_error = Some(anyhow!("信令主机没有可用地址: {host}"));
                if attempt == 0 {
                    continue;
                }
                break;
            }
            match connect_tcp_happy_eyeballs(addrs, HappyEyeballsConfig::default()).await {
                Ok(stream) => {
                    connected = Some(stream);
                    break;
                }
                Err(err) => {
                    if attempt == 0 {
                        tracing::warn!(
                            %host,
                            %port,
                            err = %format!("{err:#}"),
                            "信令 TCP 连接失败，强制刷新 DNS 后重试"
                        );
                    }
                    last_error = Some(err);
                }
            }
        }
        let tcp = connected.ok_or_else(|| {
            let detail = last_error
                .map(|err| format!(": {err:#}"))
                .unwrap_or_default();
            anyhow!("连接信令服务器失败: {host}:{port}{detail}")
        })?;
        let addr = tcp
            .peer_addr()
            .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], port)));

        let io: Box<dyn AsyncStream> = if tls {
            let fingerprint = fingerprint.ok_or_else(|| {
                anyhow!("wss:// 地址必须提供证书指纹（TOFU 固定校验）: {url}")
            })?;
            let config = crate::tls::pinned_client_config(fingerprint)?;
            let connector = tokio_rustls::TlsConnector::from(config);
            let server_name = server_name_for(&host)?;
            let tls_stream = connector
                .connect(server_name, tcp)
                .await
                .with_context(|| format!("TLS 握手或证书指纹校验失败: {host}:{port}"))?;
            Box::new(tls_stream)
        } else {
            Box::new(tcp)
        };
        // TLS 已由上面的 TlsStream 承载，WebSocket 握手请求使用 ws:// 形式。
        let request_url = if tls {
            url.replacen("wss://", "ws://", 1)
        } else {
            url.to_string()
        };
        tracing::debug!(%addr, tls, %request_url, "信令 TCP/TLS 已连接，开始 WebSocket 握手");
        let (stream, _) = tokio_tungstenite::client_async(request_url, io)
            .await
            .with_context(|| format!("WebSocket 握手失败: {url}"))?;
        Ok(Self { stream })
    }

    pub async fn send<T: Serialize>(&mut self, msg_type: &str, payload: &T) -> Result<()> {
        let env = Envelope::new(
            msg_type,
            Uuid::new_v4().to_string(),
            mz_signaling::now_ms(),
            payload,
        )?;
        let text = serde_json::to_string(&env)?;
        self.stream
            .send(tokio_tungstenite::tungstenite::Message::text(text))
            .await
            .context("发送信令消息失败")?;
        Ok(())
    }

    pub async fn recv(&mut self) -> Result<Envelope> {
        loop {
            let message = self
                .stream
                .next()
                .await
                .ok_or_else(|| anyhow!("信令连接已关闭"))?
                .context("读取信令消息失败")?;
            match message {
                tokio_tungstenite::tungstenite::Message::Text(text) => {
                    return Ok(Envelope::parse(text.as_str())?);
                }
                tokio_tungstenite::tungstenite::Message::Close(frame) => {
                    bail!("信令连接被对端关闭: {frame:?}");
                }
                // Ping/Pong 由底层自动处理。
                _ => {}
            }
        }
    }

    /// 读取直到收到 `expected` 中的任一消息类型；收到 `error` 时直接返回错误。
    pub async fn recv_type(&mut self, expected: &[&str]) -> Result<Envelope> {
        loop {
            let env = self.recv().await?;
            if expected.contains(&env.msg_type.as_str()) {
                return Ok(env);
            }
            if env.msg_type == "error" {
                let err: ErrorPayload = env.payload_as().unwrap_or(ErrorPayload {
                    code: "unknown".to_string(),
                    message: "invalid error payload".to_string(),
                    ref_id: None,
                });
                bail!("信令错误 {}: {}", err.code, err.message);
            }
            tracing::debug!(
                msg_type = %env.msg_type,
                "忽略无关信令消息（等待 {:?}）",
                expected
            );
        }
    }

    pub async fn close(mut self) {
        let _ = self.stream.close(None).await;
    }
}

fn parse_ws_url(url: &str) -> Result<(bool, String, u16)> {
    let (tls, rest) = if let Some(rest) = url.strip_prefix("ws://") {
        (false, rest)
    } else if let Some(rest) = url.strip_prefix("wss://") {
        (true, rest)
    } else {
        bail!("不支持的地址（需要 ws:// 或 wss://）: {url}");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        bail!("信令地址缺少主机: {url}");
    }
    let default_port = if tls { 443 } else { 80 };
    if let Some(after_bracket) = authority.strip_prefix('[') {
        let end = after_bracket
            .find(']')
            .ok_or_else(|| anyhow!("IPv6 地址缺少 ']': {url}"))?;
        let host = after_bracket[..end].to_string();
        let tail = &after_bracket[end + 1..];
        let port = if let Some(port) = tail.strip_prefix(':') {
            port.parse().with_context(|| format!("非法端口: {url}"))?
        } else if tail.is_empty() {
            default_port
        } else {
            bail!("非法信令地址: {url}");
        };
        Ok((tls, host, port))
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        if host.is_empty() || host.contains(':') {
            bail!("非法主机端口（IPv6 请加方括号）: {url}");
        }
        let port = port.parse().with_context(|| format!("非法端口: {url}"))?;
        Ok((tls, host.to_string(), port))
    } else {
        Ok((tls, authority.to_string(), default_port))
    }
}

fn server_name_for(host: &str) -> Result<rustls::pki_types::ServerName<'static>> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        Ok(rustls::pki_types::ServerName::IpAddress(ip.into()))
    } else {
        rustls::pki_types::ServerName::try_from(host.to_string())
            .map_err(|err| anyhow!("非法主机名 {host}: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ws_and_wss_urls() {
        assert_eq!(
            parse_ws_url("ws://192.168.1.10:8080/ws").unwrap(),
            (false, "192.168.1.10".to_string(), 8080)
        );
        assert_eq!(
            parse_ws_url("wss://desktop.example.test:8443/ws").unwrap(),
            (true, "desktop.example.test".to_string(), 8443)
        );
        assert_eq!(
            parse_ws_url("wss://[2001:db8::1]:8443/ws").unwrap(),
            (true, "2001:db8::1".to_string(), 8443)
        );
        assert_eq!(
            parse_ws_url("wss://desktop.example.test/ws").unwrap(),
            (true, "desktop.example.test".to_string(), 443)
        );
        assert!(parse_ws_url("http://example.com").is_err());
    }
}
