//! 局域网被控端运行时：启动本机信令网关、注册设备，并按会话逐个接受主控连接。

use crate::gateway::{detect_lan_ip, format_ws_url, loopback_ip, start_lan_gateway};
use crate::signal_client::SignalClient;
use crate::webrtc_lan::{wait_ping_and_reply, LanAnswerer};
use anyhow::{bail, Context, Result};
use mz_core::{
    error_codes, hash_one_time_password, ConnectionAcceptedPayload, Envelope, ErrorPayload,
    HelloAckPayload, HelloPayload, HostRegisterPayload, HostRegisteredPayload,
    IncomingConnectionPayload, PeerInfo, Platform, Role, SdpPayload, SessionEndPayload,
    SessionStartedPayload,
};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use webrtc::data_channel::DataChannel;
use webrtc::peer_connection::RTCPeerConnectionState;

/// 局域网网关的一次性密码有效期（7 天）；长期运行的被控端重启后密码才会变化。
pub const LAN_PASSWORD_TTL_SECS: u64 = 7 * 24 * 3600;

#[derive(Clone, Debug)]
pub struct HostConfig {
    /// 局域网网关监听地址，例如 `0.0.0.0:8080` 或 `0.0.0.0:0`（测试用随机端口）。
    pub bind: String,
    pub device_id: String,
    pub password: String,
    pub name: String,
    pub platform: Platform,
}

#[derive(Clone, Debug)]
pub struct HostInfo {
    pub gateway_addr: SocketAddr,
    /// 本机自动化/测试使用的回环信令地址。
    pub ws_url: String,
    /// 局域网其他设备应连接的信令地址。
    pub lan_ws_url: String,
    pub device_id: String,
    pub password: String,
}

#[derive(Clone, Debug)]
pub struct HostReport {
    pub session_id: String,
    pub peer_name: String,
    pub data_channel_ok: bool,
    pub ping_nonce: String,
}

/// 已通过信令完成 offer / answer、并拿到原始 `control` DataChannel 的被控会话。
pub struct HostSession {
    pub session_id: String,
    pub peer_name: String,
    pub peer: PeerInfo,
    pub channel: Arc<dyn DataChannel>,
    answerer: LanAnswerer,
}

impl HostSession {
    /// 取出 PeerConnection 状态流，用于在 DataChannel 未触发关闭时感知对端异常断开。
    pub fn take_connection_states(
        &mut self,
    ) -> Option<tokio::sync::mpsc::UnboundedReceiver<RTCPeerConnectionState>> {
        self.answerer.take_state_rx()
    }

    pub async fn close(self) {
        self.answerer.close().await;
    }
}

/// 可复用的局域网被控端运行时：注册一次，持续接受后续主控会话。
pub struct HostRuntime {
    config: HostConfig,
    sig: SignalClient,
    info: HostInfo,
    gateway_task: JoinHandle<()>,
}

impl HostRuntime {
    pub async fn start(config: HostConfig) -> Result<Self> {
        let (addr, gateway_task) = start_lan_gateway(&config.bind, LAN_PASSWORD_TTL_SECS).await?;
        Self::register(config, addr, gateway_task).await
    }

    async fn register(
        config: HostConfig,
        addr: SocketAddr,
        gateway_task: JoinHandle<()>,
    ) -> Result<Self> {
        let ws_url = format_ws_url(loopback_ip(), addr.port());
        let lan_ip = detect_lan_ip().unwrap_or_else(loopback_ip);
        let lan_ws_url = format_ws_url(lan_ip, addr.port());

        let mut sig = match SignalClient::connect(&ws_url).await {
            Ok(sig) => sig,
            Err(err) => {
                gateway_task.abort();
                return Err(err);
            }
        };

        let registered = async {
            let hello = HelloPayload {
                role: Role::Host,
                device_id: Some(config.device_id.clone()),
                name: config.name.clone(),
                platform: config.platform,
                pubkey: "LAN-POC-HOST-PUBKEY".to_string(),
                capabilities: vec!["datachannel".to_string(), "lan-x11".to_string()],
                mode: Some("direct".to_string()),
            };
            sig.send("hello", &hello).await?;
            let ack_env = timeout(Duration::from_secs(5), sig.recv_type(&["hello_ack"]))
                .await
                .context("等待 hello_ack 超时")??;
            let _: HelloAckPayload = ack_env.payload_as()?;

            let hash = hash_one_time_password(&config.device_id, &config.password);
            sig.send(
                "host_register",
                &HostRegisterPayload {
                    device_id: config.device_id.clone(),
                    name: config.name.clone(),
                    one_time_password_hash: hash,
                    allow_unattended: true,
                },
            )
            .await?;
            let reg_env = timeout(Duration::from_secs(5), sig.recv_type(&["host_registered"]))
                .await
                .context("等待 host_registered 超时")??;
            let _: HostRegisteredPayload = reg_env.payload_as()?;
            tracing::info!(device_id = %config.device_id, "主机已注册到局域网网关，等待主控连接");
            Ok::<(), anyhow::Error>(())
        }
        .await;
        if let Err(err) = registered {
            gateway_task.abort();
            let _ = sig.close().await;
            return Err(err);
        }

        let info = HostInfo {
            gateway_addr: addr,
            ws_url,
            lan_ws_url,
            device_id: config.device_id.clone(),
            password: config.password.clone(),
        };
        Ok(Self {
            config,
            sig,
            info,
            gateway_task,
        })
    }

    pub fn info(&self) -> HostInfo {
        self.info.clone()
    }

    pub fn device_id(&self) -> &str {
        &self.config.device_id
    }

    /// 读取下一条期望的信令；忽略上一会话遗留的 `session_end`、对端离线等过期错误。
    ///
    /// 例如主控端被强杀后，网关已清理会话并通知主机；主机随后补发上一会话的 `session_end`
    /// 会收到 `bad_request: unknown session`，这类错误不应影响下一会话。
    async fn recv_expected(&mut self, expected: &[&str]) -> Result<Envelope> {
        loop {
            let env = self.sig.recv().await?;
            if expected.contains(&env.msg_type.as_str()) {
                return Ok(env);
            }
            if env.msg_type == "error" {
                let err: ErrorPayload = env.payload_as().unwrap_or(ErrorPayload {
                    code: "unknown".to_string(),
                    message: "invalid error payload".to_string(),
                    ref_id: None,
                });
                let stale = err.code == error_codes::BAD_REQUEST
                    && err.message.to_ascii_lowercase().contains("unknown session");
                if stale {
                    tracing::debug!(%err.message, "忽略上一会话遗留的信令错误");
                    continue;
                }
                bail!("信令错误 {}: {}", err.code, err.message);
            }
            tracing::debug!(
                msg_type = %env.msg_type,
                "忽略无关信令消息（等待 {:?}）",
                expected
            );
        }
    }

    /// 等待下一个主控请求，完成自动确认、SDP 交换并返回已建立的 `control` DataChannel。
    ///
    /// 返回时 DataChannel 可能尚未触发 `OnOpen`，调用方首次 `poll()` 时即可收到打开事件。
    pub async fn accept_session(&mut self, incoming_timeout: Duration) -> Result<HostSession> {
        let incoming_env = timeout(
            incoming_timeout,
            self.recv_expected(&["incoming_connection"]),
        )
        .await
        .map_err(|_| anyhow::anyhow!("等待主控连接超时"))??;
        let incoming: IncomingConnectionPayload = incoming_env.payload_as()?;
        tracing::info!(
            session_id = %incoming.session_id,
            controller = %incoming.controller.name,
            "收到主控连接请求（局域网直连自动确认）"
        );

        self.sig
            .send(
                "connection_accepted",
                &ConnectionAcceptedPayload {
                    session_id: incoming.session_id.clone(),
                    allow_clipboard: true,
                    allow_file: true,
                },
            )
            .await?;

        let started_env = timeout(
            Duration::from_secs(10),
            self.recv_expected(&["session_started"]),
        )
        .await
        .context("等待 session_started 超时")??;
        let started: SessionStartedPayload = started_env.payload_as()?;
        if started.session_id != incoming.session_id {
            bail!("session_started 的 session_id 与请求不一致");
        }
        tracing::info!(
            session_id = %started.session_id,
            peer = %started.peer.name,
            "会话已建立，等待 WebRTC offer"
        );

        let offer_env = timeout(Duration::from_secs(20), self.recv_expected(&["offer"]))
            .await
            .context("等待 offer 超时")??;
        let offer: SdpPayload = offer_env.payload_as()?;
        if offer.session_id != started.session_id {
            bail!("offer 的 session_id 不匹配");
        }

        let mut answerer = LanAnswerer::new().await?;
        let answer_sdp = answerer.accept_offer(&offer.sdp).await?;
        self.sig
            .send(
                "answer",
                &SdpPayload {
                    session_id: started.session_id.clone(),
                    sdp: answer_sdp,
                    fingerprint_sig: "lan-poc-unsigned".to_string(),
                },
            )
            .await?;

        let channel = answerer.wait_data_channel(Duration::from_secs(20)).await?;
        Ok(HostSession {
            session_id: started.session_id,
            peer_name: started.peer.name.clone(),
            peer: started.peer,
            channel,
            answerer,
        })
    }

    pub async fn end_session(&mut self, session_id: &str, reason: &str) {
        let _ = self
            .sig
            .send(
                "session_end",
                &SessionEndPayload {
                    session_id: session_id.to_string(),
                    reason: reason.to_string(),
                },
            )
            .await;
    }
}

impl Drop for HostRuntime {
    fn drop(&mut self) {
        self.gateway_task.abort();
    }
}

/// 单会话 PoC 入口：启动网关并等待一次主控连接完成 ping/pong。
pub struct HostHandle {
    pub info: HostInfo,
    join: Option<JoinHandle<Result<HostReport>>>,
}

impl HostHandle {
    /// 启动网关、完成设备注册并开始等待主控连接；返回时主控端即可连接 `info.lan_ws_url`。
    pub async fn start(config: HostConfig) -> Result<Self> {
        let mut runtime = HostRuntime::start(config).await?;
        let info = runtime.info();
        let join = tokio::spawn(async move {
            let session = runtime.accept_session(Duration::from_secs(300)).await?;
            let nonce =
                wait_ping_and_reply(session.channel.clone(), Duration::from_secs(20)).await?;
            tracing::info!(%nonce, "已通过局域网 DataChannel 回复 pong");
            let report = HostReport {
                session_id: session.session_id.clone(),
                peer_name: session.peer_name.clone(),
                data_channel_ok: true,
                ping_nonce: nonce,
            };
            session.close().await;
            runtime.end_session(&report.session_id, "poc_done").await;
            Ok(report)
        });
        Ok(Self {
            info,
            join: Some(join),
        })
    }

    /// 等待本次主控会话完成（DataChannel ping/pong 成功）。
    pub async fn wait(mut self) -> Result<HostReport> {
        let join = self.join.take().expect("host join handle missing");
        join.await.context("主机任务异常退出")?
    }
}

impl Drop for HostHandle {
    fn drop(&mut self) {
        if let Some(join) = &self.join {
            join.abort();
        }
    }
}
