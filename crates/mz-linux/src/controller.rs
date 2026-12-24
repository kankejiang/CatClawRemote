//! Linux 主控端：连接局域网被控端，优先接收 H.264 WebRTC 视频轨并解码，
//! 被控端不支持时回退 JPEG over DataChannel；同时提供输入事件通道与 HUD 统计。

use crate::h264::LinuxH264Decoder;
use crate::image::{decode_jpeg, encode_jpeg, RgbImage};
use crate::protocol::{ControlMessage, FrameAssembler, InputEvent};
use anyhow::{Context, Result};
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_core::{Platform, REDACTED_SECRET};
use mz_lan::{connect_session_with_video, ControllerConfig, ControllerSession};
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtp::codec::h264::H264Packet;
use rtc::rtp::packetizer::Depacketizer;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{timeout, MissedTickBehavior};
use webrtc::data_channel::DataChannelEvent;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::RTCPeerConnectionState;

/// 主控端连接参数。
#[derive(Clone)]
pub struct LinuxControllerOptions {
    pub ws_url: String,
    pub device_id: String,
    pub password: String,
    pub controller_name: String,
    /// offer 是否携带 `recvonly` 视频 transceiver（优先接收 H.264 视频轨，否则 JPEG 回退）。
    pub video: bool,
    /// 主控端设备长期 Ed25519 身份；`None` 时使用默认身份文件（持久化）。
    pub identity: Option<Arc<DeviceIdentity>>,
    /// 已配对主机记录；`None` 时使用默认配对记录文件。
    pub pairing: Option<PairingStore>,
}

impl std::fmt::Debug for LinuxControllerOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinuxControllerOptions")
            .field("ws_url", &self.ws_url)
            .field("device_id", &self.device_id)
            .field("password", &REDACTED_SECRET)
            .field("controller_name", &self.controller_name)
            .field("video", &self.video)
            .field("identity", &self.identity)
            .field("pairing", &self.pairing)
            .finish()
    }
}

/// 帧载荷：H.264 视频轨解码后的 RGB 或 DataChannel 回退的 JPEG。
#[derive(Clone, Debug)]
pub enum FramePayload {
    Jpeg(Arc<Vec<u8>>),
    Rgb(Arc<RgbImage>),
}

/// 主控端收到的一帧完整画面。
#[derive(Clone, Debug)]
pub struct ReceivedFrame {
    pub seq: u32,
    pub width: u16,
    pub height: u16,
    pub payload: FramePayload,
    /// 传输载荷大小：H.264 为访问单元字节数，JPEG 为 JPEG 字节数。
    pub encoded_bytes: usize,
}

impl ReceivedFrame {
    /// 是否来自 H.264 视频轨（解码后 RGB）。
    pub fn is_video(&self) -> bool {
        matches!(self.payload, FramePayload::Rgb(_))
    }

    /// 传输/编码载荷大小（H.264 为访问单元字节数，JPEG 为 JPEG 字节数）。
    pub fn encoded_size(&self) -> usize {
        self.encoded_bytes
    }

    /// 转为 JPEG 字节（H.264 帧会先按给定质量重新编码，用于保存截图）。
    pub fn encode_jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        match &self.payload {
            FramePayload::Jpeg(bytes) => Ok((**bytes).clone()),
            FramePayload::Rgb(image) => encode_jpeg(image, quality),
        }
    }

    /// 解码/转换为 RGB24 图像（用于 GUI 渲染）。
    pub fn to_rgb(&self) -> Result<RgbImage> {
        match &self.payload {
            FramePayload::Jpeg(bytes) => decode_jpeg(bytes),
            FramePayload::Rgb(image) => Ok((**image).clone()),
        }
    }
}

/// 主控端实时统计（供 HUD 与 headless 日志展示）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControllerStats {
    pub fps: f32,
    pub kbps: u32,
    pub rtt_ms: u32,
    /// 当前画面是否来自 H.264 视频轨（否则为 JPEG DataChannel 回退）。
    pub video: bool,
    pub frames: u64,
}

struct StatsState {
    window_start: Instant,
    window_frames: u32,
    window_bytes: u64,
    fps: f32,
    kbps: u32,
    rtt_ms: u32,
    video: bool,
    frames: u64,
}

impl StatsState {
    fn new() -> Self {
        Self {
            window_start: Instant::now(),
            window_frames: 0,
            window_bytes: 0,
            fps: 0.0,
            kbps: 0,
            rtt_ms: 0,
            video: false,
            frames: 0,
        }
    }

    fn record_frame(&mut self, now: Instant, bytes: usize, video: bool) {
        self.frames += 1;
        self.window_frames += 1;
        self.window_bytes += bytes as u64;
        self.video = video;
        self.recompute(now);
    }

    fn recompute(&mut self, now: Instant) -> bool {
        let elapsed = now.duration_since(self.window_start).as_secs_f32();
        if elapsed < 1.0 {
            return false;
        }
        self.fps = self.window_frames as f32 / elapsed;
        self.kbps = ((self.window_bytes as f64 * 8.0 / 1000.0) / elapsed as f64).round() as u32;
        self.window_start = now;
        self.window_frames = 0;
        self.window_bytes = 0;
        true
    }

    fn snapshot(&self) -> ControllerStats {
        ControllerStats {
            fps: self.fps,
            kbps: self.kbps,
            rtt_ms: self.rtt_ms,
            video: self.video,
            frames: self.frames,
        }
    }
}

/// 已连接的 Linux 主控会话。
pub struct ControllerConnection {
    pub session_id: String,
    pub peer_name: String,
    frames: watch::Receiver<Option<ReceivedFrame>>,
    stats: watch::Receiver<ControllerStats>,
    alive: watch::Receiver<bool>,
    input_tx: Option<mpsc::UnboundedSender<InputEvent>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl ControllerConnection {
    pub async fn connect(options: LinuxControllerOptions) -> Result<Self> {
        let enable_video = options.video;
        let mut session = connect_session_with_video(
            ControllerConfig {
                ws_url: options.ws_url,
                device_id: options.device_id,
                password: options.password,
                controller_name: options.controller_name,
                platform: Platform::Linux,
                tls_fingerprint: None,
                identity: options.identity,
                pairing: options.pairing,
            },
            enable_video,
        )
        .await?;
        let video_tracks = if enable_video {
            session.take_video_tracks()
        } else {
            None
        };
        let session_id = session.session_id.clone();
        let peer_name = session.peer_name.clone();
        let (frames_tx, frames_rx) = watch::channel(None);
        let (stats_tx, stats_rx) = watch::channel(ControllerStats::default());
        let (alive_tx, alive_rx) = watch::channel(true);
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let stats = Arc::new(Mutex::new(StatsState::new()));
        let task = tokio::spawn(controller_task(
            session,
            video_tracks,
            frames_tx,
            stats_tx,
            stats,
            alive_tx,
            input_rx,
            shutdown_rx,
        ));
        Ok(Self {
            session_id,
            peer_name,
            frames: frames_rx,
            stats: stats_rx,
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

    /// 订阅每秒更新的 HUD 统计（fps / kbps / RTT / 是否视频轨）。
    pub fn stats(&self) -> watch::Receiver<ControllerStats> {
        self.stats.clone()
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

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
async fn controller_task(
    mut session: ControllerSession,
    video_tracks: Option<mpsc::UnboundedReceiver<Arc<dyn TrackRemote>>>,
    frames_tx: watch::Sender<Option<ReceivedFrame>>,
    stats_tx: watch::Sender<ControllerStats>,
    stats: Arc<Mutex<StatsState>>,
    alive_tx: watch::Sender<bool>,
    mut input_rx: mpsc::UnboundedReceiver<InputEvent>,
    mut shutdown_rx: oneshot::Receiver<()>,
) {
    let channel = session.channel.clone();
    let mut peer_states = session.take_connection_states();
    let mut assembler = FrameAssembler::new();
    let mut pending_meta: Option<(u32, u16, u16)> = None;
    let mut input_open = true;
    let mut channel_open = false;
    let mut ping_ticker = tokio::time::interval(Duration::from_secs(1));
    ping_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut stats_ticker = tokio::time::interval(Duration::from_secs(1));
    stats_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let video_task = video_tracks.map(|mut track_rx| {
        let frames_tx = frames_tx.clone();
        let stats = Arc::clone(&stats);
        tokio::spawn(async move {
            match track_rx.recv().await {
                Some(track) => {
                    tracing::info!("收到被控端视频轨，开始 H.264 解码");
                    if let Err(err) = video_loop(track, frames_tx, stats).await {
                        tracing::warn!(%err, "H.264 视频接收/解码任务结束");
                    }
                }
                None => tracing::debug!("视频轨通道关闭（被控端未提供视频轨）"),
            }
        })
    });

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
                        channel_open = true;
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
                                Ok(ControlMessage::Pong { ts }) => {
                                    let rtt = now_unix_ms().saturating_sub(ts) as u32;
                                    if let Ok(mut state) = stats.lock() {
                                        state.rtt_ms = rtt;
                                    }
                                    tracing::debug!(rtt_ms = rtt, "收到 pong");
                                }
                                Ok(_) => {}
                                Err(err) => tracing::debug!(%err, "无法解析文本消息"),
                            }
                        } else if let Some(frame) = assembler.push(&message.data) {
                            let meta = pending_meta.take().filter(|(seq, _, _)| *seq == frame.seq);
                            let (width, height) = meta.map(|(_, w, h)| (w, h)).unwrap_or((0, 0));
                            let seq = frame.seq;
                            let bytes = frame.jpeg.len();
                            let _ = frames_tx.send(Some(ReceivedFrame {
                                seq,
                                width,
                                height,
                                payload: FramePayload::Jpeg(Arc::new(frame.jpeg)),
                                encoded_bytes: bytes,
                            }));
                            if let Ok(mut state) = stats.lock() {
                                state.record_frame(Instant::now(), bytes, false);
                            }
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
                        let event_kind = event.kind();
                        match (ControlMessage::Input { event }).to_json() {
                            Ok(json) => {
                                if let Err(err) = channel.send_text(&json).await {
                                    tracing::warn!(%err, event = event_kind, "发送输入事件失败");
                                } else {
                                    tracing::debug!(event = event_kind, "已发送输入事件");
                                }
                            }
                            Err(err) => tracing::warn!(%err, "序列化输入事件失败"),
                        }
                    }
                    None => input_open = false,
                }
            }
            _ = ping_ticker.tick() => {
                if channel_open {
                    let ts = now_unix_ms();
                    if let Ok(json) = (ControlMessage::Ping { ts }).to_json() {
                        if channel.send_text(&json).await.is_err() {
                            channel_open = false;
                        }
                    }
                }
            }
            _ = stats_ticker.tick() => {
                let snapshot = match stats.lock() {
                    Ok(mut state) => {
                        state.recompute(Instant::now());
                        state.snapshot()
                    }
                    Err(_) => ControllerStats::default(),
                };
                let _ = stats_tx.send(snapshot);
            }
        }
    }
    if let Some(task) = video_task {
        task.abort();
    }
    let _ = alive_tx.send(false);
    tracing::info!("主控会话任务结束");
    session.close().await;
}

/// 持续读取远端 H.264 RTP 包、解包为 Annex-B 访问单元并用 OpenH264 解码为 RGB 帧。
async fn video_loop(
    track: Arc<dyn TrackRemote>,
    frames_tx: watch::Sender<Option<ReceivedFrame>>,
    stats: Arc<Mutex<StatsState>>,
) -> Result<()> {
    let mut decoder = LinuxH264Decoder::new().context("创建 OpenH264 解码器失败")?;
    let mut depacketizer = H264Packet::default();
    let mut access_unit = Vec::<u8>::new();
    let mut seq: u32 = 0;
    let media_ssrc = track.ssrcs().await.first().copied().unwrap_or(0);
    // 主动请求关键帧，缩短首个可解码画面的等待时间。
    let _ = track
        .write_rtcp(vec![Box::new(PictureLossIndication {
            sender_ssrc: 0,
            media_ssrc,
        })])
        .await;
    let mut pli_ticker = tokio::time::interval(Duration::from_secs(2));
    pli_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut decoded_any = false;

    loop {
        tokio::select! {
            event = track.poll() => {
                match event {
                    Some(TrackRemoteEvent::OnRtpPacket(packet)) => {
                        let marker = packet.header.marker;
                        match depacketizer.depacketize(&packet.payload) {
                            Ok(nal) if !nal.is_empty() => access_unit.extend_from_slice(&nal),
                            Ok(_) => {}
                            Err(err) => tracing::debug!(%err, "H.264 RTP 解包失败"),
                        }
                        if marker && !access_unit.is_empty() {
                            let bytes = std::mem::take(&mut access_unit);
                            let au_len = bytes.len();
                            match decoder.decode(&bytes) {
                                Ok(Some(rgb)) => {
                                    seq = seq.wrapping_add(1);
                                    let width = rgb.width;
                                    let height = rgb.height;
                                    let _ = frames_tx.send(Some(ReceivedFrame {
                                        seq,
                                        width,
                                        height,
                                        payload: FramePayload::Rgb(Arc::new(rgb)),
                                        encoded_bytes: au_len,
                                    }));
                                    if let Ok(mut state) = stats.lock() {
                                        state.record_frame(Instant::now(), au_len, true);
                                    }
                                    decoded_any = true;
                                }
                                Ok(None) => {}
                                Err(err) => {
                                    tracing::debug!(%err, "H.264 帧解码失败（等待关键帧）");
                                }
                            }
                        }
                    }
                    Some(TrackRemoteEvent::OnEnded) | None => {
                        tracing::info!("远端视频轨已结束");
                        break;
                    }
                    Some(_) => {}
                }
            }
            _ = pli_ticker.tick() => {
                if !decoded_any {
                    let _ = track
                        .write_rtcp(vec![Box::new(PictureLossIndication {
                            sender_ssrc: 0,
                            media_ssrc,
                        })])
                        .await;
                }
            }
        }
    }
    Ok(())
}
