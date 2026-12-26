//! `flutter_rust_bridge` 暴露给 Flutter Desktop 的 Rust API（T4.2）。
//!
//! 会话引擎在独立 Tokio 运行时中运行真实 `mz-lan` 主控会话：通过事件流向 Dart 汇报连接进度、
//! 已连接信息（SAS/配对状态）、最新帧通知、统计与错误/关闭；`read_latest_frame` 读取最新
//! JPEG 回退帧或 OpenH264 软件解码后的 RGBA 帧；`send_input` 将 Dart 输入事件转发至控制 DataChannel。

use crate::frb_generated::StreamSink;
use anyhow::Result;
use base64::Engine as _;
#[cfg(windows)]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use flutter_rust_bridge::frb;
#[cfg(windows)]
use mz_core::audio::{OpusAudioDecoder, OPUS_CHANNELS, OPUS_SAMPLE_RATE};
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::{now_unix_ms, PairingStore};
use mz_core::stream::{truncate_clipboard, ControlMessage, FrameAssembler, InputEvent};
use mz_core::{Platform, PROTOCOL_VERSION};
use mz_lan::{connect_session_with_media, ControllerConfig, FileTransferControl};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtp::codec::h264::H264Packet;
use rtc::rtp::packetizer::Depacketizer;
use rtc::rtp_transceiver::rtp_sender::RtpCodecKind;
use std::collections::HashMap;
#[cfg(windows)]
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};
use tokio::time::MissedTickBehavior;
use webrtc::data_channel::DataChannelEvent;
use webrtc::media_stream::track_remote::TrackRemoteEvent;
use webrtc::peer_connection::RTCPeerConnectionState;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(45);
const FILE_SEND_TIMEOUT: Duration = Duration::from_secs(120);

/// 文件发送结果（T4.8 / L11）。
#[derive(Debug, Clone)]
pub struct FfiFileSendResult {
    pub file_id: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// 从接收端断点（字节偏移）开始发送的起点；0 表示从头传输。
    pub resumed_from: u64,
    pub chunks_sent: u64,
}

/// FFI 应用信息（T4.2）。
#[derive(Debug, Clone)]
pub struct FfiAppInfo {
    pub name: String,
    pub version: String,
    pub protocol_version: String,
    pub platform: String,
    pub capabilities: Vec<String>,
}

/// 连接请求（设备码或已解析域名直连均使用同一入口）。
#[derive(Clone)]
pub struct FfiConnectRequest {
    pub ws_url: String,
    pub device_id: String,
    pub password: String,
    pub controller_name: String,
    pub enable_video: bool,
    pub enable_audio: bool,
    /// 直连 `wss://` 时固定校验的证书 SHA-256 指纹（可带冒号分隔）。
    pub tls_fingerprint: Option<String>,
    /// 主控端身份文件路径；为空时使用默认身份文件。
    pub identity_path: Option<String>,
    /// 主控端配对记录路径；为空时使用默认配对记录文件。
    pub pairing_path: Option<String>,
}

impl std::fmt::Debug for FfiConnectRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FfiConnectRequest")
            .field("ws_url", &self.ws_url)
            .field("device_id", &self.device_id)
            .field("password", &mz_core::REDACTED_SECRET)
            .field("controller_name", &self.controller_name)
            .field("enable_video", &self.enable_video)
            .field("enable_audio", &self.enable_audio)
            .field("tls_fingerprint", &self.tls_fingerprint)
            .field("identity_path", &self.identity_path)
            .field("pairing_path", &self.pairing_path)
            .finish()
    }
}

/// 会话事件（`kind`：`connecting` / `connected` / `info` / `frame` / `stats` / `clipboard` / `file_progress` / `error` / `closed`）。
#[derive(Debug, Clone)]
pub struct FfiSessionEvent {
    pub kind: String,
    pub session_id: String,
    pub step: u32,
    pub label: String,
    /// 主控收到的远端剪贴板纯文本（仅 `kind == "clipboard"` 时非空，不写入日志）。
    pub clipboard: String,
    /// 文件传输进度（仅 `kind == "file_progress"` 时有效）：文件 ID、已发送/总字节数与已发送分块数。
    pub file_id: String,
    pub file_sent_bytes: u64,
    pub file_total_bytes: u64,
    pub file_chunks_sent: u64,
    /// 终端事件（`terminal_opened`/`terminal_output`/`terminal_exit`）。
    pub terminal_data: Vec<u8>,
    pub terminal_backend: String,
    pub terminal_error: String,
    pub terminal_exit_code: Option<i32>,
    pub terminal_cols: u16,
    pub terminal_rows: u16,
    /// 本地光标模式（`cursor`/`cursor_shape` 事件）。
    pub cursor_x: f64,
    pub cursor_y: f64,
    pub cursor_visible: bool,
    pub cursor_shape_width: u16,
    pub cursor_shape_height: u16,
    pub cursor_hot_x: u16,
    pub cursor_hot_y: u16,
    pub cursor_rgba: Vec<u8>,
    pub peer_name: String,
    pub device_id: String,
    pub sas_code: String,
    pub peer_trusted: bool,
    pub video: bool,
    pub audio: bool,
    pub rtt_ms: u32,
    pub bitrate_kbps: u32,
    pub fps: u32,
    pub loss_percent: f64,
    pub frames: u64,
    pub frame_seq: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    pub frame_bytes: u32,
    pub frame_format: String,
    pub encrypted: bool,
    pub path: String,
}

/// 最新画面帧（`handle` 为帧序号派生的当前帧缓冲区句柄；`format` 为 `jpeg` 或 `rgba`）。
#[derive(Debug, Clone)]
pub struct FfiFrame {
    pub handle: u64,
    pub seq: u32,
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub bytes: Vec<u8>,
    pub encoded_bytes: u64,
}

/// 输入事件（坐标归一化到被控屏幕 0.0–1.0；`kind`：`mouse_move`/`mouse_button`/`wheel`/`key`）。
#[derive(Debug, Clone)]
pub struct FfiInputEvent {
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub button: u8,
    pub down: bool,
    pub dx: f64,
    pub dy: f64,
    /// X11 keysym（例如 `0x0061` = a，`0xff1b` = Escape）。
    pub keysym: u32,
}

fn current_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Linux
    }
}

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::new().expect("创建 FFI Tokio 运行时失败"))
}

fn sessions() -> &'static Mutex<HashMap<String, Arc<SessionEntry>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Arc<SessionEntry>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// 初始化 Rust FFI 层并返回能力信息（幂等、同步）。
#[frb(sync)]
pub fn init_app() -> FfiAppInfo {
    FfiAppInfo {
        name: "猫爪远程 Rust FFI".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        protocol_version: PROTOCOL_VERSION.to_string(),
        platform: current_platform().as_str().to_string(),
        capabilities: vec![
            "datachannel".to_string(),
            "jpeg-fallback".to_string(),
            "h264-decode-rgba".to_string(),
            "platform-texture".to_string(),
            "file-transfer".to_string(),
            "clipboard".to_string(),
            "input".to_string(),
            "event-stream".to_string(),
        ],
    }
}

/// 启动真实主控会话并以事件流返回进度、帧通知、统计与关闭事件。
///
/// Dart 侧生成 `Stream<FfiSessionEvent>`；事件中的 `session_id` 用于后续
/// `read_latest_frame` / `send_input` / `close_session`。
pub fn connect_session(request: FfiConnectRequest, sink: StreamSink<FfiSessionEvent>) {
    let rt = runtime();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<FfiSessionEvent>();
    if let Err(error) = start_session_engine(rt, request, event_tx.clone()) {
        let mut ev = base_event("error", "");
        ev.label = error;
        let _ = event_tx.send(ev);
        let mut closed = base_event("closed", "");
        closed.label = "连接未启动".to_string();
        let _ = event_tx.send(closed);
    }
    rt.spawn(async move {
        while let Some(event) = event_rx.recv().await {
            if sink.add(event).is_err() {
                break;
            }
        }
    });
}

/// 发送输入事件到已连接会话（同步 FFI 调用）。
#[frb(sync)]
pub fn send_input(session_id: String, input: FfiInputEvent) -> Result<(), String> {
    let event = convert_input(&input)?;
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| format!("会话不存在: {session_id}"))?;
    if !entry.shared.channel_open.load(Ordering::Acquire) {
        return Err("控制数据通道尚未打开".to_string());
    }
    entry
        .shared
        .input_tx
        .send(event)
        .map_err(|_| "会话输入通道已关闭".to_string())
}

/// 发送剪贴板纯文本到被控端（T3.5/T4.4；单条上限 8000 UTF-16 码元，经控制 DataChannel）。
#[frb(sync)]
pub fn send_clipboard(session_id: String, text: String) -> Result<(), String> {
    let text = truncate_clipboard(&text);
    if text.is_empty() {
        return Err("剪贴板文本为空".to_string());
    }
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| format!("会话不存在: {session_id}"))?;
    if !entry.shared.channel_open.load(Ordering::Acquire) {
        return Err("控制数据通道尚未打开".to_string());
    }
    entry
        .clipboard_tx
        .send(text)
        .map_err(|_| "会话剪贴板通道已关闭".to_string())
}

fn send_terminal_command(session_id: &str, command: TerminalCommand) -> Result<(), String> {
    let entry = lock(sessions())
        .get(session_id)
        .cloned()
        .ok_or_else(|| format!("会话不存在: {session_id}"))?;
    if !entry.shared.channel_open.load(Ordering::Acquire) {
        return Err("控制数据通道尚未打开".to_string());
    }
    entry
        .terminal_tx
        .send(command)
        .map_err(|_| "会话终端通道已关闭".to_string())
}

/// 打开远程终端（Windows 被控端优先 ConPTY，失败回退 PowerShell 管道）。
#[frb(sync)]
pub fn open_terminal(session_id: String, cols: u16, rows: u16) -> Result<(), String> {
    if cols == 0 || rows == 0 || cols > 500 || rows > 300 {
        return Err("终端尺寸无效".to_string());
    }
    send_terminal_command(&session_id, TerminalCommand::Open { cols, rows })
}

/// 发送终端输入字节（UTF-8 文本或控制字节）。
#[frb(sync)]
pub fn send_terminal_input(session_id: String, data: Vec<u8>) -> Result<(), String> {
    if data.is_empty() {
        return Ok(());
    }
    send_terminal_command(&session_id, TerminalCommand::Input(data))
}

/// 调整远程终端尺寸。
#[frb(sync)]
pub fn resize_terminal(session_id: String, cols: u16, rows: u16) -> Result<(), String> {
    if cols == 0 || rows == 0 || cols > 500 || rows > 300 {
        return Err("终端尺寸无效".to_string());
    }
    send_terminal_command(&session_id, TerminalCommand::Resize { cols, rows })
}

/// 关闭远程终端。
#[frb(sync)]
pub fn close_terminal(session_id: String) -> Result<(), String> {
    send_terminal_command(&session_id, TerminalCommand::Close)
}

/// 请求被控端改用本地光标模式（主控端绘制光标并接收 `cursor`/`cursor_shape`）。
#[frb(sync)]
pub fn set_local_cursor(session_id: String, enabled: bool) -> Result<(), String> {
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| format!("会话不存在: {session_id}"))?;
    if !entry.shared.channel_open.load(Ordering::Acquire) {
        return Err("控制数据通道尚未打开".to_string());
    }
    entry
        .cursor_mode_tx
        .send(enabled)
        .map_err(|_| "会话光标模式通道已关闭".to_string())
}

/// 静音/恢复当前会话的远端音频（不影响音频轨或视频）。
#[frb(sync)]
pub fn set_audio_muted(session_id: String, muted: bool) -> Result<(), String> {
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| format!("会话不存在: {session_id}"))?;
    entry.shared.audio_muted.store(muted, Ordering::Release);
    Ok(())
}

/// 设置当前会话远端音频音量（0–100，100 为原始音量）。
#[frb(sync)]
pub fn set_audio_volume(session_id: String, volume: u32) -> Result<(), String> {
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| format!("会话不存在: {session_id}"))?;
    entry
        .shared
        .audio_volume
        .store(volume.min(100), Ordering::Release);
    Ok(())
}

/// 主动关闭会话（发送 `session_end` 并释放资源）。
#[frb(sync)]
pub fn close_session(session_id: String) {
    let entry = lock(sessions()).remove(&session_id);
    if let Some(entry) = entry {
        entry.shared.channel_open.store(false, Ordering::Release);
        if let Some(tx) = lock(&entry.shutdown).take() {
            let _ = tx.send(());
        }
    }
}

/// 读取会话最新一帧（JPEG 回退帧或原始 H.264 访问单元）；无帧或会话不存在返回 `None`。
#[frb(sync)]
pub fn read_latest_frame(session_id: String) -> Option<FfiFrame> {
    let entry = lock(sessions()).get(&session_id).cloned()?;
    let stored = lock(&entry.shared.latest_frame).clone()?;
    Some(FfiFrame {
        handle: stored.handle,
        seq: stored.seq,
        width: stored.width,
        height: stored.height,
        format: stored.format,
        encoded_bytes: stored.bytes.len() as u64,
        bytes: stored.bytes,
    })
}

#[derive(Clone)]
struct StoredFrame {
    handle: u64,
    seq: u32,
    width: u32,
    height: u32,
    format: String,
    bytes: Vec<u8>,
}

/// 原生平台纹理拉取最新 RGBA 帧的结果（供 [`crate::c_api`] 映射为 C 返回码）。
pub(crate) enum FrameCopyOutcome {
    Copied {
        width: u32,
        height: u32,
        seq: u32,
        bytes: usize,
    },
    NoFrame,
    BufferTooSmall {
        width: u32,
        height: u32,
        seq: u32,
        required: usize,
    },
}

/// 将指定会话最新 RGBA 帧拷贝到 `dst`（供 C ABI 平台纹理回调使用）。
pub(crate) fn copy_latest_rgba_into(session_id: &str, dst: &mut [u8]) -> FrameCopyOutcome {
    let Some(entry) = lock(sessions()).get(session_id).cloned() else {
        return FrameCopyOutcome::NoFrame;
    };
    let stored = lock(&entry.shared.latest_frame);
    let Some(frame) = stored.as_ref() else {
        return FrameCopyOutcome::NoFrame;
    };
    if frame.format != "rgba" || frame.bytes.is_empty() {
        return FrameCopyOutcome::NoFrame;
    }
    let required = frame.bytes.len();
    if dst.len() < required {
        return FrameCopyOutcome::BufferTooSmall {
            width: frame.width,
            height: frame.height,
            seq: frame.seq,
            required,
        };
    }
    dst[..required].copy_from_slice(&frame.bytes);
    FrameCopyOutcome::Copied {
        width: frame.width,
        height: frame.height,
        seq: frame.seq,
        bytes: required,
    }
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

    fn recompute(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.window_start).as_secs_f32();
        if elapsed < 1.0 {
            return;
        }
        self.fps = self.window_frames as f32 / elapsed;
        self.kbps = ((self.window_bytes as f64 * 8.0 / 1000.0) / elapsed as f64).round() as u32;
        self.window_start = now;
        self.window_frames = 0;
        self.window_bytes = 0;
    }
}

struct SessionShared {
    channel_open: AtomicBool,
    audio_muted: Arc<AtomicBool>,
    audio_volume: Arc<AtomicU32>,
    latest_frame: Mutex<Option<StoredFrame>>,
    input_tx: mpsc::UnboundedSender<InputEvent>,
    stats: Mutex<StatsState>,
}

impl SessionShared {
    fn new(input_tx: mpsc::UnboundedSender<InputEvent>) -> Self {
        Self {
            channel_open: AtomicBool::new(false),
            audio_muted: Arc::new(AtomicBool::new(false)),
            audio_volume: Arc::new(AtomicU32::new(100)),
            latest_frame: Mutex::new(None),
            input_tx,
            stats: Mutex::new(StatsState::new()),
        }
    }

    fn store_frame(&self, frame: StoredFrame) {
        *lock(&self.latest_frame) = Some(frame);
    }
}

struct FileSendCommand {
    path: std::path::PathBuf,
    file_id: String,
    control: FileTransferControl,
    response: oneshot::Sender<Result<FfiFileSendResult, String>>,
}

enum TerminalCommand {
    Open { cols: u16, rows: u16 },
    Input(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Close,
}

struct ActiveFileTransfer {
    file_id: String,
    control: FileTransferControl,
}

struct SessionChannels {
    input: mpsc::UnboundedReceiver<InputEvent>,
    file: mpsc::UnboundedReceiver<FileSendCommand>,
    clipboard: mpsc::UnboundedReceiver<String>,
    terminal: mpsc::UnboundedReceiver<TerminalCommand>,
    cursor_mode: mpsc::UnboundedReceiver<bool>,
    shutdown: oneshot::Receiver<()>,
}

struct SessionEntry {
    shared: Arc<SessionShared>,
    shutdown: Mutex<Option<oneshot::Sender<()>>>,
    file_tx: mpsc::UnboundedSender<FileSendCommand>,
    file_control: Mutex<Option<ActiveFileTransfer>>,
    clipboard_tx: mpsc::UnboundedSender<String>,
    terminal_tx: mpsc::UnboundedSender<TerminalCommand>,
    cursor_mode_tx: mpsc::UnboundedSender<bool>,
}

fn base_event(kind: &str, session_id: &str) -> FfiSessionEvent {
    FfiSessionEvent {
        kind: kind.to_string(),
        session_id: session_id.to_string(),
        step: 0,
        label: String::new(),
        clipboard: String::new(),
        file_id: String::new(),
        file_sent_bytes: 0,
        file_total_bytes: 0,
        file_chunks_sent: 0,
        terminal_data: Vec::new(),
        terminal_backend: String::new(),
        terminal_error: String::new(),
        terminal_exit_code: None,
        terminal_cols: 0,
        terminal_rows: 0,
        cursor_x: 0.0,
        cursor_y: 0.0,
        cursor_visible: true,
        cursor_shape_width: 0,
        cursor_shape_height: 0,
        cursor_hot_x: 0,
        cursor_hot_y: 0,
        cursor_rgba: Vec::new(),
        peer_name: String::new(),
        device_id: String::new(),
        sas_code: String::new(),
        peer_trusted: false,
        video: false,
        audio: false,
        rtt_ms: 0,
        bitrate_kbps: 0,
        fps: 0,
        loss_percent: 0.0,
        frames: 0,
        frame_seq: 0,
        frame_width: 0,
        frame_height: 0,
        frame_bytes: 0,
        frame_format: String::new(),
        encrypted: true,
        path: "P2P 直连".to_string(),
    }
}

fn emit(event_tx: &mpsc::UnboundedSender<FfiSessionEvent>, event: FfiSessionEvent) {
    let _ = event_tx.send(event);
}

fn handle_terminal_message(
    text: &str,
    session_id: &str,
    event_tx: &mpsc::UnboundedSender<FfiSessionEvent>,
) {
    let Ok(message) = ControlMessage::from_json(text) else {
        return;
    };
    let mut event = match message {
        ControlMessage::TerminalOpened {
            cols,
            rows,
            backend,
        } => {
            let mut event = base_event("terminal_opened", session_id);
            event.terminal_cols = cols;
            event.terminal_rows = rows;
            event.terminal_backend = backend.unwrap_or_default();
            event
        }
        ControlMessage::TerminalOutput { data } => {
            let mut event = base_event("terminal_output", session_id);
            event.terminal_data = base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap_or_default();
            event
        }
        ControlMessage::TerminalExit { code, error } => {
            let mut event = base_event("terminal_exit", session_id);
            event.terminal_exit_code = code;
            event.terminal_error = error.unwrap_or_default();
            event
        }
        _ => return,
    };
    event.label = match event.kind.as_str() {
        "terminal_opened" => "终端已打开".to_string(),
        "terminal_exit" => "终端已退出".to_string(),
        _ => String::new(),
    };
    emit(event_tx, event);
}

fn handle_cursor_message(
    text: &str,
    session_id: &str,
    event_tx: &mpsc::UnboundedSender<FfiSessionEvent>,
) {
    let Ok(message) = ControlMessage::from_json(text) else {
        return;
    };
    let event = match message {
        ControlMessage::Cursor { x, y, visible } => {
            let mut event = base_event("cursor", session_id);
            event.cursor_x = f64::from(x);
            event.cursor_y = f64::from(y);
            event.cursor_visible = visible;
            event
        }
        ControlMessage::CursorShape {
            width,
            height,
            hot_x,
            hot_y,
            rgba,
        } => {
            let mut event = base_event("cursor_shape", session_id);
            event.cursor_shape_width = width;
            event.cursor_shape_height = height;
            event.cursor_hot_x = hot_x;
            event.cursor_hot_y = hot_y;
            event.cursor_rgba = base64::engine::general_purpose::STANDARD
                .decode(rgba)
                .unwrap_or_default();
            event
        }
        _ => return,
    };
    emit(event_tx, event);
}

fn start_session_engine(
    rt: &Runtime,
    request: FfiConnectRequest,
    event_tx: mpsc::UnboundedSender<FfiSessionEvent>,
) -> Result<String, String> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let (input_tx, input_rx) = mpsc::unbounded_channel();
    let (file_tx, file_rx) = mpsc::unbounded_channel();
    let (clipboard_tx, clipboard_rx) = mpsc::unbounded_channel();
    let (terminal_tx, terminal_rx) = mpsc::unbounded_channel();
    let (cursor_mode_tx, cursor_mode_rx) = mpsc::unbounded_channel();
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let shared = Arc::new(SessionShared::new(input_tx));
    let entry = Arc::new(SessionEntry {
        shared: Arc::clone(&shared),
        shutdown: Mutex::new(Some(shutdown_tx)),
        file_tx,
        file_control: Mutex::new(None),
        clipboard_tx,
        terminal_tx,
        cursor_mode_tx,
    });
    lock(sessions()).insert(session_id.clone(), entry);
    let task_session_id = session_id.clone();
    rt.spawn(async move {
        let outcome = run_session(
            &task_session_id,
            request,
            Arc::clone(&shared),
            SessionChannels {
                input: input_rx,
                file: file_rx,
                clipboard: clipboard_rx,
                terminal: terminal_rx,
                cursor_mode: cursor_mode_rx,
                shutdown: shutdown_rx,
            },
            &event_tx,
        )
        .await;
        lock(sessions()).remove(&task_session_id);
        match outcome {
            Ok(reason) => {
                let mut closed = base_event("closed", &task_session_id);
                closed.label = reason.to_string();
                emit(&event_tx, closed);
            }
            Err(error) => {
                let mut error_event = base_event("error", &task_session_id);
                error_event.label = error;
                emit(&event_tx, error_event);
                let mut closed = base_event("closed", &task_session_id);
                closed.label = "连接失败".to_string();
                emit(&event_tx, closed);
            }
        }
    });
    Ok(session_id)
}

fn load_identity(request: &FfiConnectRequest) -> Result<Option<Arc<DeviceIdentity>>, String> {
    let Some(path) = request
        .identity_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    DeviceIdentity::load_or_create(Path::new(path))
        .map(|identity| Some(Arc::new(identity)))
        .map_err(|error| format!("加载或创建主控端身份失败: {error:#}"))
}

fn load_pairing(request: &FfiConnectRequest) -> Result<Option<PairingStore>, String> {
    let Some(path) = request
        .pairing_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    PairingStore::open(Path::new(path))
        .map(Some)
        .map_err(|error| format!("加载主控端配对记录失败: {error:#}"))
}

/// 向指定会话的被控端发送文件（经 `control` + `file` DataChannel，64KB 分块 + SHA-256 校验 + 断点续传）。
///
/// 发送期间会话循环独占控制 DataChannel 的 `poll()` 以完成 `FileOffer`/`FileAccept`/`FileResult` 握手。
pub async fn send_file(
    session_id: String,
    path: String,
    file_id: Option<String>,
) -> Result<FfiFileSendResult, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("请提供待发送文件路径".to_string());
    }
    let file_path = Path::new(trimmed).to_path_buf();
    let file_id = file_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| "会话不存在或已关闭".to_string())?;
    if let Some(active) = lock(&entry.file_control).as_ref() {
        return Err(format!("已有文件传输进行中: {}", active.file_id));
    }
    let control = FileTransferControl::new();
    *lock(&entry.file_control) = Some(ActiveFileTransfer {
        file_id: file_id.clone(),
        control: control.clone(),
    });
    let (response_tx, response_rx) = oneshot::channel();
    if entry
        .file_tx
        .send(FileSendCommand {
            path: file_path,
            file_id: file_id.clone(),
            control,
            response: response_tx,
        })
        .is_err()
    {
        *lock(&entry.file_control) = None;
        return Err("会话文件通道已关闭".to_string());
    }
    let result = response_rx
        .await
        .unwrap_or_else(|_| Err("文件发送任务已取消".to_string()));
    {
        let mut active = lock(&entry.file_control);
        if active
            .as_ref()
            .map(|current| current.file_id == file_id)
            .unwrap_or(false)
        {
            *active = None;
        }
    }
    result
}

/// 取消指定会话进行中的文件传输（通知接收端保留已收分片用于断点续传）。
#[frb(sync)]
pub fn cancel_file_transfer(session_id: String, file_id: String) -> Result<(), String> {
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| "会话不存在或已关闭".to_string())?;
    let active = lock(&entry.file_control);
    match active.as_ref() {
        Some(active) if active.file_id == file_id => {
            active.control.cancel();
            Ok(())
        }
        Some(active) => Err(format!("文件传输 ID 不匹配: {}", active.file_id)),
        None => Err("当前没有进行中的文件传输".to_string()),
    }
}

/// 暂停或继续指定会话进行中的文件传输。
#[frb(sync)]
pub fn pause_file_transfer(
    session_id: String,
    file_id: String,
    paused: bool,
) -> Result<(), String> {
    let entry = lock(sessions())
        .get(&session_id)
        .cloned()
        .ok_or_else(|| "会话不存在或已关闭".to_string())?;
    let active = lock(&entry.file_control);
    match active.as_ref() {
        Some(active) if active.file_id == file_id => {
            if paused {
                active.control.pause();
            } else {
                active.control.resume();
            }
            Ok(())
        }
        Some(active) => Err(format!("文件传输 ID 不匹配: {}", active.file_id)),
        None => Err("当前没有进行中的文件传输".to_string()),
    }
}

async fn run_session(
    session_id: &str,
    request: FfiConnectRequest,
    shared: Arc<SessionShared>,
    channels: SessionChannels,
    event_tx: &mpsc::UnboundedSender<FfiSessionEvent>,
) -> Result<&'static str, String> {
    let SessionChannels {
        input: mut input_rx,
        file: mut file_rx,
        clipboard: mut clipboard_rx,
        terminal: mut terminal_rx,
        cursor_mode: mut cursor_mode_rx,
        shutdown: mut shutdown_rx,
    } = channels;
    emit(event_tx, {
        let mut event = base_event("connecting", session_id);
        event.step = 0;
        event.label = "正在连接信令服务器并验证被控端身份...".to_string();
        event
    });
    let identity = load_identity(&request)?;
    let pairing = load_pairing(&request)?;
    let config = ControllerConfig {
        ws_url: request.ws_url.clone(),
        device_id: request.device_id.clone(),
        password: request.password.clone(),
        controller_name: if request.controller_name.trim().is_empty() {
            "猫爪远程 PC 主控".to_string()
        } else {
            request.controller_name.clone()
        },
        platform: current_platform(),
        tls_fingerprint: request.tls_fingerprint.clone(),
        identity,
        pairing,
    };
    let mut session = tokio::time::timeout(
        CONNECT_TIMEOUT,
        connect_session_with_media(config, request.enable_video, request.enable_audio),
    )
    .await
    .map_err(|_| "连接超时（45 秒）".to_string())?
    .map_err(|error| format!("连接失败: {error:#}"))?;
    emit(event_tx, {
        let mut event = base_event("connecting", session_id);
        event.step = 1;
        event.label = "信令与 WebRTC 协商完成，等待控制数据通道打开...".to_string();
        event
    });
    let channel = session.channel.clone();
    let file_channel = session.file_channel.clone();
    let terminal_channel = session.terminal_channel.clone();
    let mut peer_states = session.take_connection_states();
    let media_tracks = session.take_media_tracks();
    let peer_name = session.peer_name.clone();
    let sas_code = session.sas_code.clone();
    let peer_trusted = session.peer_trusted;

    let mut media_task = media_tracks.map(|tracks| {
        let shared = Arc::clone(&shared);
        let event_tx = event_tx.clone();
        let session_id = session_id.to_string();
        tokio::spawn(async move {
            media_receiver_task(session_id, tracks, shared, event_tx).await;
        })
    });

    let mut assembler = FrameAssembler::new();
    let mut pending_meta: Option<(u32, u16, u16)> = None;
    let mut channel_open = false;
    let mut input_open = true;
    let mut file_open = true;
    let mut clipboard_open = true;
    let mut terminal_open = true;
    let mut terminal_channel_open = true;
    let mut cursor_mode_open = true;
    let mut ping_ticker = tokio::time::interval(Duration::from_secs(1));
    ping_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut stats_ticker = tokio::time::interval(Duration::from_secs(1));
    stats_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let outcome: Result<&'static str, String> = loop {
        tokio::select! {
            _ = &mut shutdown_rx => break Ok("controller_closed"),
            state = recv_peer_state(&mut peer_states) => {
                match state {
                    Some(RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) | None => {
                        break Ok("connection_lost");
                    }
                    Some(_) => {}
                }
            }
            event = channel.poll() => {
                match event {
                    Some(DataChannelEvent::OnOpen) => {
                        channel_open = true;
                        shared.channel_open.store(true, Ordering::Release);
                        let mut connected = base_event("connected", session_id);
                        connected.label = "已连接被控端".to_string();
                        connected.peer_name = peer_name.clone();
                        connected.device_id = request.device_id.clone();
                        connected.sas_code = sas_code.clone();
                        connected.peer_trusted = peer_trusted;
                        connected.video = request.enable_video;
                        connected.audio = request.enable_audio;
                        emit(event_tx, connected);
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
                                    let mut info = base_event("info", session_id);
                                    info.label = format!("被控端屏幕: {width}×{height}");
                                    emit(event_tx, info);
                                }
                                Ok(ControlMessage::Pong { ts }) => {
                                    let rtt = now_unix_ms().saturating_sub(ts) as u32;
                                    lock(&shared.stats).rtt_ms = rtt;
                                }
                                Ok(ControlMessage::Clipboard { text }) => {
                                    if !text.is_empty() {
                                        let mut event = base_event("clipboard", session_id);
                                        event.clipboard = truncate_clipboard(&text);
                                        emit(event_tx, event);
                                    }
                                }
                                Ok(
                                    ControlMessage::TerminalOpened { .. }
                                    | ControlMessage::TerminalOutput { .. }
                                    | ControlMessage::TerminalExit { .. },
                                ) => {
                                    handle_terminal_message(&text, session_id, event_tx);
                                }
                                Ok(
                                    ControlMessage::Cursor { .. }
                                    | ControlMessage::CursorShape { .. },
                                ) => {
                                    handle_cursor_message(&text, session_id, event_tx);
                                }
                                Ok(_) => {}
                                Err(error) => tracing::debug!(%error, "无法解析控制消息"),
                            }
                        } else if let Some(frame) = assembler.push(&message.data) {
                            let meta = pending_meta
                                .take()
                                .filter(|(seq, _, _)| *seq == frame.seq);
                            let (width, height) = meta
                                .map(|(_, width, height)| (width as u32, height as u32))
                                .unwrap_or((0, 0));
                            let bytes = frame.jpeg.len();
                            let seq = frame.seq;
                            shared.store_frame(StoredFrame {
                                handle: seq as u64,
                                seq,
                                width,
                                height,
                                format: "jpeg".to_string(),
                                bytes: frame.jpeg,
                            });
                            lock(&shared.stats).record_frame(Instant::now(), bytes, false);
                            let mut event = base_event("frame", session_id);
                            event.frame_seq = seq;
                            event.frame_width = width;
                            event.frame_height = height;
                            event.frame_bytes = bytes as u32;
                            event.frame_format = "jpeg".to_string();
                            emit(event_tx, event);
                            if let Ok(ack) = (ControlMessage::FrameAck { seq }).to_json() {
                                if let Err(error) = channel.send_text(&ack).await {
                                    tracing::warn!(%error, seq, "发送 frame_ack 失败");
                                }
                            }
                        }
                    }
                    Some(DataChannelEvent::OnClose) | None => break Ok("channel_closed"),
                    Some(DataChannelEvent::OnError) => tracing::warn!("控制 DataChannel 报告错误"),
                    _ => {}
                }
            }
            event = input_rx.recv(), if input_open => {
                match event {
                    Some(event) => {
                        if channel_open {
                            let event_kind = event.kind();
                            match (ControlMessage::Input { event }).to_json() {
                                Ok(json) => {
                                    if let Err(error) = channel.send_text(&json).await {
                                        tracing::warn!(%error, event = event_kind, "发送输入事件失败");
                                    }
                                }
                                Err(error) => tracing::warn!(%error, "序列化输入事件失败"),
                            }
                        }
                    }
                    None => input_open = false,
                }
            }
            command = file_rx.recv(), if file_open => {
                match command {
                    Some(command) => {
                        let progress_file_id = command.file_id.clone();
                        let mut last_progress: Option<Instant> = None;
                        let result = if channel_open {
                            match mz_lan::send_file_controlled(
                                &channel,
                                &file_channel,
                                &command.path,
                                &command.file_id,
                                FILE_SEND_TIMEOUT,
                                &command.control,
                                |progress| {
                                    let now = Instant::now();
                                    let emit_now = progress.chunks_sent == 0
                                        || progress.sent_bytes >= progress.total_bytes
                                        || last_progress
                                            .map(|at| {
                                                now.duration_since(at)
                                                    >= Duration::from_millis(120)
                                            })
                                            .unwrap_or(true);
                                    if !emit_now {
                                        return;
                                    }
                                    last_progress = Some(now);
                                    let mut event = base_event("file_progress", session_id);
                                    event.file_id = progress_file_id.clone();
                                    event.file_sent_bytes = progress.sent_bytes;
                                    event.file_total_bytes = progress.total_bytes;
                                    event.file_chunks_sent = progress.chunks_sent;
                                    emit(event_tx, event);
                                },
                            )
                            .await
                            {
                                Ok(report) => {
                                    tracing::info!(
                                        file_id = %report.id,
                                        size = report.size,
                                        chunks = report.chunks_sent,
                                        "文件发送完成"
                                    );
                                    Ok(FfiFileSendResult {
                                        file_id: report.id,
                                        name: report.name,
                                        size: report.size,
                                        sha256: report.sha256,
                                        resumed_from: report.resumed_from,
                                        chunks_sent: report.chunks_sent,
                                    })
                                }
                                Err(error) => Err(format!("发送文件失败: {error:#}")),
                            }
                        } else {
                            Err("会话尚未连接，无法发送文件".to_string())
                        };
                        let _ = command.response.send(result);
                    }
                    None => file_open = false,
                }
            }
            message = clipboard_rx.recv(), if clipboard_open => {
                match message {
                    Some(text) => {
                        if channel_open {
                            match (ControlMessage::Clipboard { text }).to_json() {
                                Ok(json) => {
                                    if let Err(error) = channel.send_text(&json).await {
                                        tracing::warn!(%error, "发送剪贴板文本失败");
                                    }
                                }
                                Err(error) => tracing::warn!(%error, "序列化剪贴板文本失败"),
                            }
                        }
                    }
                    None => clipboard_open = false,
                }
            }
            command = terminal_rx.recv(), if terminal_open => {
                match command {
                    Some(command) => {
                        if channel_open {
                            let message = match command {
                                TerminalCommand::Open { cols, rows } => {
                                    ControlMessage::TerminalOpen { cols, rows }
                                }
                                TerminalCommand::Input(data) => ControlMessage::TerminalInput {
                                    data: base64::engine::general_purpose::STANDARD.encode(data),
                                },
                                TerminalCommand::Resize { cols, rows } => {
                                    ControlMessage::TerminalResize { cols, rows }
                                }
                                TerminalCommand::Close => ControlMessage::TerminalClose,
                            };
                            if let Ok(json) = message.to_json() {
                                if let Err(error) = channel.send_text(&json).await {
                                    tracing::warn!(%error, "发送终端控制消息失败");
                                }
                            }
                        }
                    }
                    None => terminal_open = false,
                }
            }
            local = cursor_mode_rx.recv(), if cursor_mode_open => {
                match local {
                    Some(local) => {
                        if channel_open {
                            if let Ok(json) = (ControlMessage::CursorMode { local }).to_json() {
                                if let Err(error) = channel.send_text(&json).await {
                                    tracing::warn!(%error, "发送光标模式失败");
                                }
                            }
                        }
                    }
                    None => cursor_mode_open = false,
                }
            }
            event = terminal_channel.poll(), if terminal_channel_open => {
                match event {
                    Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                        let text = String::from_utf8_lossy(&message.data);
                        handle_terminal_message(&text, session_id, event_tx);
                    }
                    Some(DataChannelEvent::OnClose) | None => {
                        terminal_channel_open = false;
                    }
                    Some(DataChannelEvent::OnError) => {
                        tracing::warn!("终端 DataChannel 报告错误");
                    }
                    _ => {}
                }
            }
            _ = ping_ticker.tick() => {
                if channel_open {
                    let ts = now_unix_ms();
                    if let Ok(json) = (ControlMessage::Ping { ts }).to_json() {
                        if channel.send_text(&json).await.is_err() {
                            break Ok("channel_closed");
                        }
                    }
                }
            }
            _ = stats_ticker.tick() => {
                let snapshot = {
                    let mut stats = lock(&shared.stats);
                    stats.recompute(Instant::now());
                    (
                        stats.rtt_ms,
                        stats.kbps,
                        stats.fps.round() as u32,
                        stats.frames,
                        stats.video,
                    )
                };
                let mut event = base_event("stats", session_id);
                event.rtt_ms = snapshot.0;
                event.bitrate_kbps = snapshot.1;
                event.fps = snapshot.2;
                event.frames = snapshot.3;
                event.video = snapshot.4;
                emit(event_tx, event);
            }
        }
    };
    shared.channel_open.store(false, Ordering::Release);
    if let Some(task) = media_task.take() {
        task.abort();
    }
    session.close().await;
    outcome
}

async fn recv_peer_state(
    rx: &mut Option<mpsc::UnboundedReceiver<RTCPeerConnectionState>>,
) -> Option<RTCPeerConnectionState> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(windows)]
const AUDIO_JITTER_TARGET_MS: usize = 80;

#[cfg(windows)]
struct AudioJitterBuffer {
    samples: VecDeque<f32>,
    target: usize,
    base_target: usize,
    min: usize,
    max: usize,
    underflows: u64,
    started: bool,
}

#[cfg(windows)]
impl AudioJitterBuffer {
    fn new(sample_rate: u32, channels: usize) -> Self {
        let frame = sample_rate as usize * channels;
        let target = frame * AUDIO_JITTER_TARGET_MS / 1000;
        Self {
            samples: VecDeque::with_capacity(target * 2),
            target,
            base_target: target,
            min: frame * 20 / 1000,
            max: frame * 400 / 1000,
            underflows: 0,
            started: false,
        }
    }

    fn push(&mut self, pcm: &[i16]) {
        if !self.started {
            self.started = true;
            self.target = self.base_target;
            self.underflows = 0;
        }
        self.samples
            .extend(pcm.iter().map(|sample| *sample as f32 / 32768.0));
        while self.samples.len() > self.max {
            self.samples.pop_front();
        }
    }

    fn pop(&mut self) -> f32 {
        if !self.started {
            return 0.0;
        }
        if self.target < self.min {
            self.target = self.min;
        }
        if let Some(sample) = self.samples.pop_front() {
            return sample;
        }
        self.underflows = self.underflows.wrapping_add(1);
        if self.underflows.is_multiple_of(50) {
            self.target = (self.target + self.target / 10).min(self.max);
        }
        0.0
    }
}

#[cfg(windows)]
struct AudioPlayer {
    _stream: cpal::Stream,
    jitter: Arc<Mutex<AudioJitterBuffer>>,
    muted: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
}

#[cfg(windows)]
impl AudioPlayer {
    fn new(muted: Arc<AtomicBool>, volume: Arc<AtomicU32>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "没有默认音频输出设备".to_string())?;
        let supported = match device.default_output_config() {
            Ok(config)
                if config.channels() == OPUS_CHANNELS as u16
                    && config.sample_rate().0 == OPUS_SAMPLE_RATE =>
            {
                config
            }
            _ => device
                .supported_output_configs()
                .map_err(|error| format!("枚举音频输出配置失败: {error}"))?
                .find(|config| {
                    config.channels() == OPUS_CHANNELS as u16
                        && config.min_sample_rate().0 <= OPUS_SAMPLE_RATE
                        && config.max_sample_rate().0 >= OPUS_SAMPLE_RATE
                })
                .map(|config| config.with_sample_rate(cpal::SampleRate(OPUS_SAMPLE_RATE)))
                .ok_or_else(|| "没有支持 48kHz 立体声的音频输出配置".to_string())?,
        };
        let config = supported.config();
        if config.channels != OPUS_CHANNELS as u16 || config.sample_rate.0 != OPUS_SAMPLE_RATE {
            return Err(format!(
                "默认音频设备不是 48kHz 立体声（{}Hz/{}ch）",
                config.sample_rate.0, config.channels
            ));
        }
        let jitter = Arc::new(Mutex::new(AudioJitterBuffer::new(
            OPUS_SAMPLE_RATE,
            OPUS_CHANNELS,
        )));
        let err_fn = |error| tracing::warn!(%error, "音频输出错误");
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => {
                let jitter = Arc::clone(&jitter);
                device.build_output_stream(
                    &config,
                    move |data: &mut [f32], _| fill_f32(data, &jitter),
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let jitter = Arc::clone(&jitter);
                device.build_output_stream(
                    &config,
                    move |data: &mut [i16], _| fill_i16(data, &jitter),
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::U16 => {
                let jitter = Arc::clone(&jitter);
                device.build_output_stream(
                    &config,
                    move |data: &mut [u16], _| fill_u16(data, &jitter),
                    err_fn,
                    None,
                )
            }
            format => return Err(format!("不支持的音频采样格式: {format:?}")),
        }
        .map_err(|error| format!("创建音频输出流失败: {error}"))?;
        stream
            .play()
            .map_err(|error| format!("启动音频输出失败: {error}"))?;
        Ok(Self {
            _stream: stream,
            jitter,
            muted,
            volume,
        })
    }

    fn push(&self, pcm: &[i16]) {
        let gain = audio_gain(
            self.muted.load(Ordering::Relaxed),
            self.volume.load(Ordering::Relaxed),
        );
        if gain <= 0.0 {
            return;
        }
        if (gain - 1.0).abs() < f32::EPSILON {
            lock(&self.jitter).push(pcm);
        } else {
            let scaled = pcm
                .iter()
                .map(|sample| (*sample as f32 * gain) as i16)
                .collect::<Vec<_>>();
            lock(&self.jitter).push(&scaled);
        }
    }
}

#[cfg(windows)]
fn audio_gain(muted: bool, volume: u32) -> f32 {
    if muted {
        return 0.0;
    }
    volume.min(100) as f32 / 100.0
}

#[cfg(windows)]
fn fill_f32(data: &mut [f32], jitter: &Mutex<AudioJitterBuffer>) {
    let mut jitter = lock(jitter);
    for sample in data {
        *sample = jitter.pop();
    }
}

#[cfg(windows)]
fn fill_i16(data: &mut [i16], jitter: &Mutex<AudioJitterBuffer>) {
    let mut jitter = lock(jitter);
    for sample in data {
        *sample = (jitter.pop() * 32767.0).clamp(-32768.0, 32767.0) as i16;
    }
}

#[cfg(windows)]
fn fill_u16(data: &mut [u16], jitter: &Mutex<AudioJitterBuffer>) {
    let mut jitter = lock(jitter);
    for sample in data {
        *sample = ((jitter.pop() * 32767.0) + 32768.0).clamp(0.0, 65535.0) as u16;
    }
}

#[cfg(windows)]
async fn audio_track_loop(
    session_id: String,
    track: Arc<dyn webrtc::media_stream::track_remote::TrackRemote>,
    muted: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    event_tx: mpsc::UnboundedSender<FfiSessionEvent>,
) {
    let player = match AudioPlayer::new(muted, volume) {
        Ok(player) => player,
        Err(error) => {
            let mut event = base_event("info", &session_id);
            event.label = format!("已协商 Opus 音频轨，但无法播放: {error}");
            emit(&event_tx, event);
            return;
        }
    };
    let mut decoder = match OpusAudioDecoder::new() {
        Ok(decoder) => decoder,
        Err(error) => {
            tracing::warn!(%error, "创建 Opus 解码器失败");
            return;
        }
    };
    let mut event = base_event("info", &session_id);
    event.label = "Opus 音频轨已开始播放（48kHz 立体声）".to_string();
    emit(&event_tx, event);
    loop {
        match track.poll().await {
            Some(TrackRemoteEvent::OnRtpPacket(packet)) => {
                match decoder.decode_frame(&packet.payload) {
                    Ok(pcm) => player.push(&pcm),
                    Err(error) => tracing::debug!(%error, "Opus 解码失败"),
                }
            }
            Some(TrackRemoteEvent::OnEnded) | None => break,
            Some(_) => {}
        }
    }
}

#[cfg(not(windows))]
async fn audio_track_loop(
    session_id: String,
    _track: Arc<dyn webrtc::media_stream::track_remote::TrackRemote>,
    _muted: Arc<AtomicBool>,
    _volume: Arc<AtomicU32>,
    event_tx: mpsc::UnboundedSender<FfiSessionEvent>,
) {
    let mut event = base_event("info", &session_id);
    event.label = "已协商 Opus 音频轨（当前平台未接入音频输出）".to_string();
    emit(&event_tx, event);
}

async fn media_receiver_task(
    session_id: String,
    mut tracks: mpsc::UnboundedReceiver<Arc<dyn webrtc::media_stream::track_remote::TrackRemote>>,
    shared: Arc<SessionShared>,
    event_tx: mpsc::UnboundedSender<FfiSessionEvent>,
) {
    while let Some(track) = tracks.recv().await {
        match track.kind().await {
            RtpCodecKind::Video => {
                let mut event = base_event("info", &session_id);
                event.label = "已收到被控端 H.264 视频轨（OpenH264 软件解码为 RGBA）".to_string();
                emit(&event_tx, event);
                video_track_loop(
                    session_id.clone(),
                    track,
                    Arc::clone(&shared),
                    event_tx.clone(),
                )
                .await;
            }
            RtpCodecKind::Audio => {
                audio_track_loop(
                    session_id.clone(),
                    track,
                    Arc::clone(&shared.audio_muted),
                    Arc::clone(&shared.audio_volume),
                    event_tx.clone(),
                )
                .await;
            }
            _ => {}
        }
    }
}

fn decode_access_unit(
    decoder: &mut Decoder,
    annex_b: &[u8],
) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
    let Some(decoded) = decoder
        .decode(annex_b)
        .map_err(|error| format!("OpenH264 解码失败: {error:?}"))?
    else {
        return Ok(None);
    };
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return Ok(None);
    }
    let mut rgba = vec![0u8; width * height * 4];
    decoded.write_rgba8(&mut rgba);
    Ok(Some((width as u32, height as u32, rgba)))
}

async fn video_track_loop(
    session_id: String,
    track: Arc<dyn webrtc::media_stream::track_remote::TrackRemote>,
    shared: Arc<SessionShared>,
    event_tx: mpsc::UnboundedSender<FfiSessionEvent>,
) {
    let mut decoder = match Decoder::new() {
        Ok(decoder) => decoder,
        Err(error) => {
            tracing::warn!(?error, "初始化 OpenH264 解码器失败，无法解码远端视频轨");
            return;
        }
    };
    let mut depacketizer = H264Packet::default();
    let mut access_unit = Vec::<u8>::new();
    let mut seq: u32 = 0;
    let mut decoded_any = false;
    // 关键帧请求（PLI）的最小间隔：解码失败时立即请求，但最多每 500ms 一次，避免刷屏。
    const PLI_MIN_INTERVAL: Duration = Duration::from_millis(500);
    let media_ssrc = track.ssrcs().await.first().copied().unwrap_or(0);
    let _ = track
        .write_rtcp(vec![Box::new(PictureLossIndication {
            sender_ssrc: 0,
            media_ssrc,
        })])
        .await;
    let mut last_pli_at = Some(Instant::now());
    let mut pli_ticker = tokio::time::interval(Duration::from_secs(2));
    pli_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            event = track.poll() => {
                match event {
                    Some(TrackRemoteEvent::OnRtpPacket(packet)) => {
                        let marker = packet.header.marker;
                        match depacketizer.depacketize(&packet.payload) {
                            Ok(nal) if !nal.is_empty() => access_unit.extend_from_slice(&nal),
                            Ok(_) => {}
                            Err(error) => tracing::debug!(%error, "H.264 RTP 解包失败"),
                        }
                        if marker && !access_unit.is_empty() {
                            let encoded_len = access_unit.len();
                            let decoded = decode_access_unit(&mut decoder, &access_unit);
                            // 复用同一个访问单元缓冲区，避免每帧重新分配（Airhand 式缓冲区复用）。
                            access_unit.clear();
                            match decoded {
                                Ok(Some((width, height, rgba))) => {
                                    seq = seq.wrapping_add(1);
                                    let rgba_len = rgba.len();
                                    shared.store_frame(StoredFrame {
                                        handle: seq as u64,
                                        seq,
                                        width,
                                        height,
                                        format: "rgba".to_string(),
                                        bytes: rgba,
                                    });
                                    lock(&shared.stats).record_frame(Instant::now(), encoded_len, true);
                                    let mut event = base_event("frame", &session_id);
                                    event.frame_seq = seq;
                                    event.frame_width = width;
                                    event.frame_height = height;
                                    event.frame_bytes = rgba_len as u32;
                                    event.frame_format = "rgba".to_string();
                                    emit(&event_tx, event);
                                    decoded_any = true;
                                }
                                Ok(None) => {}
                                Err(error) => {
                                    tracing::debug!(%error, "H.264 帧解码失败（等待关键帧）");
                                    // 丢包/参考帧缺失后，后续 P 帧可能连续解不出来。此前这里只记日志、
                                    // 不再请求关键帧，桌面画面会一直停在花屏/旧帧；仿照 Airhand 的
                                    // 「丢帧后请求关键帧恢复」，解码失败时向被控端发 PLI（限频 500ms）。
                                    if last_pli_at
                                        .is_none_or(|at| at.elapsed() >= PLI_MIN_INTERVAL)
                                    {
                                        last_pli_at = Some(Instant::now());
                                        let _ = track
                                            .write_rtcp(vec![Box::new(PictureLossIndication {
                                                sender_ssrc: 0,
                                                media_ssrc,
                                            })])
                                            .await;
                                        tracing::debug!("H.264 解码失败，已请求关键帧（PLI）");
                                    }
                                }
                            }
                        }
                    }
                    Some(TrackRemoteEvent::OnEnded) | None => break,
                    Some(_) => {}
                }
            }
            _ = pli_ticker.tick() => {
                if !decoded_any {
                    last_pli_at = Some(Instant::now());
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
}

fn convert_input(input: &FfiInputEvent) -> Result<InputEvent, String> {
    match input.kind.as_str() {
        "mouse_move" => {
            if !input.x.is_finite() || !input.y.is_finite() {
                return Err("鼠标坐标无效".to_string());
            }
            Ok(InputEvent::MouseMove {
                x: input.x.clamp(0.0, 1.0),
                y: input.y.clamp(0.0, 1.0),
            })
        }
        "mouse_button" => {
            if !(1..=5).contains(&input.button) {
                return Err(format!("不支持的鼠标按键: {}", input.button));
            }
            Ok(InputEvent::MouseButton {
                button: input.button,
                down: input.down,
            })
        }
        "wheel" => {
            if !input.dx.is_finite() || !input.dy.is_finite() {
                return Err("滚轮增量无效".to_string());
            }
            Ok(InputEvent::Wheel {
                dx: input.dx,
                dy: input.dy,
            })
        }
        "key" => {
            if input.keysym == 0 {
                return Err("keysym 不能为 0".to_string());
            }
            Ok(InputEvent::Key {
                keysym: input.keysym,
                down: input.down,
            })
        }
        other => Err(format!("未知输入事件类型: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::BytesMut;
    use mz_lan::{FileReceiveConfig, FileReceiver, HostConfig, HostRuntime};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_identity() -> Arc<DeviceIdentity> {
        Arc::new(DeviceIdentity::generate().expect("生成测试设备身份失败"))
    }

    fn input_event(kind: &str) -> FfiInputEvent {
        FfiInputEvent {
            kind: kind.to_string(),
            x: 0.5,
            y: 0.25,
            button: 1,
            down: true,
            dx: 0.0,
            dy: 1.0,
            keysym: 0x0061,
        }
    }

    #[test]
    fn init_app_reports_protocol_and_capabilities() {
        let info = init_app();
        assert_eq!(info.protocol_version, PROTOCOL_VERSION);
        assert!(info.capabilities.contains(&"event-stream".to_string()));
        assert!(info.capabilities.contains(&"input".to_string()));
        assert!(info.capabilities.contains(&"h264-decode-rgba".to_string()));
        assert!(info.capabilities.contains(&"platform-texture".to_string()));
        assert!(info.capabilities.contains(&"file-transfer".to_string()));
        assert!(info.capabilities.contains(&"clipboard".to_string()));
        let request = FfiConnectRequest {
            ws_url: "ws://127.0.0.1:8080/ws".to_string(),
            device_id: "MZ-TEST".to_string(),
            password: "123456".to_string(),
            controller_name: "测试".to_string(),
            enable_video: false,
            enable_audio: false,
            tls_fingerprint: None,
            identity_path: None,
            pairing_path: None,
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("123456"), "Debug 不应泄露连接密码");
        assert!(debug.contains(mz_core::REDACTED_SECRET));
    }

    #[test]
    fn decodes_h264_annexb_to_rgba() {
        use openh264::encoder::Encoder;
        use openh264::formats::{RgbSliceU8, YUVBuffer};
        let width = 64usize;
        let height = 48usize;
        let mut rgb = vec![0u8; width * height * 3];
        for y in 0..height {
            for x in 0..width {
                let index = (y * width + x) * 3;
                rgb[index] = 200;
                rgb[index + 1] = (x * 4) as u8;
                rgb[index + 2] = (y * 5) as u8;
            }
        }
        let source = RgbSliceU8::new(&rgb, (width, height));
        let yuv = YUVBuffer::from_rgb8_source(source);
        let mut encoder = Encoder::new().expect("创建 OpenH264 编码器失败");
        let stream = encoder.encode(&yuv).expect("OpenH264 编码失败");
        let annex_b = stream.to_vec();
        assert!(!annex_b.is_empty(), "应输出 Annex-B 码流");
        let mut decoder = Decoder::new().expect("创建 OpenH264 解码器失败");
        let (decoded_width, decoded_height, rgba) = decode_access_unit(&mut decoder, &annex_b)
            .expect("解码失败")
            .expect("应产生解码帧");
        assert_eq!((decoded_width, decoded_height), (64, 48));
        assert_eq!(rgba.len(), 64 * 48 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[0] > 100));
    }

    #[test]
    fn converts_and_validates_ffi_input_events() {
        let connect = ControllerConfig {
            ws_url: "ws://127.0.0.1:1/ws".to_string(),
            device_id: "MZ-X".to_string(),
            password: "123456".to_string(),
            controller_name: "测试".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: None,
            pairing: None,
        };
        assert!(connect.password.len() == 6);

        assert_eq!(
            convert_input(&input_event("mouse_move")).unwrap(),
            InputEvent::MouseMove { x: 0.5, y: 0.25 }
        );
        let mut move_out = input_event("mouse_move");
        move_out.x = 1.5;
        move_out.y = -0.2;
        assert_eq!(
            convert_input(&move_out).unwrap(),
            InputEvent::MouseMove { x: 1.0, y: 0.0 }
        );
        let mut move_bad = input_event("mouse_move");
        move_bad.x = f64::NAN;
        assert!(convert_input(&move_bad).is_err());

        assert_eq!(
            convert_input(&input_event("mouse_button")).unwrap(),
            InputEvent::MouseButton {
                button: 1,
                down: true
            }
        );
        let mut button_bad = input_event("mouse_button");
        button_bad.button = 9;
        assert!(convert_input(&button_bad).is_err());

        assert_eq!(
            convert_input(&input_event("wheel")).unwrap(),
            InputEvent::Wheel { dx: 0.0, dy: 1.0 }
        );
        assert_eq!(
            convert_input(&input_event("key")).unwrap(),
            InputEvent::Key {
                keysym: 0x0061,
                down: true
            }
        );
        let mut key_bad = input_event("key");
        key_bad.keysym = 0;
        assert!(convert_input(&key_bad).is_err());
        let mut unknown = input_event("mouse_move");
        unknown.kind = "gamepad".to_string();
        assert!(convert_input(&unknown).is_err());

        assert_eq!(
            read_latest_frame("missing-session".to_string()).map(|f| f.seq),
            None
        );
        assert!(send_input("missing-session".to_string(), input_event("mouse_move")).is_err());
    }

    #[test]
    fn terminal_control_messages_map_to_events() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let opened = ControlMessage::TerminalOpened {
            cols: 120,
            rows: 32,
            backend: Some("conpty".to_string()),
        };
        handle_terminal_message(&opened.to_json().unwrap(), "s1", &tx);
        let event = rx.try_recv().expect("应产生 terminal_opened 事件");
        assert_eq!(event.kind, "terminal_opened");
        assert_eq!(event.terminal_backend, "conpty");
        assert_eq!((event.terminal_cols, event.terminal_rows), (120, 32));

        let output = ControlMessage::TerminalOutput {
            data: base64::engine::general_purpose::STANDARD.encode("hello"),
        };
        handle_terminal_message(&output.to_json().unwrap(), "s1", &tx);
        let event = rx.try_recv().expect("应产生 terminal_output 事件");
        assert_eq!(event.kind, "terminal_output");
        assert_eq!(event.terminal_data, b"hello");

        let exit = ControlMessage::TerminalExit {
            code: Some(7),
            error: Some("exit".to_string()),
        };
        handle_terminal_message(&exit.to_json().unwrap(), "s1", &tx);
        let event = rx.try_recv().expect("应产生 terminal_exit 事件");
        assert_eq!(event.kind, "terminal_exit");
        assert_eq!(event.terminal_exit_code, Some(7));
        assert_eq!(event.terminal_error, "exit");
    }

    #[test]
    fn cursor_control_messages_map_to_events() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let cursor = ControlMessage::Cursor {
            x: 0.25,
            y: 0.75,
            visible: false,
        };
        handle_cursor_message(&cursor.to_json().unwrap(), "s1", &tx);
        let event = rx.try_recv().expect("应产生 cursor 事件");
        assert_eq!(event.kind, "cursor");
        assert_eq!((event.cursor_x, event.cursor_y), (0.25, 0.75));
        assert!(!event.cursor_visible);

        let shape = ControlMessage::CursorShape {
            width: 2,
            height: 2,
            hot_x: 1,
            hot_y: 1,
            rgba: base64::engine::general_purpose::STANDARD.encode([255u8; 16]),
        };
        handle_cursor_message(&shape.to_json().unwrap(), "s1", &tx);
        let event = rx.try_recv().expect("应产生 cursor_shape 事件");
        assert_eq!(event.kind, "cursor_shape");
        assert_eq!(
            (event.cursor_shape_width, event.cursor_shape_height),
            (2, 2)
        );
        assert_eq!((event.cursor_hot_x, event.cursor_hot_y), (1, 1));
        assert_eq!(event.cursor_rgba, vec![255u8; 16]);
    }

    #[cfg(windows)]
    #[test]
    fn audio_jitter_buffer_limits_queue_and_handles_underflow() {
        let mut jitter = AudioJitterBuffer::new(48_000, 2);
        assert!(jitter.target >= jitter.min);
        for _ in 0..100 {
            assert_eq!(jitter.pop(), 0.0);
        }
        assert_eq!(jitter.target, jitter.base_target);
        jitter.push(&vec![1i16; 1920]);
        assert_eq!(jitter.pop(), 1.0f32 / 32768.0);
        for _ in 0..1920 {
            let _ = jitter.pop();
        }
        assert_eq!(jitter.pop(), 0.0);
        jitter.push(&vec![0i16; jitter.max + 10_000]);
        assert!(jitter.samples.len() <= jitter.max);
    }

    #[cfg(windows)]
    #[test]
    fn audio_gain_clamps_volume_and_respects_mute() {
        assert_eq!(audio_gain(false, 0), 0.0);
        assert_eq!(audio_gain(false, 50), 0.5);
        assert_eq!(audio_gain(false, 150), 1.0);
        assert_eq!(audio_gain(true, 100), 0.0);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "需要 Windows 音频输出端点；手动运行验证 cpal/WASAPI 打开与写入"]
    fn opens_default_audio_output_and_writes_tone() {
        let player = AudioPlayer::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU32::new(100)),
        )
        .expect("打开默认音频输出失败");
        let mut pcm = Vec::with_capacity(1920);
        for index in 0..960 {
            let sample =
                ((index as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 6000.0) as i16;
            pcm.push(sample);
            pcm.push(sample);
        }
        player.push(&pcm);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    #[test]
    fn connects_to_local_host_streams_jpeg_and_forwards_input() {
        let rt = runtime();
        rt.block_on(async {
            let device_id = "MZ-FFI-OK";
            let password = "123456";
            let mut host_runtime = HostRuntime::start(HostConfig {
                bind: "0.0.0.0:0".to_string(),
                device_id: device_id.to_string(),
                password: password.to_string(),
                name: "FFI 测试主机".to_string(),
                platform: Platform::Windows,
                identity: Some(test_identity()),
                pairing: Some(PairingStore::in_memory()),
                require_confirmation: false,
            })
            .await
            .expect("启动 HostRuntime 失败");
            let ws_url = host_runtime.info().lan_ws_url.clone();
            let payload = b"\xFF\xD8\xFF\xE0mz-ffi-jpeg-frame".to_vec();
            let host_payload = payload.clone();

            let (input_seen_tx, mut input_seen_rx) = mpsc::unbounded_channel();
            let host_task = tokio::spawn(async move {
                let session = tokio::time::timeout(
                    Duration::from_secs(10),
                    host_runtime.accept_session_with_media(
                        Duration::from_secs(10),
                        false,
                        false,
                        0,
                    ),
                )
                .await
                .expect("等待主机接受超时")
                .expect("主机接受会话失败");
                let channel = session.channel.clone();
                loop {
                    match channel.poll().await {
                        Some(DataChannelEvent::OnOpen) => break,
                        Some(DataChannelEvent::OnClose) | None => panic!("DataChannel 打开前关闭"),
                        _ => {}
                    }
                }
                channel
                    .send_text(
                        &ControlMessage::Hello {
                            width: 1280,
                            height: 720,
                        }
                        .to_json()
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                let chunks = mz_core::stream::encode_frame_chunks(7, &host_payload);
                channel
                    .send_text(
                        &ControlMessage::Frame {
                            seq: 7,
                            width: 1280,
                            height: 720,
                            size: host_payload.len() as u32,
                            chunks: chunks.len() as u16,
                        }
                        .to_json()
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                for chunk in chunks {
                    channel
                        .send(BytesMut::from(chunk.as_slice()))
                        .await
                        .unwrap();
                }
                loop {
                    match channel.poll().await {
                        Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                            let text = String::from_utf8_lossy(&message.data);
                            match ControlMessage::from_json(&text) {
                                Ok(ControlMessage::Ping { ts }) => {
                                    let _ = channel
                                        .send_text(&ControlMessage::Pong { ts }.to_json().unwrap())
                                        .await;
                                }
                                Ok(ControlMessage::Input { event }) => {
                                    let _ = input_seen_tx.send(event);
                                }
                                _ => {}
                            }
                        }
                        Some(DataChannelEvent::OnClose) | None => break,
                        _ => {}
                    }
                }
            });

            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let temp_dir =
                std::env::temp_dir().join(format!("mz-ffi-test-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(&temp_dir).unwrap();
            let identity_path = temp_dir.join("controller-identity.key");
            let pairing_path = temp_dir.join("controller-pairing.json");
            let request = FfiConnectRequest {
                ws_url,
                device_id: device_id.to_string(),
                password: password.to_string(),
                controller_name: "FFI 测试主控".to_string(),
                enable_video: false,
                enable_audio: false,
                tls_fingerprint: None,
                identity_path: Some(identity_path.display().to_string()),
                pairing_path: Some(pairing_path.display().to_string()),
            };
            let (event_tx, mut event_rx) = mpsc::unbounded_channel();
            let session_id = start_session_engine(rt, request, event_tx).expect("启动会话失败");

            let mut connected = None;
            let mut frame_event = None;
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline && (connected.is_none() || frame_event.is_none()) {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) => {
                        if event.kind == "error" {
                            panic!("收到错误事件: {}", event.label);
                        }
                        if event.kind == "connected" {
                            connected = Some(event);
                        } else if event.kind == "frame" {
                            frame_event = Some(event);
                        }
                    }
                    _ => break,
                }
            }
            let connected = connected.expect("未收到 connected 事件");
            assert_eq!(connected.session_id, session_id);
            assert_eq!(connected.peer_name, "FFI 测试主机");
            assert!(!connected.sas_code.is_empty());
            assert!(!connected.peer_trusted);
            assert!(connected.encrypted);
            let frame_event = frame_event.expect("未收到 frame 事件");
            assert_eq!(frame_event.frame_seq, 7);
            assert_eq!(frame_event.frame_width, 1280);
            assert_eq!(frame_event.frame_height, 720);
            assert_eq!(frame_event.frame_format, "jpeg");

            let frame = read_latest_frame(session_id.clone()).expect("未读取到最新帧");
            assert_eq!(frame.seq, 7);
            assert_eq!(frame.handle, 7);
            assert_eq!(frame.width, 1280);
            assert_eq!(frame.height, 720);
            assert_eq!(frame.format, "jpeg");
            assert_eq!(frame.bytes, payload);

            send_input(session_id.clone(), input_event("mouse_move")).expect("发送输入失败");
            let seen = tokio::time::timeout(Duration::from_secs(5), input_seen_rx.recv())
                .await
                .expect("等待主机收到输入超时")
                .expect("输入通道关闭");
            assert_eq!(seen, InputEvent::MouseMove { x: 0.5, y: 0.25 });

            close_session(session_id.clone());
            let mut closed = false;
            let close_deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < close_deadline {
                let remaining = close_deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) if event.kind == "closed" => {
                        closed = true;
                        break;
                    }
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
            assert!(closed, "未收到 closed 事件");
            assert!(send_input(session_id.clone(), input_event("mouse_move")).is_err());
            assert!(read_latest_frame(session_id).is_none());
            host_task.abort();
            let _ = std::fs::remove_dir_all(&temp_dir);
        });
    }

    #[test]
    fn connects_to_local_host_decodes_h264_track_to_rgba() {
        use openh264::encoder::Encoder;
        use openh264::formats::{RgbSliceU8, YUVBuffer};
        // 64×48 测试图（16 像素对齐，满足 H.264 宏块编码要求）。
        let width = 64usize;
        let height = 48usize;
        let mut rgb = vec![0u8; width * height * 3];
        for y in 0..height {
            for x in 0..width {
                let index = (y * width + x) * 3;
                rgb[index] = 200;
                rgb[index + 1] = (x * 4) as u8;
                rgb[index + 2] = (y * 5) as u8;
            }
        }
        let mut encoder = Encoder::new().expect("创建 OpenH264 编码器失败");
        let stream = encoder
            .encode(&YUVBuffer::from_rgb8_source(RgbSliceU8::new(
                &rgb,
                (width, height),
            )))
            .expect("OpenH264 编码失败");
        let annex_b = stream.to_vec();
        assert!(!annex_b.is_empty(), "应输出 Annex-B 码流");

        let rt = runtime();
        rt.block_on(async move {
            let device_id = "MZ-FFI-H264";
            let password = "123456";
            let mut host_runtime = HostRuntime::start(HostConfig {
                bind: "0.0.0.0:0".to_string(),
                device_id: device_id.to_string(),
                password: password.to_string(),
                name: "FFI H.264 测试主机".to_string(),
                platform: Platform::Linux,
                identity: Some(test_identity()),
                pairing: Some(PairingStore::in_memory()),
                require_confirmation: false,
            })
            .await
            .expect("启动 HostRuntime 失败");
            let ws_url = host_runtime.info().lan_ws_url.clone();

            let host_task = tokio::spawn(async move {
                let session = tokio::time::timeout(
                    Duration::from_secs(10),
                    host_runtime.accept_session_with_media(
                        Duration::from_secs(10),
                        true,
                        false,
                        1_000_000,
                    ),
                )
                .await
                .expect("等待主机接受超时")
                .expect("主机接受会话失败");
                assert!(session.has_video(), "应协商出 H.264 视频发送轨");
                let sender = session
                    .video_sender()
                    .await
                    .expect("读取视频发送句柄失败")
                    .expect("未协商出 H.264 视频轨");
                let channel = session.channel.clone();
                loop {
                    match channel.poll().await {
                        Some(DataChannelEvent::OnOpen) => break,
                        Some(DataChannelEvent::OnClose) | None => {
                            panic!("DataChannel 打开前关闭")
                        }
                        _ => {}
                    }
                }
                let mut sent = 0u32;
                let deadline = Instant::now() + Duration::from_secs(15);
                while Instant::now() < deadline && sent < 90 {
                    if sender
                        .write_h264(&annex_b, Duration::from_millis(33))
                        .await
                        .is_err()
                    {
                        break;
                    }
                    sent += 1;
                    tokio::time::sleep(Duration::from_millis(33)).await;
                }
                assert!(sent > 0, "应至少写入一帧 H.264 样本");
                let _ = tokio::time::timeout(Duration::from_secs(15), async {
                    loop {
                        match channel.poll().await {
                            Some(DataChannelEvent::OnClose) | None => break,
                            _ => {}
                        }
                    }
                })
                .await;
                session.close().await;
                sent
            });

            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let temp_dir =
                std::env::temp_dir().join(format!("mz-ffi-h264-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(&temp_dir).unwrap();
            let request = FfiConnectRequest {
                ws_url,
                device_id: device_id.to_string(),
                password: password.to_string(),
                controller_name: "FFI H.264 测试主控".to_string(),
                enable_video: true,
                enable_audio: false,
                tls_fingerprint: None,
                identity_path: Some(
                    temp_dir
                        .join("controller-identity.key")
                        .display()
                        .to_string(),
                ),
                pairing_path: Some(
                    temp_dir
                        .join("controller-pairing.json")
                        .display()
                        .to_string(),
                ),
            };
            let (event_tx, mut event_rx) = mpsc::unbounded_channel();
            let session_id = start_session_engine(rt, request, event_tx).expect("启动会话失败");

            let mut connected = None;
            let mut frame_event = None;
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline && frame_event.is_none() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) => {
                        if event.kind == "error" {
                            panic!("收到错误事件: {}", event.label);
                        }
                        if event.kind == "connected" {
                            connected = Some(event);
                        } else if event.kind == "frame" {
                            frame_event = Some(event);
                        }
                    }
                    _ => break,
                }
            }
            let connected = connected.expect("未收到 connected 事件");
            assert!(connected.video, "真实 FFI 请求应启用视频轨");
            assert_eq!(connected.peer_name, "FFI H.264 测试主机");
            let frame_event = frame_event.expect("未收到 H.264 解码后的 frame 事件");
            assert_eq!(frame_event.frame_format, "rgba");
            assert_eq!(frame_event.frame_width, 64);
            assert_eq!(frame_event.frame_height, 48);
            assert_eq!(frame_event.frame_bytes, (64 * 48 * 4) as u32);
            assert!(frame_event.frame_seq >= 1);

            let frame = read_latest_frame(session_id.clone()).expect("未读取到 RGBA 最新帧");
            assert_eq!(frame.format, "rgba");
            assert_eq!((frame.width, frame.height), (64, 48));
            assert_eq!(frame.bytes.len(), 64 * 48 * 4);
            let pixels = frame.bytes.as_chunks::<4>().0;
            assert!(
                pixels.iter().all(|pixel| pixel[3] == 255),
                "RGBA 帧 alpha 应全部不透明"
            );
            assert!(
                pixels.iter().any(|pixel| pixel[0] > 100),
                "RGBA 帧应保留红色分量"
            );

            close_session(session_id.clone());
            let mut closed = false;
            let close_deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < close_deadline {
                let remaining = close_deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) if event.kind == "closed" => {
                        closed = true;
                        break;
                    }
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
            assert!(closed, "未收到 closed 事件");
            let sent = tokio::time::timeout(Duration::from_secs(15), host_task)
                .await
                .expect("等待主机任务超时")
                .expect("主机任务异常");
            assert!(sent >= 1, "主机应至少发送一帧视频样本");
            let _ = std::fs::remove_dir_all(&temp_dir);
        });
    }

    #[test]
    fn c_abi_copies_latest_rgba_frame_and_reports_errors() {
        use crate::c_api::{mz_ffi_copy_latest_rgba, MzFfiFrameInfo};
        let session_id = format!("c-abi-{}", uuid::Uuid::new_v4());
        let (input_tx, _input_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(SessionShared::new(input_tx));
        let rgba = vec![
            200, 10, 20, 255, 30, 40, 50, 255, 60, 70, 80, 255, 90, 100, 110, 255,
        ];
        shared.store_frame(StoredFrame {
            handle: 9,
            seq: 9,
            width: 2,
            height: 2,
            format: "rgba".to_string(),
            bytes: rgba.clone(),
        });
        let (file_tx, _file_rx) = mpsc::unbounded_channel();
        let (clipboard_tx, _clipboard_rx) = mpsc::unbounded_channel();
        let (terminal_tx, _terminal_rx) = mpsc::unbounded_channel();
        let (cursor_mode_tx, _cursor_mode_rx) = mpsc::unbounded_channel();
        lock(sessions()).insert(
            session_id.clone(),
            Arc::new(SessionEntry {
                shared: Arc::clone(&shared),
                shutdown: Mutex::new(None),
                file_tx,
                file_control: Mutex::new(None),
                clipboard_tx,
                terminal_tx,
                cursor_mode_tx,
            }),
        );

        // 缓冲区不足：返回 -2 并给出所需尺寸/字节数。
        let mut small = [0u8; 4];
        let mut info = MzFfiFrameInfo::default();
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                session_id.as_ptr(),
                session_id.len(),
                small.as_mut_ptr(),
                small.len(),
                &mut info,
            )
        };
        assert_eq!(rc, -2);
        assert_eq!((info.width, info.height, info.seq), (2, 2, 9));
        assert_eq!(info.bytes, rgba.len());

        // 足够缓冲区：返回 0、写入像素与元数据。
        let mut dst = vec![0u8; rgba.len()];
        let mut info = MzFfiFrameInfo::default();
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                session_id.as_ptr(),
                session_id.len(),
                dst.as_mut_ptr(),
                dst.len(),
                &mut info,
            )
        };
        assert_eq!(rc, 0);
        assert_eq!((info.width, info.height, info.seq), (2, 2, 9));
        assert_eq!(info.bytes, rgba.len());
        assert_eq!(dst, rgba);

        // info 可为空指针；dst_len=0 查询也可返回 -2。
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                session_id.as_ptr(),
                session_id.len(),
                dst.as_mut_ptr(),
                dst.len(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(rc, 0);

        // 参数非法与会话不存在。
        let mut info = MzFfiFrameInfo::default();
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(std::ptr::null(), 3, dst.as_mut_ptr(), dst.len(), &mut info)
        };
        assert_eq!(rc, -1);
        let invalid_utf8 = [0xffu8, 0xfe];
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                invalid_utf8.as_ptr(),
                invalid_utf8.len(),
                dst.as_mut_ptr(),
                dst.len(),
                &mut info,
            )
        };
        assert_eq!(rc, -1);
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                session_id.as_ptr(),
                session_id.len(),
                std::ptr::null_mut(),
                4,
                &mut info,
            )
        };
        assert_eq!(rc, -1);
        let missing = "c-abi-missing";
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                missing.as_ptr(),
                missing.len(),
                dst.as_mut_ptr(),
                dst.len(),
                &mut info,
            )
        };
        assert_eq!(rc, 1);
        assert_eq!(info.bytes, 0);

        // 非 RGBA（JPEG 回退）帧不参与平台纹理拷贝。
        shared.store_frame(StoredFrame {
            handle: 10,
            seq: 10,
            width: 2,
            height: 2,
            format: "jpeg".to_string(),
            bytes: vec![0xFF, 0xD8],
        });
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                session_id.as_ptr(),
                session_id.len(),
                dst.as_mut_ptr(),
                dst.len(),
                &mut info,
            )
        };
        assert_eq!(rc, 1);

        // 关闭会话后不再可拷贝。
        close_session(session_id.clone());
        let rc = unsafe {
            mz_ffi_copy_latest_rgba(
                session_id.as_ptr(),
                session_id.len(),
                dst.as_mut_ptr(),
                dst.len(),
                &mut info,
            )
        };
        assert_eq!(rc, 1);
    }

    #[test]
    fn sends_file_to_local_host_over_ffi_session() {
        use mz_core::file::FILE_CHUNK_SIZE;
        use std::fs;

        let rt = runtime();
        rt.block_on(async move {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let base = std::env::temp_dir()
                .join(format!("mz-ffi-file-{}-{unique}", std::process::id()));
            let recv_dir = base.join("recv");
            let send_dir = base.join("send");
            fs::create_dir_all(&recv_dir).unwrap();
            fs::create_dir_all(&send_dir).unwrap();
            let data: Vec<u8> = (0..(FILE_CHUNK_SIZE * 2 + 4321))
                .map(|i| ((i * 13 + 5) % 251) as u8)
                .collect();
            let sender_path = send_dir.join("ffi-report.bin");
            fs::write(&sender_path, &data).unwrap();
            let expected_hash = mz_core::file::sha256_hex(&data);

            let device_id = "MZ-FFI-FILE";
            let password = "123456";
            let mut host_runtime = HostRuntime::start(HostConfig {
                bind: "0.0.0.0:0".to_string(),
                device_id: device_id.to_string(),
                password: password.to_string(),
                name: "FFI 文件测试主机".to_string(),
                platform: Platform::Linux,
                identity: Some(test_identity()),
                pairing: Some(PairingStore::in_memory()),
                require_confirmation: false,
            })
            .await
            .expect("启动 HostRuntime 失败");
            let ws_url = host_runtime.info().lan_ws_url.clone();
            let host_recv = recv_dir.clone();
            let host_task = tokio::spawn(async move {
                let mut session = tokio::time::timeout(
                    Duration::from_secs(10),
                    host_runtime.accept_session_with_media(
                        Duration::from_secs(10),
                        false,
                        false,
                        1_000_000,
                    ),
                )
                .await
                .expect("等待主机接受超时")
                .expect("主机接受会话失败");
                let control = session.channel.clone();
                let file_channel = tokio::time::timeout(
                    Duration::from_secs(10),
                    session.wait_file_channel(Duration::from_secs(10)),
                )
                .await
                .expect("等待 file DataChannel 超时")
                .expect("主控端未创建 file DataChannel");
                let mut receiver = FileReceiver::new(FileReceiveConfig::new(host_recv))
                    .expect("创建 FileReceiver 失败");
                let mut finished = false;
                while !finished {
                    tokio::select! {
                        event = control.poll() => {
                            match event {
                                Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                                    let text = String::from_utf8_lossy(&message.data);
                                    if let Ok(msg) = ControlMessage::from_json(&text) {
                                        if let Some(reply) = receiver.on_control(msg) {
                                            let is_result = matches!(reply, ControlMessage::FileResult { .. });
                                            if let Ok(json) = reply.to_json() {
                                                let _ = control.send_text(&json).await;
                                            }
                                            finished = is_result;
                                        }
                                    }
                                }
                                Some(DataChannelEvent::OnClose) | None => break,
                                _ => {}
                            }
                        }
                        event = file_channel.poll() => {
                            match event {
                                Some(DataChannelEvent::OnMessage(message)) if !message.is_string => {
                                    if let Some(reply) = receiver.on_chunk(&message.data) {
                                        let is_result = matches!(reply, ControlMessage::FileResult { .. });
                                        if let Ok(json) = reply.to_json() {
                                            let _ = control.send_text(&json).await;
                                        }
                                        finished = is_result;
                                    }
                                }
                                Some(DataChannelEvent::OnClose) | None => break,
                                _ => {}
                            }
                        }
                    }
                }
                let _ = tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        match control.poll().await {
                            Some(DataChannelEvent::OnClose) | None => break,
                            _ => {}
                        }
                    }
                })
                .await;
                session.close().await;
                assert!(!receiver.is_active(), "传输结束后不应仍有进行中的接收");
            });

            let request = FfiConnectRequest {
                ws_url,
                device_id: device_id.to_string(),
                password: password.to_string(),
                controller_name: "FFI 文件测试主控".to_string(),
                enable_video: false,
                enable_audio: false,
                tls_fingerprint: None,
                identity_path: Some(
                    base.join("controller-identity.key").display().to_string(),
                ),
                pairing_path: None,
            };
            let (event_tx, mut event_rx) = mpsc::unbounded_channel();
            let session_id = start_session_engine(rt, request, event_tx).expect("启动会话失败");
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut connected = false;
            while Instant::now() < deadline && !connected {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) if event.kind == "connected" => connected = true,
                    Ok(Some(event)) if event.kind == "error" => {
                        panic!("收到错误事件: {}", event.label)
                    }
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
            assert!(connected, "未收到 connected 事件");

            // 参数与会话校验。
            assert!(send_file(session_id.clone(), "   ".to_string(), None)
                .await
                .is_err());
            assert!(send_file(
                "missing-session".to_string(),
                sender_path.display().to_string(),
                None,
            )
            .await
            .is_err());

            let report = send_file(
                session_id.clone(),
                sender_path.display().to_string(),
                Some("ffi-file-1".to_string()),
            )
            .await
            .expect("发送文件失败");
            assert_eq!(report.file_id, "ffi-file-1");
            assert_eq!(report.name, "ffi-report.bin");
            assert_eq!(report.size, data.len() as u64);
            assert_eq!(report.sha256, expected_hash);
            assert_eq!(report.resumed_from, 0);
            assert_eq!(report.chunks_sent, 3);

            let mut progress_events = Vec::new();
            while let Ok(event) = event_rx.try_recv() {
                if event.kind == "file_progress" && event.file_id == "ffi-file-1" {
                    progress_events.push(event);
                }
            }
            assert!(!progress_events.is_empty(), "应收到 file_progress 事件");
            assert!(progress_events
                .iter()
                .all(|event| event.file_total_bytes == data.len() as u64));
            assert!(progress_events.iter().any(|event| {
                event.file_sent_bytes == data.len() as u64 && event.file_chunks_sent == 3
            }));
            assert!(cancel_file_transfer("missing-session".to_string(), "f".to_string()).is_err());
            assert!(pause_file_transfer(
                "missing-session".to_string(),
                "f".to_string(),
                true
            )
            .is_err());

            close_session(session_id.clone());
            tokio::time::timeout(Duration::from_secs(10), host_task)
                .await
                .expect("等待主机任务超时")
                .expect("主机任务异常");
            let received = recv_dir.join("ffi-report.bin");
            assert_eq!(fs::read(&received).expect("读取接收文件失败"), data);
            assert_eq!(
                mz_core::file::sha256_file(&received).unwrap().1,
                expected_hash
            );
            let _ = fs::remove_dir_all(&base);
        });
    }

    #[test]
    fn rejects_file_when_receiver_free_space_insufficient_over_ffi_session() {
        use std::fs;

        let rt = runtime();
        rt.block_on(async move {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let base = std::env::temp_dir()
                .join(format!("mz-ffi-file-space-{}-{unique}", std::process::id()));
            let recv_dir = base.join("recv");
            let send_dir = base.join("send");
            fs::create_dir_all(&recv_dir).unwrap();
            fs::create_dir_all(&send_dir).unwrap();
            let data = vec![0x5Au8; 128 * 1024];
            let sender_path = send_dir.join("ffi-space.bin");
            fs::write(&sender_path, &data).unwrap();

            let device_id = "MZ-FFI-SPACE";
            let password = "123456";
            let mut host_runtime = HostRuntime::start(HostConfig {
                bind: "0.0.0.0:0".to_string(),
                device_id: device_id.to_string(),
                password: password.to_string(),
                name: "FFI 空间不足测试主机".to_string(),
                platform: Platform::Linux,
                identity: Some(test_identity()),
                pairing: Some(PairingStore::in_memory()),
                require_confirmation: false,
            })
            .await
            .expect("启动 HostRuntime 失败");
            let ws_url = host_runtime.info().lan_ws_url.clone();
            let host_recv = recv_dir.clone();
            let host_task = tokio::spawn(async move {
                let mut session = tokio::time::timeout(
                    Duration::from_secs(10),
                    host_runtime.accept_session_with_media(
                        Duration::from_secs(10),
                        false,
                        false,
                        1_000_000,
                    ),
                )
                .await
                .expect("等待主机接受超时")
                .expect("主机接受会话失败");
                let control = session.channel.clone();
                let file_channel = tokio::time::timeout(
                    Duration::from_secs(10),
                    session.wait_file_channel(Duration::from_secs(10)),
                )
                .await
                .expect("等待 file DataChannel 超时")
                .expect("主控端未创建 file DataChannel");
                // min_free_bytes=u64::MAX 强制触发磁盘空间不足拒绝。
                let mut receiver = FileReceiver::new(
                    FileReceiveConfig::new(host_recv).with_min_free_bytes(u64::MAX),
                )
                .expect("创建 FileReceiver 失败");
                let mut saw_reject = false;
                let mut finished = false;
                while !finished {
                    tokio::select! {
                        event = control.poll() => {
                            match event {
                                Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                                    let text = String::from_utf8_lossy(&message.data);
                                    if let Ok(msg) = ControlMessage::from_json(&text) {
                                        if let Some(reply) = receiver.on_control(msg) {
                                            if matches!(
                                                &reply,
                                                ControlMessage::FileReject { reason, .. }
                                                    if reason == "insufficient_space"
                                            ) {
                                                saw_reject = true;
                                            }
                                            if let Ok(json) = reply.to_json() {
                                                let _ = control.send_text(&json).await;
                                            }
                                            finished = saw_reject;
                                        }
                                    }
                                }
                                Some(DataChannelEvent::OnClose) | None => break,
                                _ => {}
                            }
                        }
                        event = file_channel.poll() => {
                            match event {
                                Some(DataChannelEvent::OnMessage(message)) if !message.is_string => {
                                    if let Some(reply) = receiver.on_chunk(&message.data) {
                                        if let Ok(json) = reply.to_json() {
                                            let _ = control.send_text(&json).await;
                                        }
                                    }
                                }
                                Some(DataChannelEvent::OnClose) | None => break,
                                _ => {}
                            }
                        }
                    }
                }
                let _ = tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        match control.poll().await {
                            Some(DataChannelEvent::OnClose) | None => break,
                            _ => {}
                        }
                    }
                })
                .await;
                session.close().await;
                assert!(saw_reject, "接收端应返回 insufficient_space 拒绝");
                assert!(!receiver.is_active(), "拒绝后不应处于活动接收状态");
            });

            let request = FfiConnectRequest {
                ws_url,
                device_id: device_id.to_string(),
                password: password.to_string(),
                controller_name: "FFI 空间不足测试主控".to_string(),
                enable_video: false,
                enable_audio: false,
                tls_fingerprint: None,
                identity_path: Some(base.join("controller-identity.key").display().to_string()),
                pairing_path: None,
            };
            let (event_tx, mut event_rx) = mpsc::unbounded_channel();
            let session_id = start_session_engine(rt, request, event_tx).expect("启动会话失败");
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut connected = false;
            while Instant::now() < deadline && !connected {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) if event.kind == "connected" => connected = true,
                    Ok(Some(event)) if event.kind == "error" => {
                        panic!("收到错误事件: {}", event.label)
                    }
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
            assert!(connected, "未收到 connected 事件");

            let error = send_file(
                session_id.clone(),
                sender_path.display().to_string(),
                Some("ffi-space-1".to_string()),
            )
            .await
            .expect_err("磁盘空间不足时应拒绝发送");
            assert!(
                error.contains("磁盘空间不足"),
                "错误应包含中文空间不足提示: {error}"
            );
            assert!(
                error.contains("insufficient_space"),
                "错误应包含机器可读原因: {error}"
            );

            close_session(session_id);
            tokio::time::timeout(Duration::from_secs(10), host_task)
                .await
                .expect("等待主机任务超时")
                .expect("主机任务异常");
            let entries: Vec<String> = fs::read_dir(&recv_dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
                .collect();
            assert!(
                entries.is_empty(),
                "空间不足拒绝后接收目录不应创建文件或分片: {entries:?}"
            );
            let _ = fs::remove_dir_all(&base);
        });
    }

    #[test]
    fn cancels_pauses_and_resumes_file_transfer_over_ffi_session() {
        use mz_core::file::FILE_CHUNK_SIZE;
        use std::fs;

        let rt = runtime();
        rt.block_on(async move {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let base = std::env::temp_dir()
                .join(format!("mz-ffi-file-cancel-{}-{unique}", std::process::id()));
            let recv_dir = base.join("recv");
            let send_dir = base.join("send");
            fs::create_dir_all(&recv_dir).unwrap();
            fs::create_dir_all(&send_dir).unwrap();
            let chunk_count = 160usize;
            let data: Vec<u8> = (0..(FILE_CHUNK_SIZE * chunk_count + 4321))
                .map(|i| ((i * 17 + 3) % 251) as u8)
                .collect();
            let expected_hash = mz_core::file::sha256_hex(&data);
            let sender_path = send_dir.join("ffi-cancel.bin");
            fs::write(&sender_path, &data).unwrap();

            let device_id = "MZ-FFI-CANCEL";
            let password = "123456";
            let mut host_runtime = HostRuntime::start(HostConfig {
                bind: "0.0.0.0:0".to_string(),
                device_id: device_id.to_string(),
                password: password.to_string(),
                name: "FFI 文件取消测试主机".to_string(),
                platform: Platform::Linux,
                identity: Some(test_identity()),
                pairing: Some(PairingStore::in_memory()),
                require_confirmation: false,
            })
            .await
            .expect("启动 HostRuntime 失败");
            let ws_url = host_runtime.info().lan_ws_url.clone();
            let host_recv = recv_dir.clone();
            let host_task = tokio::spawn(async move {
                let mut session = tokio::time::timeout(
                    Duration::from_secs(10),
                    host_runtime.accept_session_with_media(
                        Duration::from_secs(10),
                        false,
                        false,
                        1_000_000,
                    ),
                )
                .await
                .expect("等待主机接受超时")
                .expect("主机接受会话失败");
                let control = session.channel.clone();
                let file_channel = tokio::time::timeout(
                    Duration::from_secs(10),
                    session.wait_file_channel(Duration::from_secs(10)),
                )
                .await
                .expect("等待 file DataChannel 超时")
                .expect("主控端未创建 file DataChannel");
                let mut receiver = FileReceiver::new(FileReceiveConfig::new(host_recv))
                    .expect("创建 FileReceiver 失败");
                let mut finished = false;
                while !finished {
                    tokio::select! {
                        event = control.poll() => {
                            match event {
                                Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                                    let text = String::from_utf8_lossy(&message.data);
                                    if let Ok(msg) = ControlMessage::from_json(&text) {
                                        if let Some(reply) = receiver.on_control(msg) {
                                            let is_result = matches!(reply, ControlMessage::FileResult { .. });
                                            if let Ok(json) = reply.to_json() {
                                                let _ = control.send_text(&json).await;
                                            }
                                            if is_result {
                                                finished = true;
                                            }
                                        }
                                    }
                                }
                                Some(DataChannelEvent::OnClose) | None => break,
                                _ => {}
                            }
                        }
                        event = file_channel.poll() => {
                            match event {
                                Some(DataChannelEvent::OnMessage(message)) if !message.is_string => {
                                    if let Some(reply) = receiver.on_chunk(&message.data) {
                                        let is_result = matches!(reply, ControlMessage::FileResult { .. });
                                        if let Ok(json) = reply.to_json() {
                                            let _ = control.send_text(&json).await;
                                        }
                                        if is_result {
                                            finished = true;
                                        }
                                    }
                                    tokio::time::sleep(Duration::from_millis(3)).await;
                                }
                                Some(DataChannelEvent::OnClose) | None => break,
                                _ => {}
                            }
                        }
                    }
                }
                let _ = tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        match control.poll().await {
                            Some(DataChannelEvent::OnClose) | None => break,
                            _ => {}
                        }
                    }
                })
                .await;
                session.close().await;
                finished
            });

            let request = FfiConnectRequest {
                ws_url,
                device_id: device_id.to_string(),
                password: password.to_string(),
                controller_name: "FFI 文件取消测试主控".to_string(),
                enable_video: false,
                enable_audio: false,
                tls_fingerprint: None,
                identity_path: Some(
                    base.join("controller-identity.key").display().to_string(),
                ),
                pairing_path: None,
            };
            let (event_tx, mut event_rx) = mpsc::unbounded_channel();
            let session_id = start_session_engine(rt, request, event_tx).expect("启动会话失败");
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut connected = false;
            while Instant::now() < deadline && !connected {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) if event.kind == "connected" => connected = true,
                    Ok(Some(event)) if event.kind == "error" => {
                        panic!("收到错误事件: {}", event.label)
                    }
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
            assert!(connected, "未收到 connected 事件");

            let file_id_1 = "ffi-cancel-1";
            let sender_task = tokio::spawn(send_file(
                session_id.clone(),
                sender_path.display().to_string(),
                Some(file_id_1.to_string()),
            ));
            let mut latest_sent = 0u64;
            let first_progress = tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let event = event_rx.recv().await.expect("事件流关闭");
                    if event.kind == "file_progress" && event.file_id == file_id_1 {
                        latest_sent = event.file_sent_bytes;
                        if latest_sent > 0 {
                            break event;
                        }
                    }
                }
            })
            .await
            .expect("等待首次文件进度超时");
            assert_eq!(first_progress.file_total_bytes, data.len() as u64);
            assert!(first_progress.file_chunks_sent > 0);

            // 暂停后不应继续发送分块（等待已缓冲分块排空后观察 350ms）。
            pause_file_transfer(session_id.clone(), file_id_1.to_string(), true)
                .expect("暂停文件传输失败");
            tokio::time::sleep(Duration::from_millis(350)).await;
            let mut paused_sent = latest_sent;
            while let Ok(event) = event_rx.try_recv() {
                if event.kind == "file_progress" && event.file_id == file_id_1 {
                    paused_sent = paused_sent.max(event.file_sent_bytes);
                }
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
            while let Ok(event) = event_rx.try_recv() {
                if event.kind == "file_progress" && event.file_id == file_id_1 {
                    assert_eq!(
                        event.file_sent_bytes, paused_sent,
                        "暂停期间不应继续发送分块"
                    );
                }
            }
            assert!(
                paused_sent < data.len() as u64,
                "暂停应发生在文件发送完成之前"
            );

            // 继续后接收到更大进度。
            pause_file_transfer(session_id.clone(), file_id_1.to_string(), false)
                .expect("继续文件传输失败");
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let event = event_rx.recv().await.expect("事件流关闭");
                    if event.kind == "file_progress"
                        && event.file_id == file_id_1
                        && event.file_sent_bytes > paused_sent
                    {
                        break;
                    }
                }
            })
            .await
            .expect("等待继续后的文件进度超时");

            // 取消：发送任务失败并提示已取消，接收端保留 .part 分片。
            cancel_file_transfer(session_id.clone(), file_id_1.to_string())
                .expect("取消文件传输失败");
            let cancelled = sender_task.await.expect("发送任务异常");
            let error = cancelled.expect_err("取消后发送应失败");
            assert!(error.contains("取消"), "错误应提示已取消: {error}");
            let mut part_seen = false;
            for _ in 0..40 {
                if let Ok(entries) = fs::read_dir(&recv_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.starts_with(".mz-") && name.ends_with(".part") {
                            part_seen = true;
                            break;
                        }
                    }
                }
                if part_seen {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(part_seen, "取消后应保留 .part 临时分片用于续传");
            assert!(!recv_dir.join("ffi-cancel.bin").exists());

            // 再次发送同一文件：从保留分片续传并完成。
            let report = send_file(
                session_id.clone(),
                sender_path.display().to_string(),
                Some("ffi-cancel-2".to_string()),
            )
            .await
            .expect("续传发送失败");
            assert_eq!(report.file_id, "ffi-cancel-2");
            assert!(report.resumed_from > 0, "续传应从保留分片之后开始");
            assert!(report.chunks_sent < (chunk_count + 1) as u64);
            assert_eq!(report.sha256, expected_hash);

            close_session(session_id.clone());
            let finished = tokio::time::timeout(Duration::from_secs(10), host_task)
                .await
                .expect("等待主机任务超时")
                .expect("主机任务异常");
            assert!(finished);
            let received = recv_dir.join("ffi-cancel.bin");
            assert_eq!(fs::read(&received).expect("读取接收文件失败"), data);
            assert_eq!(
                mz_core::file::sha256_file(&received).unwrap().1,
                expected_hash
            );
            let _ = fs::remove_dir_all(&base);
        });
    }

    #[test]
    fn exchanges_clipboard_text_with_local_host_over_ffi_session() {
        let rt = runtime();
        rt.block_on(async move {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let base = std::env::temp_dir()
                .join(format!("mz-ffi-clipboard-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(&base).unwrap();
            let device_id = "MZ-FFI-CLIP";
            let password = "123456";
            let mut host_runtime = HostRuntime::start(HostConfig {
                bind: "0.0.0.0:0".to_string(),
                device_id: device_id.to_string(),
                password: password.to_string(),
                name: "FFI 剪贴板测试主机".to_string(),
                platform: Platform::Linux,
                identity: Some(test_identity()),
                pairing: Some(PairingStore::in_memory()),
                require_confirmation: false,
            })
            .await
            .expect("启动 HostRuntime 失败");
            let ws_url = host_runtime.info().lan_ws_url.clone();
            let host_task = tokio::spawn(async move {
                let session = tokio::time::timeout(
                    Duration::from_secs(10),
                    host_runtime.accept_session_with_media(
                        Duration::from_secs(10),
                        false,
                        false,
                        1_000_000,
                    ),
                )
                .await
                .expect("等待主机接受超时")
                .expect("主机接受会话失败");
                let channel = session.channel.clone();
                let mut opened = false;
                let mut received: Option<String> = None;
                loop {
                    match channel.poll().await {
                        Some(DataChannelEvent::OnOpen) if !opened => {
                            opened = true;
                            let json = ControlMessage::Clipboard {
                                text: "来自被控端的剪贴板文本".to_string(),
                            }
                            .to_json()
                            .unwrap();
                            channel.send_text(&json).await.unwrap();
                        }
                        Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                            let text = String::from_utf8_lossy(&message.data);
                            if let Ok(ControlMessage::Clipboard { text }) =
                                ControlMessage::from_json(&text)
                            {
                                received = Some(text);
                                break;
                            }
                        }
                        Some(DataChannelEvent::OnClose) | None => break,
                        _ => {}
                    }
                }
                session.close().await;
                received
            });
            let request = FfiConnectRequest {
                ws_url,
                device_id: device_id.to_string(),
                password: password.to_string(),
                controller_name: "FFI 剪贴板测试主控".to_string(),
                enable_video: false,
                enable_audio: false,
                tls_fingerprint: None,
                identity_path: Some(base.join("controller-identity.key").display().to_string()),
                pairing_path: None,
            };
            let (event_tx, mut event_rx) = mpsc::unbounded_channel();
            let session_id = start_session_engine(rt, request, event_tx).expect("启动会话失败");
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut connected = false;
            let mut remote_clipboard: Option<String> = None;
            while Instant::now() < deadline && (!connected || remote_clipboard.is_none()) {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, event_rx.recv()).await {
                    Ok(Some(event)) if event.kind == "connected" => connected = true,
                    Ok(Some(event)) if event.kind == "clipboard" => {
                        remote_clipboard = Some(event.clipboard);
                    }
                    Ok(Some(event)) if event.kind == "error" => {
                        panic!("收到错误事件: {}", event.label)
                    }
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
            assert!(connected, "未收到 connected 事件");
            assert_eq!(remote_clipboard.as_deref(), Some("来自被控端的剪贴板文本"));

            assert!(send_clipboard("missing-session".to_string(), "文本".to_string()).is_err());
            assert!(send_clipboard(session_id.clone(), String::new()).is_err());
            send_clipboard(session_id.clone(), "来自主控端的剪贴板文本".to_string())
                .expect("发送剪贴板失败");
            let received = tokio::time::timeout(Duration::from_secs(10), host_task)
                .await
                .expect("等待主机任务超时")
                .expect("主机任务异常");
            assert_eq!(received.as_deref(), Some("来自主控端的剪贴板文本"));
            close_session(session_id);
            let _ = std::fs::remove_dir_all(&base);
        });
    }
}
