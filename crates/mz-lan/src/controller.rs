//! 局域网主控端：直连被控端网关，完成信令与 WebRTC DataChannel ping/pong。

use crate::signal_client::SignalClient;
use crate::webrtc_lan::LanOfferer;
use anyhow::{bail, Context, Result};
use mz_core::{
    ConnectFailedPayload, ConnectRequestPayload, ControllerInfo, HelloAckPayload, HelloPayload,
    Platform, Role, SdpPayload, SessionEndPayload, SessionStartedPayload,
};
use std::time::Duration;
use tokio::time::timeout;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct ControllerReport {
    pub session_id: String,
    pub peer_name: String,
    pub data_channel_ok: bool,
}

/// 通过局域网地址连接被控端并验证 WebRTC DataChannel。
///
/// `ws_url` 例如 `ws://192.168.1.10:8080/ws`。
pub async fn connect_lan(
    ws_url: &str,
    device_id: &str,
    password: &str,
    controller_name: &str,
) -> Result<ControllerReport> {
    let mut sig = SignalClient::connect(ws_url).await?;

    let hello = HelloPayload {
        role: Role::Controller,
        device_id: None,
        name: controller_name.to_string(),
        platform: Platform::Android,
        pubkey: "LAN-POC-CONTROLLER-PUBKEY".to_string(),
        capabilities: vec!["h264".to_string(), "datachannel".to_string()],
        mode: Some("direct".to_string()),
    };
    sig.send("hello", &hello).await?;
    let ack_env = timeout(Duration::from_secs(5), sig.recv_type(&["hello_ack"]))
        .await
        .context("等待 hello_ack 超时")??;
    let _: HelloAckPayload = ack_env.payload_as()?;

    sig.send(
        "connect_request",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: password.to_string(),
            controller: ControllerInfo {
                name: controller_name.to_string(),
                platform: Platform::Android,
                pubkey: "LAN-POC-CONTROLLER-PUBKEY".to_string(),
                device_id: None,
            },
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

    let nonce = Uuid::new_v4().to_string();
    offerer
        .ping_and_wait_pong(&nonce, Duration::from_secs(20))
        .await?;
    tracing::info!(%nonce, "局域网 WebRTC DataChannel 已连通");
    offerer.close().await;
    drop(offerer);

    let _ = sig
        .send(
            "session_end",
            &SessionEndPayload {
                session_id: started.session_id.clone(),
                reason: "poc_done".to_string(),
            },
        )
        .await;
    let _ = sig.close().await;

    Ok(ControllerReport {
        session_id: started.session_id,
        peer_name: started.peer.name,
        data_channel_ok: true,
    })
}
