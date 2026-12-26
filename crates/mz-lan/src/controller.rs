//! 局域网主控端：直连被控端网关，完成信令与 WebRTC 协商，并返回原始 `control` DataChannel。

use crate::signal_client::SignalClient;
use crate::webrtc_lan::{send_ping_and_wait_pong, LanOfferer};
use anyhow::{bail, Context, Result};
use mz_core::identity::{
    default_identity_path, extract_dtls_fingerprint, key_id_from_pubkey, sas_code,
    verify_sdp_fingerprint, DeviceIdentity, SdpKind,
};
use mz_core::pairing::{default_pairing_path, PairingStore};
use mz_core::{
    ConnectFailedPayload, ConnectRequestPayload, ControllerInfo, HelloAckPayload, HelloPayload,
    PeerInfo, Platform, Role, SdpPayload, SessionEndPayload, SessionStartedPayload,
    REDACTED_SECRET,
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
    /// 双方计算一致的 6 位 SAS 确认码。
    pub sas_code: String,
    /// 本次会话开始前，被控端公钥是否已在配对记录中。
    pub peer_trusted: bool,
}

/// 主控端连接参数。
#[derive(Clone)]
pub struct ControllerConfig {
    /// 被控端信令地址：明文 `ws://IP:8080/ws` 或直连 `wss://域名或IP:8443/ws`。
    pub ws_url: String,
    pub device_id: String,
    pub password: String,
    pub controller_name: String,
    pub platform: Platform,
    /// 直连 `wss://` 时固定校验的证书 SHA-256 指纹（可带冒号分隔）；明文模式为 `None`。
    pub tls_fingerprint: Option<String>,
    /// 主控端设备长期 Ed25519 身份；`None` 时从默认身份文件加载/生成。
    pub identity: Option<Arc<DeviceIdentity>>,
    /// 已配对主机记录；`None` 时使用默认配对记录文件。
    pub pairing: Option<PairingStore>,
}

impl std::fmt::Debug for ControllerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControllerConfig")
            .field("ws_url", &self.ws_url)
            .field("device_id", &self.device_id)
            .field("password", &REDACTED_SECRET)
            .field("controller_name", &self.controller_name)
            .field("platform", &self.platform)
            .field("tls_fingerprint", &self.tls_fingerprint)
            .field("identity", &self.identity)
            .field("pairing", &self.pairing)
            .finish()
    }
}

/// 已完成 offer / answer 的主控会话，持有原始 `control` DataChannel。
pub struct ControllerSession {
    pub session_id: String,
    pub peer_name: String,
    pub peer: PeerInfo,
    /// `control` DataChannel：JSON 控制消息、画面回退与文件传输控制消息。
    pub channel: Arc<dyn DataChannel>,
    /// `file` DataChannel：64KB 文件分块传输（T3.9）。
    pub file_channel: Arc<dyn DataChannel>,
    /// `terminal` DataChannel：终端输出/输入专用（未打开时回退 `control`）。
    pub terminal_channel: Arc<dyn DataChannel>,
    /// 双方计算一致的 6 位 SAS 确认码（T6.2 起用于确认流程）。
    pub sas_code: String,
    /// 本次会话开始前，被控端公钥是否已在配对记录中（`false` 表示首次配对）。
    pub peer_trusted: bool,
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

    /// 取出远端媒体轨接收通道（通过 [`connect_session_with_media`] /
    /// [`connect_session_with_video`] 启用视频或音频时存在；视频与音频轨可按 `kind()` 区分）。
    pub fn take_media_tracks(
        &mut self,
    ) -> Option<
        tokio::sync::mpsc::UnboundedReceiver<
            Arc<dyn webrtc::media_stream::track_remote::TrackRemote>,
        >,
    > {
        self.offerer.take_media_tracks()
    }

    /// 取出远端媒体轨接收通道（为既有视频调用方保留的名称，等价于 [`take_media_tracks`](Self::take_media_tracks)）。
    pub fn take_video_tracks(
        &mut self,
    ) -> Option<
        tokio::sync::mpsc::UnboundedReceiver<
            Arc<dyn webrtc::media_stream::track_remote::TrackRemote>,
        >,
    > {
        self.take_media_tracks()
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
    connect_session_with_video(config, false).await
}

/// 与 [`connect_session`] 相同；`enable_video` 为真时 offer 携带 `recvonly` 视频 transceiver，
/// 被控端支持时通过 H.264 WebRTC 视频轨发送画面（否则仍走 JPEG over DataChannel）。
pub async fn connect_session_with_video(
    config: ControllerConfig,
    enable_video: bool,
) -> Result<ControllerSession> {
    connect_session_with_media(config, enable_video, false).await
}

/// 与 [`connect_session`] 相同；按需添加 `recvonly` 视频/音频 transceiver，被控端支持时
/// 分别通过 H.264 视频轨与 Opus 音频轨发送画面和系统声音。
pub async fn connect_session_with_media(
    config: ControllerConfig,
    enable_video: bool,
    enable_audio: bool,
) -> Result<ControllerSession> {
    let identity = match config.identity.clone() {
        Some(identity) => identity,
        None => Arc::new(
            DeviceIdentity::load_or_create(&default_identity_path())
                .context("加载或生成主控端设备身份失败")?,
        ),
    };
    let pairing = match config.pairing.clone() {
        Some(store) => store,
        None => PairingStore::open(default_pairing_path()).context("加载主控端配对记录失败")?,
    };
    let mut sig = match config.tls_fingerprint.as_deref() {
        Some(fingerprint) => SignalClient::connect_pinned(&config.ws_url, fingerprint).await?,
        None => SignalClient::connect(&config.ws_url).await?,
    };

    let hello = HelloPayload {
        role: Role::Controller,
        device_id: None,
        name: config.controller_name.clone(),
        platform: config.platform,
        pubkey: identity.pubkey_base64(),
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
        pubkey: identity.pubkey_base64(),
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

    let mut offerer = if enable_video || enable_audio {
        LanOfferer::new_with_media(enable_video, enable_audio).await?
    } else {
        LanOfferer::new().await?
    };
    let offer_sdp = offerer.create_offer().await?;
    let offer_fingerprint = extract_dtls_fingerprint(&offer_sdp)?;
    let fingerprint_sig =
        identity.sign_dtls_fingerprint(&started.session_id, SdpKind::Offer, &offer_fingerprint)?;
    sig.send(
        "offer",
        &SdpPayload {
            session_id: started.session_id.clone(),
            sdp: offer_sdp,
            fingerprint_sig,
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
    let answer_fingerprint = match verify_sdp_fingerprint(
        &started.peer.pubkey,
        &started.session_id,
        SdpKind::Answer,
        &answer.sdp,
        &answer.fingerprint_sig,
    ) {
        Ok(fingerprint) => fingerprint,
        Err(err) => {
            tracing::warn!(
                session_id = %started.session_id,
                peer = %started.peer.name,
                error = %format!("{err:#}"),
                "被控端 answer 的 DTLS 指纹验签失败，拒绝会话"
            );
            let _ = sig
                .send(
                    "session_end",
                    &SessionEndPayload {
                        session_id: started.session_id.clone(),
                        reason: "fingerprint_verify_failed".to_string(),
                    },
                )
                .await;
            let _ = sig.close().await;
            return Err(err.context("answer 的 DTLS 指纹验签失败"));
        }
    };
    let sas = sas_code(
        &identity.pubkey_base64(),
        &started.peer.pubkey,
        &offer_fingerprint,
        &answer_fingerprint,
    )?;
    let peer_key =
        key_id_from_pubkey(&started.peer.pubkey).unwrap_or_else(|_| "invalid".to_string());
    let peer_trusted = pairing.is_trusted(&started.peer.pubkey).is_some();
    tracing::info!(
        session_id = %started.session_id,
        peer = %started.peer.name,
        peer_key = %peer_key,
        peer_trusted,
        sas = %sas,
        local_key = %identity.key_id(),
        "answer DTLS 指纹验签通过（SAS 确认码 {}，{}）",
        sas,
        if peer_trusted { "已配对设备" } else { "首次配对" }
    );
    offerer.accept_answer(&answer.sdp).await?;
    match pairing.trust_peer(
        &started.peer.pubkey,
        &started.peer.name,
        started.peer.platform.as_str(),
        &sas,
    ) {
        Ok(true) => tracing::info!(
            session_id = %started.session_id,
            peer = %started.peer.name,
            peer_key = %peer_key,
            sas = %sas,
            "首次配对已完成：已记录被控端公钥与首次 SAS"
        ),
        Ok(false) => tracing::debug!(
            session_id = %started.session_id,
            peer_key = %peer_key,
            sas = %sas,
            "配对记录已更新最近会话信息"
        ),
        Err(err) => tracing::warn!(
            session_id = %started.session_id,
            error = %format!("{err:#}"),
            "保存被控端配对记录失败"
        ),
    }

    let channel = offerer.control();
    let file_channel = offerer.file();
    let terminal_channel = offerer.terminal();
    Ok(ControllerSession {
        session_id: started.session_id,
        peer_name: started.peer.name.clone(),
        peer: started.peer,
        channel,
        file_channel,
        terminal_channel,
        sas_code: sas,
        peer_trusted,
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
    connect_lan_with_fingerprint(ws_url, device_id, password, controller_name, None).await
}

/// 与 [`connect_lan`] 相同，可对直连 WSS 网关提供证书指纹固定校验。
pub async fn connect_lan_with_fingerprint(
    ws_url: &str,
    device_id: &str,
    password: &str,
    controller_name: &str,
    tls_fingerprint: Option<&str>,
) -> Result<ControllerReport> {
    connect_lan_with_identity(
        ws_url,
        device_id,
        password,
        controller_name,
        tls_fingerprint,
        None,
    )
    .await
}

/// 与 [`connect_lan_with_fingerprint`] 相同，可显式提供主控端设备身份
/// （`None` 时使用默认身份文件，便于保持 SAS/配对记录跨会话稳定）。
pub async fn connect_lan_with_identity(
    ws_url: &str,
    device_id: &str,
    password: &str,
    controller_name: &str,
    tls_fingerprint: Option<&str>,
    identity: Option<Arc<DeviceIdentity>>,
) -> Result<ControllerReport> {
    connect_lan_with_pairing(
        ws_url,
        device_id,
        password,
        controller_name,
        tls_fingerprint,
        identity,
        None,
    )
    .await
}

/// 与 [`connect_lan_with_identity`] 相同，可显式提供配对记录存储
/// （`None` 时使用默认配对记录文件）。
pub async fn connect_lan_with_pairing(
    ws_url: &str,
    device_id: &str,
    password: &str,
    controller_name: &str,
    tls_fingerprint: Option<&str>,
    identity: Option<Arc<DeviceIdentity>>,
    pairing: Option<PairingStore>,
) -> Result<ControllerReport> {
    let session = connect_session(ControllerConfig {
        ws_url: ws_url.to_string(),
        device_id: device_id.to_string(),
        password: password.to_string(),
        controller_name: controller_name.to_string(),
        platform: Platform::Android,
        tls_fingerprint: tls_fingerprint.map(str::to_string),
        identity,
        pairing,
    })
    .await?;

    let nonce = Uuid::new_v4().to_string();
    send_ping_and_wait_pong(session.channel.clone(), &nonce, Duration::from_secs(20)).await?;
    tracing::info!(
        %nonce,
        sas = %session.sas_code,
        peer_trusted = session.peer_trusted,
        "局域网 WebRTC DataChannel 已连通"
    );
    let report = ControllerReport {
        session_id: session.session_id.clone(),
        peer_name: session.peer_name.clone(),
        data_channel_ok: true,
        sas_code: session.sas_code.clone(),
        peer_trusted: session.peer_trusted,
    };
    session.close().await;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_config_debug_redacts_password() {
        let config = ControllerConfig {
            ws_url: "ws://127.0.0.1:8080/ws".to_string(),
            device_id: "MZ-TEST".to_string(),
            password: "secret-123456".to_string(),
            controller_name: "测试主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: None,
            pairing: None,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("secret-123456"));
        assert!(debug.contains(REDACTED_SECRET));
    }
}
