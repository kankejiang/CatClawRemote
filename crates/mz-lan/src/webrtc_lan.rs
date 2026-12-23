//! 纯局域网 WebRTC 连接封装：无 ICE 服务器，仅使用 host candidate + DataChannel。
//!
//! 采用非 trickle ICE：SDP 中直接携带收集完成的 host candidate，通过局域网信令交换
//! `offer` / `answer` 即可完成 DTLS 握手并打开 `control` DataChannel。

use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::timeout;
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceGatheringState, RTCPeerConnectionState, RTCSessionDescription,
};
use webrtc::runtime::default_runtime;

#[derive(Clone)]
struct LanHandler {
    gather_tx: mpsc::UnboundedSender<RTCIceGatheringState>,
    data_channel_tx: Option<mpsc::UnboundedSender<Arc<dyn DataChannel>>>,
}

#[async_trait]
impl PeerConnectionEventHandler for LanHandler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        let _ = self.gather_tx.send(state);
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        tracing::debug!(?state, "WebRTC 连接状态变化");
    }

    async fn on_data_channel(&self, dc: Arc<dyn DataChannel>) {
        if let Some(tx) = &self.data_channel_tx {
            let _ = tx.send(dc);
        }
    }
}

struct BuiltPeer {
    pc: Arc<dyn PeerConnection>,
    gather_rx: mpsc::UnboundedReceiver<RTCIceGatheringState>,
    data_channel_rx: Option<mpsc::UnboundedReceiver<Arc<dyn DataChannel>>>,
}

async fn build_lan_peer(want_incoming_channel: bool) -> Result<BuiltPeer> {
    let runtime = default_runtime().ok_or_else(|| anyhow!("WebRTC 运行时不可用"))?;
    let (gather_tx, gather_rx) = mpsc::unbounded_channel();
    let (data_channel_tx, data_channel_rx) = if want_incoming_channel {
        let (tx, rx) = mpsc::unbounded_channel();
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };

    let handler = Arc::new(LanHandler {
        gather_tx,
        data_channel_tx,
    });
    let config = RTCConfigurationBuilder::new()
        .with_ice_servers(vec![])
        .build();

    let pc = PeerConnectionBuilder::<String>::new()
        .with_configuration(config)
        .with_handler(handler)
        .with_runtime(runtime)
        .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
        .build()
        .await
        .context("创建 WebRTC PeerConnection 失败")?;

    Ok(BuiltPeer {
        pc: Arc::new(pc),
        gather_rx,
        data_channel_rx,
    })
}

async fn wait_gathering_complete(
    gather_rx: &mut mpsc::UnboundedReceiver<RTCIceGatheringState>,
    limit: Duration,
) -> Result<()> {
    let wait = async {
        while let Some(state) = gather_rx.recv().await {
            if state == RTCIceGatheringState::Complete {
                return;
            }
        }
    };
    timeout(limit, wait)
        .await
        .map_err(|_| anyhow!("等待 ICE candidate 收集超时"))
}

fn log_candidates(side: &str, description: &RTCSessionDescription) {
    let candidates: Vec<&str> = description
        .sdp
        .lines()
        .filter(|line| line.starts_with("a=candidate:"))
        .collect();
    tracing::info!(
        side,
        count = candidates.len(),
        "ICE host candidate 收集完成"
    );
    for candidate in candidates {
        tracing::debug!(side, %candidate, "ICE candidate");
    }
}

fn encode_sdp(description: &RTCSessionDescription) -> Result<String> {
    serde_json::to_string(description).context("序列化 SDP 失败")
}

fn decode_sdp(sdp: &str) -> Result<RTCSessionDescription> {
    serde_json::from_str(sdp).context("解析 SDP 失败")
}

/// 被控端（answerer）：接收 offer、生成 answer，并等待主控端在 DataChannel 上发来 ping。
pub struct LanAnswerer {
    pc: Arc<dyn PeerConnection>,
    gather_rx: mpsc::UnboundedReceiver<RTCIceGatheringState>,
    data_channel_rx: mpsc::UnboundedReceiver<Arc<dyn DataChannel>>,
}

impl LanAnswerer {
    pub async fn new() -> Result<Self> {
        let built = build_lan_peer(true).await?;
        Ok(Self {
            pc: built.pc,
            gather_rx: built.gather_rx,
            data_channel_rx: built
                .data_channel_rx
                .ok_or_else(|| anyhow!("缺少 DataChannel 接收通道"))?,
        })
    }

    /// 设置远端 offer，生成并收集 answer SDP（包含 host candidate）。
    pub async fn accept_offer(&mut self, offer_sdp: &str) -> Result<String> {
        let offer = decode_sdp(offer_sdp)?;
        self.pc
            .set_remote_description(offer)
            .await
            .context("设置远端 offer 失败")?;
        let answer = self
            .pc
            .create_answer(None)
            .await
            .context("创建 answer 失败")?;
        self.pc
            .set_local_description(answer)
            .await
            .context("设置本地 answer 失败")?;
        wait_gathering_complete(&mut self.gather_rx, Duration::from_secs(5)).await?;
        let local = self
            .pc
            .local_description()
            .await
            .ok_or_else(|| anyhow!("没有本地 answer 描述"))?;
        log_candidates("host", &local);
        encode_sdp(&local)
    }

    /// 等待主控端打开 `control` DataChannel 并发来 `ping:<nonce>`，回复 `pong:<nonce>`。
    ///
    /// 返回收到的 nonce。发送后短暂等待，确保回包在连接关闭前发出。
    pub async fn wait_ping_and_reply(&mut self, limit: Duration) -> Result<String> {
        let dc = timeout(limit, self.data_channel_rx.recv())
            .await
            .map_err(|_| anyhow!("等待主控端 DataChannel 超时"))?
            .ok_or_else(|| anyhow!("DataChannel 通道已关闭"))?;

        let nonce = timeout(limit, async {
            loop {
                match dc.poll().await {
                    Some(DataChannelEvent::OnOpen) => {
                        tracing::info!("被控端 DataChannel 已打开");
                    }
                    Some(DataChannelEvent::OnMessage(message)) => {
                        let text = String::from_utf8_lossy(&message.data).to_string();
                        if let Some(nonce) = text.strip_prefix("ping:") {
                            dc.send_text(&format!("pong:{nonce}"))
                                .await
                                .context("发送 pong 失败")?;
                            return Ok::<String, anyhow::Error>(nonce.to_string());
                        }
                    }
                    Some(DataChannelEvent::OnClose) | None => {
                        bail!("DataChannel 在收到 ping 前关闭");
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| anyhow!("等待 ping 超时"))??;

        // 让 pong 有时间经 DTLS/SCTP 发出后再关闭 PeerConnection。
        tokio::time::sleep(Duration::from_millis(300)).await;
        Ok(nonce)
    }

    pub async fn close(&self) {
        let _ = self.pc.close().await;
    }
}

/// 主控端（offerer）：创建 `control` DataChannel、生成 offer，收到 answer 后发送 ping。
pub struct LanOfferer {
    pc: Arc<dyn PeerConnection>,
    gather_rx: mpsc::UnboundedReceiver<RTCIceGatheringState>,
    control: Arc<dyn DataChannel>,
}

impl LanOfferer {
    pub async fn new() -> Result<Self> {
        let built = build_lan_peer(false).await?;
        let control = built
            .pc
            .create_data_channel("control", None)
            .await
            .context("创建 control DataChannel 失败")?;
        Ok(Self {
            pc: built.pc,
            gather_rx: built.gather_rx,
            control,
        })
    }

    /// 创建 offer 并等待 host candidate 收集完成，返回 SDP JSON。
    pub async fn create_offer(&mut self) -> Result<String> {
        let offer = self
            .pc
            .create_offer(None)
            .await
            .context("创建 offer 失败")?;
        self.pc
            .set_local_description(offer)
            .await
            .context("设置本地 offer 失败")?;
        wait_gathering_complete(&mut self.gather_rx, Duration::from_secs(5)).await?;
        let local = self
            .pc
            .local_description()
            .await
            .ok_or_else(|| anyhow!("没有本地 offer 描述"))?;
        log_candidates("controller", &local);
        encode_sdp(&local)
    }

    pub async fn accept_answer(&self, answer_sdp: &str) -> Result<()> {
        let answer = decode_sdp(answer_sdp)?;
        self.pc
            .set_remote_description(answer)
            .await
            .context("设置远端 answer 失败")
    }

    /// 等待 DataChannel 打开，发送 `ping:<nonce>` 并等待 `pong:<nonce>`。
    pub async fn ping_and_wait_pong(&self, nonce: &str, limit: Duration) -> Result<()> {
        let dc = self.control.clone();
        let expected = format!("pong:{nonce}");
        let ping = format!("ping:{nonce}");
        let exchange = async move {
            loop {
                match dc.poll().await {
                    Some(DataChannelEvent::OnOpen) => {
                        tracing::info!("主控端 DataChannel 已打开，发送 ping");
                        dc.send_text(&ping).await.context("发送 ping 失败")?;
                    }
                    Some(DataChannelEvent::OnMessage(message)) => {
                        let text = String::from_utf8_lossy(&message.data).to_string();
                        if text == expected {
                            return Ok::<(), anyhow::Error>(());
                        }
                        tracing::debug!(%text, "收到未知 DataChannel 消息");
                    }
                    Some(DataChannelEvent::OnClose) | None => {
                        bail!("DataChannel 在收到 pong 前关闭");
                    }
                    _ => {}
                }
            }
        };
        timeout(limit, exchange)
            .await
            .map_err(|_| anyhow!("等待 pong 超时（局域网 WebRTC 未连通）"))??;
        Ok(())
    }

    pub async fn close(&self) {
        let _ = self.pc.close().await;
    }
}
