//! 局域网主控端：直连被控端网关，完成信令与 WebRTC 协商，并返回原始 `control` DataChannel。

use crate::signal_client::SignalClient;
use crate::webrtc_lan::{send_ping_and_wait_pong, LanOfferer};
use anyhow::{bail, Context, Result};
use mz_core::{
    ConnectFailedPayload, ConnectRequestPayload, ControllerInfo, HelloAckPayload, HelloPayload,
    PeerInfo, Platform, Role, SdpPayload, SessionEndPayload, SessionStartedPayload,
};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use uuid::Uuid;
use webrtc::data_channel::DataChannel;
use webrtc::peer_connection::RTCPeerConnectionState;

#[derive(Clone, Debug)]
pub struct ControllerReport {
    pub session_id: String,
    pub peer_name: String,
    pub data_channel_ok: bool,
}

/// 主控端连接参数。
#[derive(Clone, Debug)]
pub struct ControllerConfig {
    /// 被控端局域网信令地址，例如 `ws://192.168.1.10:8080/ws`。
    pub ws_url: String,
    pub device_id: String,
    pub password: String,
    pub controller_name: String,
    pub platform: Platform,
}

/// 已完成 offer / answer 的主控会话，持有原始 `control` DataChannel。
pub struct ControllerSession {
    pub session_id: String,
    pub peer_name: String,
    pub peer: PeerInfo,
    pub channel: Arc<dyn DataChannel>,
    offerer: LanOfferer,
    sig: Option<SignalClient>,
}

impl ControllerSession {
    /// 取出 PeerConnection 状态流，用于感知连接失败/关闭。
    pub fn take_connection_states(
        &mut self,
    ) -> Option<tokio::sync::mpsc::UnboundedReceiver<RTCPeerConnectionState>> {
        self.offerer.take_state_rx()
    }

    /// 发送 `session_end` 并关闭 PeerConnection 与信令连接。
    pub async fn close(mut self) {
        if let Some(mut sig) = self.sig.take() {
            let _ = sig
                .send(
                    "session_end",
                    &SessionEndPayload {
                        session_id: self.session_id.clone(),
                        reason: "controller_closed".to_string(),
                    },
                )
                .await;
            let _ = sig.close().await;
        }
        self.offerer.close().await;
    }
}

/// 连接局域网被控端并完成 WebRTC 协商，返回可用的 `control` DataChannel。
pub async fn connect_session(config: ControllerConfig) -> Result<ControllerSession> {
    let mut sig = SignalClient::connect(&config.ws_url).await?;

    let hello = HelloPayload {
        role: Role::Controller,
        device_id: None,
        name: config.controller_name.clone(),
        platform: config.platform,
        pubkey: "LAN-POC-CONTROLLER-PUBKEY".to_string(),
        capabilities: vec!["datachannel".to_string(), "lan-x11".to_string()],
        mode: Some("direct".to_string()),
    };
    sig.send("hello", &hello).await?;
    let ack_env = timeout(Duration::from_secs(5), sig.recv_type(&["hello_ack"]))
        .await
        .context("等待 hello_ack 超时")??;
    let _: HelloAckPayload = ack_env.payload_as()?;

    let controller = ControllerInfo {
        name: config.controller_name.clone(),
        platform: config.platform,
        pubkey: "LAN-POC-CONTROLLER-PUBKEY".to_string(),
        device_id: None,
    };
    sig.send(
        "connect_request",
        &ConnectRequestPayload {
            target_device_id: config.device_id.clone(),
            password: config.password.clone(),
            controller,
        },
    )
    .await?;

    let env = timeout(
        Duration::from_secs(20),
        sig.recv_type(&["session_started", "connect_failed"]),
    )
    .await
    .context("等待连接结果超时")??;
    if env.msg_type == "connect_failed" {
        let failed: ConnectFailedPayload = env.payload_as()?;
        bail!("连接失败: {}", failed.reason);
    }
    let started: SessionStartedPayload = env.payload_as()?;
    tracing::info!(
        session_id = %started.session_id,
        peer = %started.peer.name,
        "收到 session_started，开始 WebRTC 协商"
    );

    let mut offerer = LanOfferer::new().await?;
    let offer_sdp = offerer.create_offer().await?;
    sig.send(
        "offer",
        &SdpPayload {
            session_id: started.session_id.clone(),
            sdp: offer_sdp,
            fingerprint_sig: "lan-poc-unsigned".to_string(),
        },
    )
    .await?;

    let answer_env = timeout(Duration::from_secs(20), sig.recv_type(&["answer"]))
        .await
        .context("等待 answer 超时")??;
    let answer: SdpPayload = answer_env.payload_as()?;
    if answer.session_id != started.session_id {
        bail!("answer 的 session_id 不匹配");
    }
    offerer.accept_answer(&answer.sdp).await?;

    let channel = offerer.control();
    Ok(ControllerSession {
        session_id: started.session_id,
        peer_name: started.peer.name.clone(),
        peer: started.peer,
        channel,
        offerer,
        sig: Some(sig),
    })
}

/// 通过局域网地址连接被控端并验证 WebRTC DataChannel `ping/pong`（PoC 入口）。
pub async fn connect_lan(
    ws_url: &str,
    device_id: &str,
    password: &str,
    controller_name: &str,
) -> Result<ControllerReport> {
    let session = connect_session(ControllerConfig {
        ws_url: ws_url.to_string(),
        device_id: device_id.to_string(),
        password: password.to_string(),
        controller_name: controller_name.to_string(),
        platform: Platform::Android,
    })
    .await?;

    let nonce = Uuid::new_v4().to_string();
    send_ping_and_wait_pong(session.channel.clone(), &nonce, Duration::from_secs(20)).await?;
    tracing::info!(%nonce, "局域网 WebRTC DataChannel 已连通");
    let report = ControllerReport {
        session_id: session.session_id.clone(),
        peer_name: session.peer_name.clone(),
        data_channel_ok: true,
    };
    session.close().await;
    Ok(report)
}
