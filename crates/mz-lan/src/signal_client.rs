//! 轻量信令 WebSocket 客户端（局域网 PoC 与集成测试使用）。

use anyhow::{anyhow, bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use mz_core::{Envelope, ErrorPayload};
use serde::Serialize;
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct SignalClient {
    stream: WsStream,
}

impl SignalClient {
    pub async fn connect(url: &str) -> Result<Self> {
        let (stream, _) = tokio_tungstenite::connect_async(url)
            .await
            .with_context(|| format!("连接信令地址失败: {url}"))?;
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
