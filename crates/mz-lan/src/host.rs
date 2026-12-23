//! 局域网被控端：启动本机信令网关 + 通过本机回环注册为 host + 接受一次主控连接。

use crate::gateway::{detect_lan_ip, format_ws_url, loopback_ip, start_lan_gateway};
use crate::signal_client::SignalClient;
use crate::webrtc_lan::LanAnswerer;
use anyhow::{bail, Context, Result};
use mz_core::{
    hash_one_time_password, ConnectionAcceptedPayload, HelloAckPayload, HelloPayload,
    HostRegisterPayload, HostRegisteredPayload, IncomingConnectionPayload, Platform, Role,
    SdpPayload, SessionEndPayload, SessionStartedPayload,
};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::timeout;

#[derive(Clone, Debug)]
pub struct HostConfig {
    /// 局域网网关监听地址，例如 `0.0.0.0:8080` 或 `0.0.0.0:0`（测试用随机端口）。
    pub bind: String,
    pub device_id: String,
    pub password: String,
    pub name: String,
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

pub struct HostHandle {
    pub info: HostInfo,
    join: Option<JoinHandle<Result<HostReport>>>,
    gateway_task: JoinHandle<()>,
}

impl HostHandle {
    /// 启动网关并完成设备注册后返回；此时主控端即可连接 `info.lan_ws_url`。
    pub async fn start(config: HostConfig) -> Result<Self> {
        let (addr, gateway_task) = start_lan_gateway(&config.bind, 3600).await?;
        let ws_url = format_ws_url(loopback_ip(), addr.port());
        let lan_ip = detect_lan_ip().unwrap_or_else(loopback_ip);
        let lan_ws_url = format_ws_url(lan_ip, addr.port());

        let (ready_tx, ready_rx) = oneshot::channel::<Result<()>>();
        let device_id = config.device_id.clone();
        let password = config.password.clone();
        let host_ws_url = ws_url.clone();
        let join = tokio::spawn(async move { run_host(host_ws_url, config, ready_tx).await });

        match timeout(Duration::from_secs(10), ready_rx).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(err))) => {
                gateway_task.abort();
                return Err(err);
            }
            Ok(Err(err)) => {
                gateway_task.abort();
                return Err(anyhow::anyhow!("主机任务在注册完成前结束: {err}"));
            }
            Err(_) => {
                gateway_task.abort();
                return Err(anyhow::anyhow!("等待主机注册超时"));
            }
        }

        Ok(Self {
            info: HostInfo {
                gateway_addr: addr,
                ws_url,
                lan_ws_url,
                device_id,
                password,
            },
            join: Some(join),
            gateway_task,
        })
    }

    /// 等待本次主控会话完成（DataChannel ping/pong 成功）。
    pub async fn wait(mut self) -> Result<HostReport> {
        let join = self.join.take().expect("host join handle missing");
        let result = join.await.context("主机任务异常退出")?;
        self.gateway_task.abort();
        result
    }
}

impl Drop for HostHandle {
    fn drop(&mut self) {
        self.gateway_task.abort();
        if let Some(join) = &self.join {
            join.abort();
        }
    }
}

async fn run_host(
    ws_url: String,
    config: HostConfig,
    ready_tx: oneshot::Sender<Result<()>>,
) -> Result<HostReport> {
    let mut sig = SignalClient::connect(&ws_url).await?;

    let hello = HelloPayload {
        role: Role::Host,
        device_id: Some(config.device_id.clone()),
        name: config.name.clone(),
        platform: Platform::Windows,
        pubkey: "LAN-POC-HOST-PUBKEY".to_string(),
        capabilities: vec!["h264".to_string(), "datachannel".to_string()],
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
    let _ = ready_tx.send(Ok(()));

    // 等待主控连接请求。
    let incoming_env = timeout(
        Duration::from_secs(300),
        sig.recv_type(&["incoming_connection"]),
    )
    .await
    .context("等待主控连接超时")??;
    let incoming: IncomingConnectionPayload = incoming_env.payload_as()?;
    tracing::info!(
        session_id = %incoming.session_id,
        controller = %incoming.controller.name,
        "收到主控连接请求（LAN PoC 自动确认）"
    );

    sig.send(
        "connection_accepted",
        &ConnectionAcceptedPayload {
            session_id: incoming.session_id.clone(),
            allow_clipboard: true,
            allow_file: true,
        },
    )
    .await?;

    let started_env = timeout(Duration::from_secs(10), sig.recv_type(&["session_started"]))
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

    let offer_env = timeout(Duration::from_secs(20), sig.recv_type(&["offer"]))
        .await
        .context("等待 offer 超时")??;
    let offer: SdpPayload = offer_env.payload_as()?;
    if offer.session_id != started.session_id {
        bail!("offer 的 session_id 不匹配");
    }

    let mut answerer = LanAnswerer::new().await?;
    let answer_sdp = answerer.accept_offer(&offer.sdp).await?;
    sig.send(
        "answer",
        &SdpPayload {
            session_id: started.session_id.clone(),
            sdp: answer_sdp,
            fingerprint_sig: "lan-poc-unsigned".to_string(),
        },
    )
    .await?;

    let nonce = answerer
        .wait_ping_and_reply(Duration::from_secs(20))
        .await?;
    tracing::info!(%nonce, "已通过局域网 DataChannel 回复 pong");
    answerer.close().await;
    drop(answerer);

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

    Ok(HostReport {
        session_id: started.session_id,
        peer_name: started.peer.name,
        data_channel_ok: true,
        ping_nonce: nonce,
    })
}
