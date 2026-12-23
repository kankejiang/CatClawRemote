//! Linux 被控端：通过局域网信令接受主控连接，持续截屏推流并执行远端输入。

use crate::image::{encode_jpeg, scale_down};
use crate::protocol::{encode_frame_chunks, ControlMessage};
use crate::x11::X11Screen;
use anyhow::{Context, Result};
use bytes::BytesMut;
use mz_core::Platform;
use mz_lan::{HostConfig, HostInfo, HostRuntime, HostSession};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use webrtc::data_channel::{DataChannelEvent, RTCDataChannelMessage};
use webrtc::peer_connection::RTCPeerConnectionState;

/// Linux 被控端运行参数。
#[derive(Clone, Debug)]
pub struct LinuxHostOptions {
    pub bind: String,
    pub device_id: String,
    pub password: String,
    pub name: String,
    /// 目标帧率（实际帧率受截屏、JPEG 编码与 `frame_ack` 背压限制）。
    pub fps: u32,
    /// 超过该宽度时按比例缩小后再编码；0 表示不缩放。
    pub max_width: u16,
    /// JPEG 质量 1–100。
    pub quality: u8,
}

impl Default for LinuxHostOptions {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:8080".to_string(),
            device_id: "MZ-LINUX".to_string(),
            password: String::new(),
            name: "Linux 工作站".to_string(),
            fps: 10,
            max_width: 1280,
            quality: 65,
        }
    }
}

/// 已启动并完成注册的 Linux 被控端；销毁或 `shutdown` 时关闭网关。
pub struct LinuxHostHandle {
    pub info: HostInfo,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl LinuxHostHandle {
    /// 连接 `$DISPLAY` 指定的 X11 屏幕并启动服务。
    pub async fn start(options: LinuxHostOptions) -> Result<Self> {
        let screen = X11Screen::connect().context("初始化 X11 被控屏幕失败")?;
        let runtime = HostRuntime::start(HostConfig {
            bind: options.bind.clone(),
            device_id: options.device_id.clone(),
            password: options.password.clone(),
            name: options.name.clone(),
            platform: Platform::Linux,
        })
        .await?;
        let info = runtime.info();
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            let result = tokio::select! {
                _ = &mut shutdown_rx => Ok(()),
                res = serve_loop(runtime, screen, options) => res,
            };
            if let Err(err) = result {
                tracing::error!(%err, "Linux 被控端服务退出");
            }
        });
        Ok(Self {
            info,
            shutdown_tx: Some(shutdown_tx),
            task: Some(task),
        })
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for LinuxHostHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

async fn serve_loop(
    mut runtime: HostRuntime,
    screen: X11Screen,
    options: LinuxHostOptions,
) -> Result<()> {
    let (width, height) = screen.size();
    tracing::info!(
        device_id = %options.device_id,
        screen = format!("{width}x{height}"),
        fps = options.fps,
        max_width = options.max_width,
        quality = options.quality,
        "Linux 被控端就绪，等待主控连接"
    );
    loop {
        let session = match runtime.accept_session(Duration::from_secs(24 * 3600)).await {
            Ok(session) => session,
            Err(err) => {
                // 某个主控端在握手途中超时/断开不应让被控服务退出，继续等待下一次连接。
                tracing::warn!(error = %format!("{err:#}"), "接受主控会话失败，继续等待新连接");
                tokio::time::sleep(Duration::from_millis(300)).await;
                continue;
            }
        };
        let session_id = session.session_id.clone();
        let result = handle_session(&screen, &options, session).await;
        runtime.end_session(&session_id, "session_closed").await;
        match result {
            Ok(()) => tracing::info!(%session_id, "会话结束，等待下一个主控端连接"),
            Err(err) => {
                tracing::warn!(%session_id, error = %format!("{err:#}"), "会话异常结束，等待下一个主控端连接")
            }
        }
    }
}

async fn recv_peer_state(
    rx: &mut Option<mpsc::UnboundedReceiver<RTCPeerConnectionState>>,
) -> Option<RTCPeerConnectionState> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn handle_session(
    screen: &X11Screen,
    options: &LinuxHostOptions,
    mut session: HostSession,
) -> Result<()> {
    let dc = session.channel.clone();
    let mut peer_states = session.take_connection_states();
    tracing::info!(
        session_id = %session.session_id,
        peer = %session.peer_name,
        "主控端已连接，等待 DataChannel 打开"
    );

    let fps = options.fps.clamp(1, 60) as u64;
    let frame_interval = Duration::from_millis((1000 / fps).max(16));
    let ack_timeout = (frame_interval * 3).max(Duration::from_millis(500));
    let mut ticker = tokio::time::interval(frame_interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let mut opened = false;
    let mut seq: u32 = 0;
    let mut awaiting_ack: Option<(u32, Instant)> = None;
    let mut last_acked_seq: u32 = 0;
    let mut sent_frames: u64 = 0;
    let mut last_ack_at = Instant::now();
    // 局域网丢包时 SCTP 会重传并指数退避，5 秒偏激进；放宽到 15 秒，
    // 既能跨过短暂丢包突发，又能在对端真正消失后及时回收会话。
    let ack_watchdog = Duration::from_secs(15);

    loop {
        tokio::select! {
            state = recv_peer_state(&mut peer_states) => {
                match state {
                    Some(RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) | None => {
                        tracing::info!(?state, "WebRTC 连接已结束，会话关闭");
                        break;
                    }
                    Some(other) => tracing::debug!(?other, "WebRTC 连接状态变化"),
                }
            }
            event = dc.poll() => {
                match event {
                    Some(DataChannelEvent::OnOpen) => {
                        opened = true;
                        last_ack_at = Instant::now();
                        tracing::info!("被控端 DataChannel 已打开，开始推送屏幕画面");
                        let (width, height) = screen.size();
                        let hello = ControlMessage::Hello { width, height }.to_json()?;
                        dc.send_text(&hello).await.context("发送 hello 失败")?;
                    }
                    Some(DataChannelEvent::OnMessage(message)) => {
                        if handle_control_message(
                            screen,
                            message,
                            &mut awaiting_ack,
                            seq,
                            &mut last_acked_seq,
                        ) {
                            last_ack_at = Instant::now();
                        }
                    }
                    Some(DataChannelEvent::OnClose) | None => {
                        tracing::info!("DataChannel 已关闭，会话结束");
                        break;
                    }
                    Some(DataChannelEvent::OnError) => {
                        tracing::warn!("DataChannel 报告错误");
                    }
                    _ => {}
                }
            }
            _ = ticker.tick() => {
                if !opened {
                    continue;
                }
                if last_ack_at.elapsed() > ack_watchdog {
                    tracing::warn!(
                        timeout_secs = ack_watchdog.as_secs(),
                        "长时间未收到主控端 frame_ack，判定对端已断开，结束会话"
                    );
                    break;
                }
                if let Some((ack_seq, sent_at)) = awaiting_ack {
                    if sent_at.elapsed() < ack_timeout {
                        continue;
                    }
                    tracing::debug!(ack_seq, "等待 frame_ack 超时，继续发送下一帧");
                }
                let started = Instant::now();
                let full = screen.capture().context("捕获屏幕失败")?;
                let scaled = if options.max_width == 0 {
                    full
                } else {
                    scale_down(&full, options.max_width)
                };
                let jpeg = encode_jpeg(&scaled, options.quality.clamp(1, 100))?;
                let chunks = encode_frame_chunks(seq.wrapping_add(1), &jpeg);
                let total_chunks = u16::try_from(chunks.len()).unwrap_or(u16::MAX);
                seq = seq.wrapping_add(1);
                let meta = ControlMessage::Frame {
                    seq,
                    width: scaled.width,
                    height: scaled.height,
                    size: jpeg.len() as u32,
                    chunks: total_chunks,
                };
                dc.send_text(&meta.to_json()?)
                    .await
                    .context("发送 frame 元数据失败")?;
                for chunk in chunks {
                    dc.send(BytesMut::from(chunk.as_slice()))
                        .await
                        .context("发送帧分片失败")?;
                }
                awaiting_ack = Some((seq, Instant::now()));
                sent_frames += 1;
                tracing::debug!(
                    seq,
                    width = scaled.width,
                    height = scaled.height,
                    bytes = jpeg.len(),
                    chunks = total_chunks,
                    elapsed_ms = started.elapsed().as_millis(),
                    sent_frames,
                    "已发送一帧"
                );
            }
        }
    }
    Ok(())
}

/// 处理来自主控端的一条消息；收到新的 `frame_ack` 时返回 `true`。
///
/// 接受 `last_acked_seq < seq <= last_sent_seq` 的确认，这样单帧确认丢失或
/// 迟到后不会因为序号错位而永久失配；只要确认号不小于当前等待帧号就解除等待。
fn handle_control_message(
    screen: &X11Screen,
    message: RTCDataChannelMessage,
    awaiting_ack: &mut Option<(u32, Instant)>,
    last_sent_seq: u32,
    last_acked_seq: &mut u32,
) -> bool {
    if !message.is_string {
        return false;
    }
    let text = String::from_utf8_lossy(&message.data);
    match ControlMessage::from_json(&text) {
        Ok(ControlMessage::FrameAck { seq }) => {
            let is_new = seq > *last_acked_seq && seq <= last_sent_seq;
            if is_new {
                *last_acked_seq = seq;
                if let Some((pending, _)) = *awaiting_ack {
                    if seq >= pending {
                        *awaiting_ack = None;
                    }
                }
                tracing::debug!(
                    seq,
                    awaiting = ?(*awaiting_ack).map(|(s, _)| s),
                    "收到 frame_ack"
                );
            }
            is_new
        }
        Ok(ControlMessage::Input { event }) => {
            if let Err(err) = screen.apply_input(&event) {
                tracing::warn!(%err, ?event, "应用远端输入事件失败");
            } else {
                tracing::debug!(?event, "已应用远端输入事件");
            }
            false
        }
        Ok(other) => {
            tracing::debug!(?other, "忽略非主机侧控制消息");
            false
        }
        Err(err) => {
            tracing::debug!(%err, "无法解析文本消息");
            false
        }
    }
}
