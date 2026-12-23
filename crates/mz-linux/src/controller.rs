//! Linux 主控端：连接局域网被控端、接收 JPEG 帧并提供输入事件发送通道。

use crate::protocol::{ControlMessage, FrameAssembler, InputEvent};
use anyhow::Result;
use mz_core::Platform;
use mz_lan::{connect_session, ControllerConfig, ControllerSession};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use webrtc::data_channel::DataChannelEvent;
use webrtc::peer_connection::RTCPeerConnectionState;

/// 主控端连接参数。
#[derive(Clone, Debug)]
pub struct LinuxControllerOptions {
    pub ws_url: String,
    pub device_id: String,
    pub password: String,
    pub controller_name: String,
}

/// 主控端收到的完整 JPEG 帧。
#[derive(Clone, Debug)]
pub struct ReceivedFrame {
    pub seq: u32,
    pub width: u16,
    pub height: u16,
    pub jpeg: Arc<Vec<u8>>,
}

/// 已连接的 Linux 主控会话。
pub struct ControllerConnection {
    pub session_id: String,
    pub peer_name: String,
    frames: watch::Receiver<Option<ReceivedFrame>>,
    alive: watch::Receiver<bool>,
    input_tx: Option<mpsc::UnboundedSender<InputEvent>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl ControllerConnection {
    pub async fn connect(options: LinuxControllerOptions) -> Result<Self> {
        let session = connect_session(ControllerConfig {
            ws_url: options.ws_url,
            device_id: options.device_id,
            password: options.password,
            controller_name: options.controller_name,
            platform: Platform::Linux,
        })
        .await?;
        let session_id = session.session_id.clone();
        let peer_name = session.peer_name.clone();
        let (frames_tx, frames_rx) = watch::channel(None);
        let (alive_tx, alive_rx) = watch::channel(true);
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let task = tokio::spawn(controller_task(
            session,
            frames_tx,
            alive_tx,
            input_rx,
            shutdown_rx,
        ));
        Ok(Self {
            session_id,
            peer_name,
            frames: frames_rx,
            alive: alive_rx,
            input_tx: Some(input_tx),
            shutdown_tx: Some(shutdown_tx),
            task: Some(task),
        })
    }

    /// 订阅最新完整帧（`watch` 通道只保留最新值，适合界面渲染）。
    pub fn frames(&self) -> watch::Receiver<Option<ReceivedFrame>> {
        self.frames.clone()
    }

    /// 后台会话任务是否仍在运行；远端断开或本端关闭后变为 `false`。
    pub fn is_alive(&self) -> bool {
        *self.alive.borrow()
    }

    /// 发送一条输入事件；连接已关闭时静默丢弃。
    pub fn send_input(&self, event: InputEvent) {
        if let Some(tx) = &self.input_tx {
            let _ = tx.send(event);
        }
    }

    /// 通知后台任务结束会话并等待其退出。
    pub async fn close(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self.input_tx.take();
        if let Some(mut task) = self.task.take() {
            if timeout(Duration::from_secs(2), &mut task).await.is_err() {
                task.abort();
            }
        }
    }
}

impl Drop for ControllerConnection {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = &self.task {
            task.abort();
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

async fn controller_task(
    mut session: ControllerSession,
    frames_tx: watch::Sender<Option<ReceivedFrame>>,
    alive_tx: watch::Sender<bool>,
    mut input_rx: mpsc::UnboundedReceiver<InputEvent>,
    mut shutdown_rx: oneshot::Receiver<()>,
) {
    let channel = session.channel.clone();
    let mut peer_states = session.take_connection_states();
    let mut assembler = FrameAssembler::new();
    let mut pending_meta: Option<(u32, u16, u16)> = None;
    let mut input_open = true;

    loop {
        tokio::select! {
            _ = &mut shutdown_rx => {
                tracing::info!("主控端请求结束会话");
                break;
            }
            state = recv_peer_state(&mut peer_states) => {
                match state {
                    Some(RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) | None => {
                        tracing::info!(?state, "WebRTC 连接已结束");
                        break;
                    }
                    Some(other) => tracing::debug!(?other, "WebRTC 连接状态变化"),
                }
            }
            event = channel.poll() => {
                match event {
                    Some(DataChannelEvent::OnOpen) => {
                        tracing::info!("主控端 DataChannel 已打开");
                    }
                    Some(DataChannelEvent::OnMessage(message)) => {
                        if message.is_string {
                            let text = String::from_utf8_lossy(&message.data);
                            match ControlMessage::from_json(&text) {
                                Ok(ControlMessage::Frame { seq, width, height, .. }) => {
                                    pending_meta = Some((seq, width, height));
                                    assembler = FrameAssembler::new();
                                }
                                Ok(ControlMessage::Hello { width, height }) => {
                                    tracing::info!(width, height, "被控端屏幕尺寸");
                                }
                                Ok(_) => {}
                                Err(err) => tracing::debug!(%err, "无法解析文本消息"),
                            }
                        } else if let Some(frame) = assembler.push(&message.data) {
                            let meta = pending_meta.take().filter(|(seq, _, _)| *seq == frame.seq);
                            let (width, height) = meta.map(|(_, w, h)| (w, h)).unwrap_or((0, 0));
                            let seq = frame.seq;
                            let _ = frames_tx.send(Some(ReceivedFrame {
                                seq,
                                width,
                                height,
                                jpeg: Arc::new(frame.jpeg),
                            }));
                            let ack = ControlMessage::FrameAck { seq }.to_json();
                            if let Ok(ack) = ack {
                                if let Err(err) = channel.send_text(&ack).await {
                                    tracing::warn!(%err, seq, "发送 frame_ack 失败");
                                } else {
                                    tracing::debug!(seq, "已回传 frame_ack");
                                }
                            }
                        }
                    }
                    Some(DataChannelEvent::OnClose) | None => {
                        tracing::info!("DataChannel 已关闭");
                        break;
                    }
                    Some(DataChannelEvent::OnError) => {
                        tracing::warn!("DataChannel 报告错误");
                    }
                    _ => {}
                }
            }
            event = input_rx.recv(), if input_open => {
                match event {
                    Some(event) => {
                        let event_desc = format!("{event:?}");
                        match (ControlMessage::Input { event }).to_json() {
                            Ok(json) => {
                                if let Err(err) = channel.send_text(&json).await {
                                    tracing::warn!(%err, event = %event_desc, "发送输入事件失败");
                                } else {
                                    tracing::debug!(event = %event_desc, "已发送输入事件");
                                }
                            }
                            Err(err) => tracing::warn!(%err, "序列化输入事件失败"),
                        }
                    }
                    None => input_open = false,
                }
            }
        }
    }
    let _ = alive_tx.send(false);
    tracing::info!("主控会话任务结束");
    session.close().await;
}
