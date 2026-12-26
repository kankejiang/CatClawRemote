//! Linux 被控端：通过局域网信令接受主控连接，优先推送 H.264 WebRTC 视频轨（OpenH264），
//! 主控 offer 不含视频时回退到 JPEG over DataChannel，并执行远端输入。

use crate::clipboard::X11Clipboard;
use crate::h264::{crop_to_multiple_of_16, video_dimensions, LinuxEncoderKind, LinuxVideoEncoder};
use crate::image::{encode_jpeg, scale_down};
use crate::privacy::LinuxPrivacyScreen;
use crate::protocol::{encode_frame_chunks, truncate_clipboard, ControlMessage};
use crate::terminal::UnixTerminalManager;
use crate::x11::X11Screen;
use anyhow::{Context, Result};
use base64::Engine as _;
use bytes::BytesMut;
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_core::{Platform, REDACTED_SECRET};
use mz_lan::frame_flow::FrameDeduper;
use mz_lan::{
    AdaptiveBitrate, FileReceiveConfig, FileReceiver, HostConfig, HostInfo, HostRuntime,
    HostSession, VideoSampleSender,
};
use std::sync::Arc;
use std::time::{Duration, Instant, Instant as StdInstant};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use webrtc::data_channel::{DataChannelEvent, RTCDataChannelMessage};
use webrtc::peer_connection::RTCPeerConnectionState;

fn create_h264_encoder(
    kind: LinuxEncoderKind,
    width: u16,
    height: u16,
    fps: u32,
    bitrate: u32,
) -> Result<LinuxVideoEncoder> {
    match LinuxVideoEncoder::new(kind, width, height, fps, bitrate) {
        Ok(encoder) => Ok(encoder),
        Err(err) if kind == LinuxEncoderKind::Vaapi => {
            tracing::warn!(%err, "VA-API 编码器初始化失败，回退 OpenH264 软件编码");
            LinuxVideoEncoder::new(LinuxEncoderKind::OpenH264, width, height, fps, bitrate)
        }
        Err(err) => Err(err),
    }
}

/// Linux 被控端运行参数。
#[derive(Clone)]
pub struct LinuxHostOptions {
    pub bind: String,
    pub device_id: String,
    pub password: String,
    pub name: String,
    /// 目标帧率（实际帧率受截屏、编码与背压限制）。
    pub fps: u32,
    /// 超过该宽度时按比例缩小后再编码；0 表示不缩放。
    pub max_width: u16,
    /// 编码质量 1–100（JPEG 质量 / H.264 目标码率档位）。
    pub quality: u8,
    /// H.264 编码器：OpenH264 软件或 Linux VA-API 硬件。
    pub encoder: LinuxEncoderKind,
    /// 设备长期 Ed25519 身份；`None` 时使用默认身份文件（持久化）。
    pub identity: Option<Arc<DeviceIdentity>>,
    /// 已配对主控记录；`None` 时使用默认配对记录文件。
    pub pairing: Option<PairingStore>,
    /// 是否要求终端交互确认主控连接请求（默认 `true`；`--auto-accept` 设为 `false`）。
    pub require_confirmation: bool,
    /// 直连模式：内置 WSS 网关监听地址（`Some` 时启用 TLS 自签证书 + 指纹固定；默认 `None` 为明文 `ws://`）。
    pub direct_bind: Option<String>,
    /// 直连模式 TLS 证书目录；`None` 时使用 `~/.config/catclaw-remote/direct-tls`。
    pub tls_cert_dir: Option<std::path::PathBuf>,
    /// 直连模式附加证书 SAN（域名/IP）。
    pub tls_extra_sans: Vec<String>,
    /// 文件接收目录（`Some` 时启用 `FileReceiver`：64KB 分块 + SHA-256 校验 + 断点续传）。
    pub file_transfer_dir: Option<std::path::PathBuf>,
    /// 会话期间是否在本地 X11 屏幕启用隐私屏（全屏黑色覆盖窗口，默认 `false`；`--privacy-screen` 开启）。
    pub privacy_screen: bool,
    /// 接收每个文件前是否在终端逐文件确认（默认 `true`；与 `require_confirmation` 一致，`--auto-accept` 时默认关闭，可用 `--file-confirm` 强制开启）。
    pub file_confirm: bool,
    /// 是否允许主控端打开远程终端（默认 `true`；`--no-terminal` 关闭）。
    pub terminal_enabled: bool,
}

impl std::fmt::Debug for LinuxHostOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinuxHostOptions")
            .field("bind", &self.bind)
            .field("device_id", &self.device_id)
            .field("password", &REDACTED_SECRET)
            .field("name", &self.name)
            .field("fps", &self.fps)
            .field("max_width", &self.max_width)
            .field("quality", &self.quality)
            .field("encoder", &self.encoder)
            .field("identity", &self.identity)
            .field("pairing", &self.pairing)
            .field("require_confirmation", &self.require_confirmation)
            .field("direct_bind", &self.direct_bind)
            .field("tls_cert_dir", &self.tls_cert_dir)
            .field("tls_extra_sans", &self.tls_extra_sans)
            .field("file_transfer_dir", &self.file_transfer_dir)
            .field("privacy_screen", &self.privacy_screen)
            .field("file_confirm", &self.file_confirm)
            .field("terminal_enabled", &self.terminal_enabled)
            .finish()
    }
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
            encoder: LinuxEncoderKind::OpenH264,
            identity: None,
            pairing: None,
            require_confirmation: true,
            direct_bind: None,
            tls_cert_dir: None,
            tls_extra_sans: Vec::new(),
            file_transfer_dir: None,
            privacy_screen: false,
            file_confirm: true,
            terminal_enabled: true,
        }
    }
}

/// Linux 直连模式默认 TLS 证书目录（`$XDG_CONFIG_HOME/catclaw-remote/direct-tls` 或
/// `~/.config/catclaw-remote/direct-tls`）。
fn default_direct_tls_cert_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        if !dir.trim().is_empty() {
            return std::path::PathBuf::from(dir)
                .join("catclaw-remote")
                .join("direct-tls");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return std::path::PathBuf::from(home)
                .join(".config")
                .join("catclaw-remote")
                .join("direct-tls");
        }
    }
    std::path::PathBuf::from(".mz-direct-tls")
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
        let host_config = HostConfig {
            bind: options.bind.clone(),
            device_id: options.device_id.clone(),
            password: options.password.clone(),
            name: options.name.clone(),
            platform: Platform::Linux,
            identity: options.identity.clone(),
            pairing: options.pairing.clone(),
            require_confirmation: options.require_confirmation,
        };
        let runtime = match &options.direct_bind {
            Some(direct_bind) => {
                let cert_dir = options
                    .tls_cert_dir
                    .clone()
                    .unwrap_or_else(default_direct_tls_cert_dir);
                HostRuntime::start_direct(
                    host_config,
                    direct_bind,
                    &cert_dir,
                    &options.tls_extra_sans,
                )
                .await?
            }
            None => HostRuntime::start(host_config).await?,
        };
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

/// 当前会话的串流参数（可由主控端 `Config` 消息动态修改）。
#[derive(Clone, Debug)]
struct SessionTuning {
    fps: u32,
    max_width: u16,
    quality: u8,
}

impl SessionTuning {
    fn from_options(options: &LinuxHostOptions) -> Self {
        Self {
            fps: options.fps.clamp(1, 60),
            max_width: options.max_width,
            quality: options.quality.clamp(1, 100),
        }
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis((1000 / self.fps.max(1) as u64).max(16))
    }

    fn apply_config(
        &mut self,
        fps: Option<u32>,
        max_width: Option<u16>,
        quality: Option<u8>,
    ) -> bool {
        let before = (self.fps, self.max_width, self.quality);
        if let Some(value) = fps {
            self.fps = value.clamp(1, 60);
        }
        if let Some(value) = max_width {
            self.max_width = value.min(3840);
        }
        if let Some(value) = quality {
            self.quality = value.clamp(1, 100);
        }
        before != (self.fps, self.max_width, self.quality)
    }
}

/// 画质档位质量 → H.264 目标码率（与 Windows 端一致）。
fn video_bitrate(tuning: &SessionTuning) -> u32 {
    ((tuning.quality as u32) * 40_000).clamp(600_000, 6_000_000)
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
    let initial_video_bitrate = video_bitrate(&SessionTuning::from_options(&options));
    loop {
        let session = match runtime
            .accept_session_with_video_bitrate(
                Duration::from_secs(24 * 3600),
                true,
                initial_video_bitrate,
            )
            .await
        {
            Ok(session) => session,
            Err(err) => {
                // 某个主控端在握手途中超时/断开不应让被控服务退出，继续等待下一次连接。
                tracing::warn!(error = %format!("{err:#}"), "接受主控会话失败，继续等待新连接");
                tokio::time::sleep(Duration::from_millis(300)).await;
                continue;
            }
        };
        let session_id = session.session_id.clone();
        let result = {
            let session_task = handle_session(&screen, &options, session);
            tokio::pin!(session_task);
            tokio::select! {
                res = &mut session_task => res,
                _ = runtime.reject_new_requests_while_busy() => {
                    Err(anyhow::anyhow!("会话期间忙碌响应任务意外退出"))
                }
            }
        };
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

/// 处理来自主控端的一条消息的结果。
#[derive(Default)]
struct HostReply {
    /// 收到新的有效 `frame_ack`。
    new_ack: bool,
    /// 需要回显的 `pong` 时间戳。
    pong_ts: Option<u64>,
    /// 主控端修改了串流参数，需要重建编码器/ticker。
    config_changed: bool,
    /// 文件传输控制消息（交由 `FileReceiver` 处理或回绝）。
    file_control: Option<ControlMessage>,
    /// 主控端发来的剪贴板文本（需写入 Linux CLIPBOARD 选区）。
    remote_clipboard: Option<String>,
    /// 主控端请求打开终端。
    terminal_open: Option<(u16, u16)>,
    /// 主控端终端输入（已解码）。
    terminal_input: Option<Vec<u8>>,
    /// 主控端终端 resize。
    terminal_resize: Option<(u16, u16)>,
    /// 主控端关闭终端。
    terminal_close: bool,
}

async fn poll_optional_channel(
    channel: Option<Arc<dyn webrtc::data_channel::DataChannel>>,
) -> Option<DataChannelEvent> {
    match channel {
        Some(channel) => channel.poll().await,
        None => std::future::pending().await,
    }
}

fn terminal_output_channel(
    open: bool,
    terminal: &Option<Arc<dyn webrtc::data_channel::DataChannel>>,
    control: &Arc<dyn webrtc::data_channel::DataChannel>,
) -> Arc<dyn webrtc::data_channel::DataChannel> {
    if open {
        terminal.clone().unwrap_or_else(|| control.clone())
    } else {
        control.clone()
    }
}

async fn send_terminal_message(
    dc: &Arc<dyn webrtc::data_channel::DataChannel>,
    message: ControlMessage,
) {
    match message.to_json() {
        Ok(json) => {
            if let Err(error) = dc.send_text(&json).await {
                tracing::warn!(%error, "发送终端消息失败");
            }
        }
        Err(error) => tracing::warn!(%error, "序列化终端消息失败"),
    }
}

async fn recv_optional_clipboard(
    rx: &mut Option<mpsc::UnboundedReceiver<String>>,
) -> Option<String> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn send_file_reply(dc: &Arc<dyn webrtc::data_channel::DataChannel>, reply: ControlMessage) {
    let kind = reply.kind();
    match reply.to_json() {
        Ok(json) => match dc.send_text(&json).await {
            Ok(()) => tracing::info!(kind, "已发送文件传输控制回复"),
            Err(err) => tracing::warn!(%err, kind, "发送文件传输控制回复失败"),
        },
        Err(err) => tracing::warn!(%err, kind, "序列化文件传输控制回复失败"),
    }
}

async fn handle_session(
    screen: &X11Screen,
    options: &LinuxHostOptions,
    mut session: HostSession,
) -> Result<()> {
    let dc = session.channel.clone();
    let mut terminal_channel = session.take_terminal_channel();
    let mut terminal_channel_open = false;
    let mut peer_states = session.take_connection_states();
    tracing::info!(
        session_id = %session.session_id,
        peer = %session.peer_name,
        "主控端已连接，等待 DataChannel 打开"
    );

    // 隐私屏（L9）：会话期间以全屏黑色覆盖窗口遮盖本地显示器，函数返回/Drop 时自动销毁恢复。
    let _privacy_screen = if options.privacy_screen {
        match LinuxPrivacyScreen::start() {
            Ok(privacy) => Some(privacy),
            Err(err) => {
                tracing::warn!(
                    error = %format!("{err:#}"),
                    "启用 Linux 隐私屏失败，继续无隐私屏会话"
                );
                None
            }
        }
    } else {
        None
    };

    let mut tuning = SessionTuning::from_options(options);
    let mut frame_interval = tuning.frame_interval();
    let mut ack_timeout = (frame_interval * 3).max(Duration::from_millis(500));
    let mut ticker = tokio::time::interval(frame_interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

    // 主控 offer 含视频媒体段时启用 H.264 视频轨；否则回退 JPEG over DataChannel。
    let video_sender = match session.video_sender().await {
        Ok(sender) => sender,
        Err(err) => {
            tracing::warn!(%err, "查询视频发送句柄失败，回退 JPEG over DataChannel");
            None
        }
    };
    let mut h264: Option<(LinuxVideoEncoder, VideoSampleSender)> = video_sender.and_then(|sender| {
        let (sw, sh) = screen.size();
        let (width, height) = video_dimensions(sw, sh, tuning.max_width);
        let bitrate = video_bitrate(&tuning);
        match create_h264_encoder(options.encoder, width, height, tuning.fps, bitrate) {
            Ok(encoder) => {
                tracing::info!(
                    width,
                    height,
                    fps = tuning.fps,
                    bitrate,
                    ssrc = sender.ssrc(),
                    payload_type = sender.payload_type(),
                encoder = encoder.name(),
                "Linux H.264 视频轨已就绪"
                );
                Some((encoder, sender))
            }
            Err(err) => {
            tracing::warn!(%err, encoder = ?options.encoder, "初始化 Linux H.264 编码器失败，回退 JPEG over DataChannel");
                None
            }
        }
    });
    let mut video_mode = h264.is_some();

    // 文件接收（T3.9）：按需创建 FileReceiver；后台等待 file DataChannel，避免阻塞未创建 file 通道的主控会话。
    let mut file_receiver = match &options.file_transfer_dir {
        Some(dir) => match FileReceiver::new(FileReceiveConfig::new(dir.clone())) {
            Ok(receiver) => {
                tracing::info!(
                    dir = %dir.display(),
                    "文件接收已启用（64KB 分块 + SHA-256 校验 + 断点续传）"
                );
                Some(receiver)
            }
            Err(err) => {
                tracing::warn!(
                    error = %format!("{err:#}"),
                    "初始化文件接收目录失败，文件传输禁用"
                );
                None
            }
        },
        None => None,
    };
    let pending_file = if file_receiver.is_some() {
        session.take_file_channel()
    } else {
        None
    };
    let pending_channel_rx = if file_receiver.is_some() && pending_file.is_none() {
        session.take_channel_receiver()
    } else {
        None
    };
    let (file_dc_tx, mut file_dc_rx) =
        mpsc::unbounded_channel::<Arc<dyn webrtc::data_channel::DataChannel>>();
    let mut file_dc_rx_open = false;
    if let Some(channel) = pending_file {
        let _ = file_dc_tx.send(channel);
        file_dc_rx_open = true;
    } else if let Some(mut channel_rx) = pending_channel_rx {
        file_dc_rx_open = true;
        tokio::spawn(async move {
            while let Some(channel) = channel_rx.recv().await {
                if channel
                    .label()
                    .await
                    .map(|label| label == "file")
                    .unwrap_or(false)
                {
                    let _ = file_dc_tx.send(channel);
                    break;
                }
            }
        });
    }
    let mut file_channel: Option<Arc<dyn webrtc::data_channel::DataChannel>> = None;

    // 剪贴板文本同步（T3.5/T4.4）：仅在当前会话内与本机 X11 CLIPBOARD 双向同步，不落盘、不记录内容。
    let (clipboard, mut local_clipboard_rx) = match X11Clipboard::start() {
        Ok((clipboard, rx)) => {
            tracing::info!("Linux 剪贴板文本同步已启用");
            (Some(clipboard), Some(rx))
        }
        Err(err) => {
            tracing::warn!(
                error = %format!("{err:#}"),
                "初始化 X11 剪贴板失败，剪贴板同步禁用"
            );
            (None, None)
        }
    };

    let terminal = UnixTerminalManager::new();
    let mut terminal_tick = tokio::time::interval(Duration::from_millis(40));
    terminal_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let mut adaptive = AdaptiveBitrate::new(video_bitrate(&tuning));
    let mut seen_gcc_updates: u64 = 0;
    let mut seen_rr_reports: u64 = 0;
    let mut gcc_announced = false;
    // 内容未变化的画面不再重复缩放/编码/发送（借鉴 Airhand 的按画面变化送帧）。
    let mut frame_dedupe = FrameDeduper::new();
    // 上一次成功写入 H.264 视频轨的时刻：跳帧后的下一帧据此算出与真实时间一致的 RTP 时长。
    let mut last_video_sample_at: Option<StdInstant> = None;
    // 上一次成功发送 JPEG 回退帧的时刻（用于静止画面的低频刷新，维持 frame_ack 看门狗）。
    let mut last_jpeg_sent_at: Option<Instant> = None;
    // 收到关键帧请求或重建编码器后，下一帧即使画面未变化也必须发送。
    let mut force_next_frame = false;
    let mut skipped_static_frames: u64 = 0;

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
                                if video_mode {
                                    tracing::info!("被控端 DataChannel 已打开，使用 H.264 视频轨推送 Linux 屏幕画面");
                                } else {
                                    tracing::info!("被控端 DataChannel 已打开，开始推送 JPEG 屏幕画面");
                                }
                                let (width, height) = screen.size();
                                let hello = ControlMessage::Hello { width, height }.to_json()?;
                                dc.send_text(&hello).await.context("发送 hello 失败")?;
                            }
                            Some(DataChannelEvent::OnMessage(message)) => {
                                let reply = handle_control_message(
                                    screen,
                                    message,
                                    &mut awaiting_ack,
                                    seq,
                                    &mut last_acked_seq,
                                    &mut tuning,
                                );
                                if reply.new_ack {
                                    last_ack_at = Instant::now();
                                }
                                if let Some(ts) = reply.pong_ts {
                                    let pong = ControlMessage::Pong { ts }.to_json()?;
                                    dc.send_text(&pong).await.context("发送 pong 失败")?;
                                }
                                if reply.config_changed {
                                    frame_interval = tuning.frame_interval();
                                    ack_timeout = (frame_interval * 3).max(Duration::from_millis(500));
                                    ticker = tokio::time::interval(frame_interval);
                                    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
                                    // 新编码器必须从关键帧重新开始，即使画面静止也要送一帧。
                                    frame_dedupe.reset();
                                    force_next_frame = true;
                                    tracing::info!(
                                        fps = tuning.fps,
                                        max_width = tuning.max_width,
                                        quality = tuning.quality,
                                        "已应用主控端串流配置"
                                    );
                                    if let Some((encoder, sender)) = h264.take() {
                                        drop(encoder);
                                        let (sw, sh) = screen.size();
                                        let (width, height) = video_dimensions(sw, sh, tuning.max_width);
                                        let bitrate = video_bitrate(&tuning);
        match create_h264_encoder(options.encoder, width, height, tuning.fps, bitrate) {
                                            Ok(new_encoder) => {
                                                tracing::info!(
                                                    width,
                                                    height,
                                                    fps = tuning.fps,
                                                    bitrate,
                                                    "已按新串流配置重建 Linux H.264 编码器"
                                                );
                                                adaptive = AdaptiveBitrate::new(bitrate);
                                                let stats = sender.bandwidth_stats();
                                                seen_gcc_updates = stats.estimate_updates;
                                                seen_rr_reports = stats.rr_reports;
                                                let now = StdInstant::now();
                                                if let Some(target) = stats.target_bps {
                                                    adaptive.observe_gcc(now, target);
                                                }
                                                if let Some(loss) = stats.rr_fraction_lost {
                                                    adaptive.observe_receiver_report(now, loss);
                                                }
                                                h264 = Some((new_encoder, sender));
                                            }
                                            Err(err) => {
                                                tracing::warn!(%err, "重建 Linux H.264 编码器失败，回退 JPEG over DataChannel");
                                                video_mode = false;
                                            }
                                        }
                                    }
                                }
                                if let Some(file_message) = reply.file_control {
                                    let kind = file_message.kind();
                                    if let Some(receiver) = file_receiver.as_mut() {
                                        // 逐文件确认（L11）：仅对校验合法的 offer（且当前无活动接收）提示终端 y/N。
                                        let mut user_rejected_id: Option<String> = None;
                                        if options.file_confirm && !receiver.is_active() {
                                            if let ControlMessage::FileOffer {
                                                id,
                                                name,
                                                size,
                                                sha256,
                                            } = &file_message
                                            {
                                                if mz_core::file::validate_file_offer(
                                                    id, name, *size, sha256,
                                                )
                                                .is_ok()
                                                    && !mz_lan::prompt_file_confirmation(name, *size)
                                                        .await
                                                {
                                                    user_rejected_id =
                                                        Some(id.chars().take(64).collect());
                                                }
                                            }
                                        }
                                        if let Some(id) = user_rejected_id {
                                            tracing::info!(kind, "用户拒绝接收远端文件");
                                            send_file_reply(
                                                &dc,
                                                ControlMessage::FileReject {
                                                    id,
                                                    reason: "user_rejected".to_string(),
                                                },
                                            )
                                            .await;
                                        } else if let Some(response) = receiver.on_control(file_message)
                                        {
                                            send_file_reply(&dc, response).await;
                                        }
                                    } else if let ControlMessage::FileOffer { id, .. } = file_message {
                                        tracing::info!(kind, "文件传输未启用，拒绝 file_offer");
                                        send_file_reply(
                                            &dc,
                                            ControlMessage::FileReject {
                                                id: id.chars().take(64).collect(),
                                                reason: "file_transfer_disabled".to_string(),
                                            },
                                        )
                                        .await;
                                    } else {
                                        tracing::debug!(kind, "忽略文件传输控制消息（未启用文件接收）");
                                    }
                                }
                                if let Some(text) = reply.remote_clipboard {
                                    if let Some(clipboard) = clipboard.as_ref() {
                                        let chars = text.chars().count();
                                        clipboard.set_text(text);
                                        tracing::info!(chars, "已应用主控端剪贴板文本到 Linux CLIPBOARD");
                                    }
                                }
                                if let Some((cols, rows)) = reply.terminal_open {
                                    let target = terminal_output_channel(
                                        terminal_channel_open,
                                        &terminal_channel,
                                        &dc,
                                    );
                                    if !options.terminal_enabled {
                                        send_terminal_message(
                                            &target,
                                            ControlMessage::TerminalExit {
                                                code: None,
                                                error: Some("远程终端已被被控端禁用".to_string()),
                                            },
                                        )
                                        .await;
                                    } else {
                                        match terminal.open(cols, rows) {
                                        Ok(()) => {
                                            send_terminal_message(
                                                &target,
                                                ControlMessage::TerminalOpened {
                                                    cols,
                                                    rows,
                                                    backend: Some("pty".to_string()),
                                                },
                                            )
                                            .await;
                                        }
                                        Err(error) => {
                                            send_terminal_message(
                                                &target,
                                                ControlMessage::TerminalExit {
                                                    code: None,
                                                    error: Some(format!("{error:#}")),
                                                },
                                            )
                                            .await;
                                        }
                                        }
                                    }
                                }
                                if let Some(data) = reply.terminal_input {
                                    if let Err(error) = terminal.write(&data) {
                                        tracing::warn!(%error, "写入 Linux pty 失败");
                                        terminal.close();
                                        let target = terminal_output_channel(
                                            terminal_channel_open,
                                            &terminal_channel,
                                            &dc,
                                        );
                                        send_terminal_message(
                                            &target,
                                            ControlMessage::TerminalExit {
                                                code: None,
                                                error: Some(format!("{error:#}")),
                                            },
                                        )
                                        .await;
                                    }
                                }
                                if let Some((cols, rows)) = reply.terminal_resize {
                                    if let Err(error) = terminal.resize(cols, rows) {
                                        tracing::debug!(%error, "调整 Linux pty 尺寸失败");
                                    }
                                }
                                if reply.terminal_close {
                                    terminal.close();
                                    let target = terminal_output_channel(
                                        terminal_channel_open,
                                        &terminal_channel,
                                        &dc,
                                    );
                                    send_terminal_message(
                                        &target,
                                        ControlMessage::TerminalExit {
                                            code: None,
                                            error: None,
                                        },
                                    )
                                    .await;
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
                    event = poll_optional_channel(terminal_channel.clone()) => {
                        match event {
                            Some(DataChannelEvent::OnOpen) => {
                                terminal_channel_open = true;
                                tracing::debug!("终端 DataChannel 已打开");
                            }
                            Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                                let text = String::from_utf8_lossy(&message.data);
                                match ControlMessage::from_json(&text) {
                                    Ok(ControlMessage::TerminalInput { data }) => {
                                        match base64::engine::general_purpose::STANDARD.decode(data) {
                                            Ok(bytes) => {
                                                if let Err(error) = terminal.write(&bytes) {
                                                    tracing::warn!(%error, "写入 Linux pty 失败");
                                                    terminal.close();
                                                    let target = terminal_channel
                                                        .clone()
                                                        .unwrap_or_else(|| dc.clone());
                                                    send_terminal_message(
                                                        &target,
                                                        ControlMessage::TerminalExit {
                                                            code: None,
                                                            error: Some(format!("{error:#}")),
                                                        },
                                                    )
                                                    .await;
                                                }
                                            }
                                            Err(error) => {
                                                tracing::debug!(%error, "终端输入 base64 解码失败");
                                            }
                                        }
                                    }
                                    Ok(ControlMessage::TerminalResize { cols, rows }) => {
                                        if let Err(error) = terminal.resize(cols, rows) {
                                            tracing::debug!(%error, "调整 Linux pty 尺寸失败");
                                        }
                                    }
                                    Ok(ControlMessage::TerminalClose) => {
                                        terminal.close();
                                        let target = terminal_channel
                                            .clone()
                                            .unwrap_or_else(|| dc.clone());
                                        send_terminal_message(
                                            &target,
                                            ControlMessage::TerminalExit {
                                                code: None,
                                                error: None,
                                            },
                                        )
                                        .await;
                                    }
                                    Ok(_) => tracing::debug!("忽略终端通道非终端消息"),
                                    Err(error) => tracing::debug!(%error, "无法解析终端通道消息"),
                                }
                            }
                            Some(DataChannelEvent::OnClose) | None => {
                                terminal_channel_open = false;
                                terminal_channel = None;
                                tracing::debug!("终端 DataChannel 已关闭，输出回退 control");
                            }
                            Some(DataChannelEvent::OnError) => {
                                tracing::warn!("终端 DataChannel 报告错误");
                            }
                            _ => {}
                        }
                    }
                    incoming_file = file_dc_rx.recv(), if file_dc_rx_open => {
                        match incoming_file {
                            Some(channel) => {
                                tracing::info!("文件 DataChannel 已就绪，开始处理文件分块");
                                file_channel = Some(channel);
                            }
                            None => tracing::debug!("文件 DataChannel 接收端已关闭"),
                        }
                        file_dc_rx_open = false;
                    }
                    file_event = poll_optional_channel(file_channel.clone()) => {
                        match file_event {
                            Some(DataChannelEvent::OnOpen) => tracing::debug!("文件 DataChannel 已打开"),
                            Some(DataChannelEvent::OnMessage(message)) if !message.is_string => {
                                if let Some(receiver) = file_receiver.as_mut() {
                                    if let Some(response) = receiver.on_chunk(&message.data) {
                                        send_file_reply(&dc, response).await;
                                    }
                                }
                            }
                            Some(DataChannelEvent::OnMessage(_)) => {}
                            Some(DataChannelEvent::OnClose) | None => {
                                tracing::debug!("文件 DataChannel 已关闭");
                                file_channel = None;
                            }
                            _ => {}
                        }
                    }
                    Some(text) = recv_optional_clipboard(&mut local_clipboard_rx) => {
                        if opened {
                            let outbound = truncate_clipboard(&text);
                            if !outbound.is_empty() {
                                match (ControlMessage::Clipboard { text: outbound.clone() }).to_json() {
                                    Ok(json) => {
                                        if let Err(err) = dc.send_text(&json).await {
                                            tracing::warn!(%err, "发送剪贴板文本失败");
                                        } else {
                                            tracing::info!(
                                                chars = outbound.chars().count(),
                                                "已发送 Linux 剪贴板文本到主控端"
                                            );
                                        }
                                    }
                                    Err(err) => tracing::warn!(%err, "序列化剪贴板文本失败"),
                                }
                            }
                        }
                    }
                    _ = terminal_tick.tick() => {
                        if !opened {
                            continue;
                        }
                        if terminal.has_pending_output() {
                            let bytes = terminal.drain_output_chunk(32 * 1024);
                            if !bytes.is_empty() {
                                let message = ControlMessage::TerminalOutput {
                                    data: base64::engine::general_purpose::STANDARD.encode(bytes),
                                };
                                let target = terminal_output_channel(
                                    terminal_channel_open,
                                    &terminal_channel,
                                    &dc,
                                );
                                send_terminal_message(&target, message).await;
                            }
                        }
                        if let Ok(Some(code)) = terminal.poll_exit() {
                            let message = ControlMessage::TerminalExit {
                                code: Some(code),
                                error: None,
                            };
                            let target = terminal_output_channel(
                                terminal_channel_open,
                                &terminal_channel,
                                &dc,
                            );
                            send_terminal_message(&target, message).await;
                            terminal.close();
                        }
                    }
                    _ = ticker.tick() => {
                        if !opened {
                            continue;
                        }
                        if let Some((encoder, sender)) = h264.as_mut() {
                            // H.264 视频轨：不走 JPEG 的 frame_ack 背压，按帧间隔编码推送。
                            // 主控端通过 RTCP PLI/FIR 请求关键帧时，让下一帧强制输出 IDR，并且
                            // 即使画面静止也强制发送一次（否则对端丢包后无法恢复）。
                            let mut force_frame = force_next_frame;
                            if sender.take_keyframe_request() {
                                encoder.request_key_frame();
                                force_frame = true;
                                force_next_frame = true;
                            }
                            let now = StdInstant::now();
                            let stats = sender.bandwidth_stats();
                            if stats.estimate_updates != seen_gcc_updates {
                                seen_gcc_updates = stats.estimate_updates;
                                if let Some(target) = stats.target_bps {
                                    if !gcc_announced {
                                        gcc_announced = true;
                                        tracing::info!(
                                            target_bps = target,
                                            twcc_feedback_packets = stats.twcc_feedback_packets,
                                            "收到 TWCC/GCC 带宽估计，启用 Linux H.264 码率自适应"
                                        );
                                    } else {
                                        tracing::debug!(
                                            target_bps = target,
                                            updates = stats.estimate_updates,
                                            "GCC 带宽估计更新"
                                        );
                                    }
                                    adaptive.observe_gcc(now, target);
                                }
                            }
                            if stats.rr_reports != seen_rr_reports {
                                seen_rr_reports = stats.rr_reports;
                                if let Some(loss) = stats.rr_fraction_lost {
                                    adaptive.observe_receiver_report(now, loss);
                                }
                            }
                            if let Some(change) = adaptive.tick(now) {
                                let previous = encoder.bitrate();
                                let applied = encoder.set_bitrate(change.bitrate_bps);
                                tracing::info!(
                                    previous_bitrate = previous,
                                    bitrate = applied,
                                    reason = change.reason,
                                    base_bitrate = adaptive.base_bps(),
                                    gcc_target = stats.target_bps,
                                    gcc_updates = stats.estimate_updates,
                                    rr_fraction_lost = stats.rr_fraction_lost,
                                    "码率自适应调整 Linux H.264 目标码率"
                                );
                            }
                            let started = StdInstant::now();
                            let full = screen.capture().context("捕获屏幕失败")?;
                            if !force_frame && !frame_dedupe.is_new(&full) {
                                skipped_static_frames += 1;
                                if skipped_static_frames == 1 {
                                    tracing::debug!(
                                        "画面未变化，跳过缩放/编码/发送（画面变化或关键帧请求时恢复）"
                                    );
                                }
                                continue;
                            }
                            let scaled_storage;
                            let scaled = if tuning.max_width == 0 {
                                &full
                            } else {
                                scaled_storage = scale_down(&full, tuning.max_width);
                                &scaled_storage
                            };
                            let aligned = crop_to_multiple_of_16(scaled)?;
                            let encoded = encoder.encode(&aligned)?;
                            if !encoded.is_empty() {
                                // duration 推进 RTP 时间戳：用距上一次成功样本的真实间隔，静止跳帧后
                                // 时间戳仍与墙上时钟对齐（接收端音画同步/抖动缓冲不误判）。
                                let sample_now = StdInstant::now();
                                let sample_duration = last_video_sample_at
                                    .map(|at| sample_now.saturating_duration_since(at))
                                    .unwrap_or(frame_interval)
                                    .max(Duration::from_millis(1));
                                let write_started = StdInstant::now();
                                let write_result = sender.write_h264(&encoded, sample_duration).await;
                                let write_elapsed = write_started.elapsed();
                                adaptive.observe_send_time(StdInstant::now(), write_elapsed, frame_interval);
                                match write_result {
                                    Ok(()) => {
                                        frame_dedupe.mark_sent(full);
                                        last_video_sample_at = Some(sample_now);
                                        force_next_frame = false;
                                        sent_frames += 1;
                                        if skipped_static_frames > 0 {
                                            tracing::debug!(
                                                skipped_static_frames,
                                                "画面恢复变化，重新开始发送 Linux H.264 视频"
                                            );
                                            skipped_static_frames = 0;
                                        }
                                        if sent_frames == 1 {
                                            tracing::info!(
                                                width = encoder.dimensions().0,
                                                height = encoder.dimensions().1,
                                                bytes = encoded.len(),
                                                "已发送首帧 Linux H.264 视频（含 SPS/PPS/IDR）"
                                            );
                                        }
                                        tracing::debug!(
                                            bytes = encoded.len(),
                                            elapsed_ms = started.elapsed().as_millis(),
                                            write_ms = write_elapsed.as_millis(),
                                            sent_frames,
                                            "已发送 Linux H.264 视频帧"
                                        );
                                    }
                                    Err(err) => tracing::warn!(%err, "写入 Linux H.264 视频样本失败"),
                                }
                            }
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
                        // 画面未变化时跳过 JPEG 编码/发送；每 5 秒补发一帧维持 frame_ack 看门狗与对端刷新。
                        let recently_sent = last_jpeg_sent_at
                            .is_some_and(|at| at.elapsed() < Duration::from_secs(5));
                        if recently_sent && !frame_dedupe.is_new(&full) {
                            continue;
                        }
                        let scaled_storage;
                        let scaled = if tuning.max_width == 0 {
                            &full
                        } else {
                            scaled_storage = scale_down(&full, tuning.max_width);
                            &scaled_storage
                        };
                        let jpeg = encode_jpeg(scaled, tuning.quality.clamp(1, 100))?;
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
                        // 所有 scaled 借用结束后再更新静止画面的比较基准与刷新时刻。
                        frame_dedupe.mark_sent(full);
                        last_jpeg_sent_at = Some(Instant::now());
                    }
                }
    }
    terminal.close();
    Ok(())
}

/// 处理来自主控端的一条消息。
///
/// 接受 `last_acked_seq < seq <= last_sent_seq` 的确认，这样单帧确认丢失或
/// 迟到后不会因为序号错位而永久失配；只要确认号不小于当前等待帧号就解除等待。
fn handle_control_message(
    screen: &X11Screen,
    message: RTCDataChannelMessage,
    awaiting_ack: &mut Option<(u32, Instant)>,
    last_sent_seq: u32,
    last_acked_seq: &mut u32,
    tuning: &mut SessionTuning,
) -> HostReply {
    let mut reply = HostReply::default();
    if !message.is_string {
        return reply;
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
            reply.new_ack = is_new;
        }
        Ok(ControlMessage::Input { event }) => {
            if let Err(err) = screen.apply_input(&event) {
                tracing::warn!(%err, event = event.kind(), "应用远端输入事件失败");
            } else {
                tracing::debug!(event = event.kind(), "已应用远端输入事件");
            }
        }
        Ok(ControlMessage::Ping { ts }) => {
            reply.pong_ts = Some(ts);
        }
        Ok(ControlMessage::Config {
            fps,
            max_width,
            quality,
        }) => {
            reply.config_changed = tuning.apply_config(fps, max_width, quality);
        }
        Ok(ControlMessage::Clipboard { text }) => {
            if !text.is_empty() {
                reply.remote_clipboard = Some(truncate_clipboard(&text));
            }
        }
        Ok(ControlMessage::TerminalOpen { cols, rows }) => {
            reply.terminal_open = Some((cols, rows));
        }
        Ok(ControlMessage::TerminalInput { data }) => {
            match base64::engine::general_purpose::STANDARD.decode(data) {
                Ok(bytes) => reply.terminal_input = Some(bytes),
                Err(err) => tracing::debug!(%err, "终端输入 base64 解码失败"),
            }
        }
        Ok(ControlMessage::TerminalResize { cols, rows }) => {
            reply.terminal_resize = Some((cols, rows));
        }
        Ok(ControlMessage::TerminalClose) => {
            reply.terminal_close = true;
        }
        Ok(
            message @ (ControlMessage::FileOffer { .. }
            | ControlMessage::FileAccept { .. }
            | ControlMessage::FileReject { .. }
            | ControlMessage::FileComplete { .. }
            | ControlMessage::FileCancel { .. }
            | ControlMessage::FileResult { .. }),
        ) => {
            reply.file_control = Some(message);
        }
        Ok(other) => {
            tracing::debug!(kind = other.kind(), "忽略非主机侧控制消息");
        }
        Err(err) => {
            tracing::debug!(%err, "无法解析文本消息");
        }
    }
    reply
}
