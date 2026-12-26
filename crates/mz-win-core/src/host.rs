//! Windows 被控端：通过局域网信令接受主控连接，持续截屏推流并执行远端输入。

use crate::audio::WindowsAudioLoopback;
use crate::capture::WindowsScreen;
use crate::clipboard::{
    read_clipboard_image, read_clipboard_text, write_clipboard_image, write_clipboard_text,
};
use crate::cursor::CursorTracker;
use crate::display::{enumerate_monitors, enumerate_windows, MonitorSelector};
use crate::h264::{crop_to_multiple_of_16, video_dimensions, H264Encoder};
use crate::input::{post_window_mouse, post_window_wheel, WindowMouseEvent, WindowsInput};
use crate::power::KeepAwake;
use crate::privacy::WindowsPrivacyScreen;
use crate::terminal::TerminalManager;
use anyhow::{Context, Result};
use base64::Engine as _;
use bytes::BytesMut;
use mz_core::audio::{OpusAudioEncoder, DEFAULT_AUDIO_BITRATE_BPS, OPUS_FRAME_MS};
use mz_core::identity::DeviceIdentity;
use mz_core::image::{decode_jpeg, encode_jpeg, scale_down, RgbImage};
use mz_core::pairing::PairingStore;
use mz_core::stream::{
    encode_frame_chunks, truncate_clipboard, ControlMessage, InputEvent, MonitorDescription,
    TouchPhase, WindowDescription, CLIPBOARD_IMAGE_MAX_BYTES, CLIPBOARD_IMAGE_MAX_WIDTH,
};
use mz_core::{Platform, REDACTED_SECRET};
use mz_lan::frame_flow::{next_frame_deadline, FrameDeduper};
use mz_lan::{
    AdaptiveBitrate, AudioSampleSender, FileReceiveConfig, FileReceiver, HostConfig, HostInfo,
    HostRuntime, HostSession,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant as StdInstant};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, Instant};
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelMessage};
use webrtc::peer_connection::RTCPeerConnectionState;

/// 直连模式（TLS/WSS）运行参数。
#[derive(Clone, Debug)]
pub struct DirectHostTlsOptions {
    /// 直连 WSS 网关监听地址，默认 `0.0.0.0:8443`。
    pub bind: String,
    /// 自签名证书/私钥持久化目录（重启后证书指纹保持不变）。
    pub cert_dir: std::path::PathBuf,
    /// 额外写入证书 SAN 的域名（如 DDNS 域名）。
    pub extra_sans: Vec<String>,
}

/// Windows 被控端运行参数。
#[derive(Clone)]
pub struct WindowsHostOptions {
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
    /// 直连模式配置；`None` 时为明文局域网 `ws://` 模式。
    pub direct: Option<DirectHostTlsOptions>,
    /// 设备长期 Ed25519 身份；`None` 时使用默认身份文件（持久化）。
    pub identity: Option<Arc<DeviceIdentity>>,
    /// 已配对主控记录；`None` 时使用默认配对记录文件。
    pub pairing: Option<PairingStore>,
    /// 是否要求终端交互确认主控连接请求（默认 `true`；`--auto-accept` 设为 `false`）。
    pub require_confirmation: bool,
    /// 远端会话期间开启隐私屏（本地显示器黑屏并排除抓屏；默认 `false`，`--privacy-screen` 开启）。
    pub privacy_screen: bool,
    /// 要捕获与控制的显示器（默认主显示器；命令行 `--monitor primary|编号`）。
    pub monitor: MonitorSelector,
    /// 文件接收目录；`Some` 时启用文件接收（默认 `None` 关闭；命令行 `--file-dir 目录`）。
    pub file_transfer_dir: Option<PathBuf>,
    /// 接收每个文件前是否在终端逐文件确认（默认 `true`；与 `require_confirmation` 一致，`--auto-accept` 时默认关闭，可用 `--file-confirm` 强制开启）。
    pub file_confirm: bool,
    /// 是否通过 WASAPI loopback 采集系统播放并发送 Opus 音频轨（默认 `false`；命令行 `--audio`）。
    pub audio: bool,
    /// 诊断用：用 440Hz 测试音替代 WASAPI loopback（需同时开启 `audio`）。
    pub audio_test_tone: bool,
    /// 强制使用软件 H.264 编码器（跳过硬件 MFT，默认 `false`）。
    pub software_encoder: bool,
    /// 远程会话期间阻止系统休眠/熄屏（命令行 `--keep-awake`）。
    pub keep_awake: bool,
    /// 是否允许主控端打开远程终端（默认 `true`；`--no-terminal` 关闭）。
    pub terminal_enabled: bool,
}

impl std::fmt::Debug for WindowsHostOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowsHostOptions")
            .field("bind", &self.bind)
            .field("device_id", &self.device_id)
            .field("password", &REDACTED_SECRET)
            .field("name", &self.name)
            .field("fps", &self.fps)
            .field("max_width", &self.max_width)
            .field("quality", &self.quality)
            .field("direct", &self.direct)
            .field("identity", &self.identity)
            .field("pairing", &self.pairing)
            .field("require_confirmation", &self.require_confirmation)
            .field("privacy_screen", &self.privacy_screen)
            .field("monitor", &self.monitor)
            .field("file_transfer_dir", &self.file_transfer_dir)
            .field("file_confirm", &self.file_confirm)
            .field("audio", &self.audio)
            .field("audio_test_tone", &self.audio_test_tone)
            .field("software_encoder", &self.software_encoder)
            .field("keep_awake", &self.keep_awake)
            .field("terminal_enabled", &self.terminal_enabled)
            .finish()
    }
}

impl Default for WindowsHostOptions {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:8080".to_string(),
            device_id: "MZ-8F3K-2Q".to_string(),
            password: String::new(),
            name: "Windows 工作站".to_string(),
            fps: 10,
            max_width: 1280,
            quality: 65,
            direct: None,
            identity: None,
            pairing: None,
            require_confirmation: true,
            privacy_screen: false,
            monitor: MonitorSelector::Primary,
            file_transfer_dir: None,
            file_confirm: true,
            audio: false,
            audio_test_tone: false,
            software_encoder: false,
            keep_awake: false,
            terminal_enabled: true,
        }
    }
}

fn direct_port(bind: &str) -> u16 {
    bind.rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .unwrap_or(8443)
}

/// 尝试为直连 WSS 监听端口添加 Windows 防火墙入站规则（幂等；失败不阻塞启动，仅提示手动命令）。
fn ensure_direct_firewall_rule(port: u16) {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let rule_name = format!("CatClawRemote Direct WSS {port}");
    let exists = Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "show",
            "rule",
            &format!("name={rule_name}"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);
    if exists {
        tracing::info!(port, rule = %rule_name, "Windows 防火墙直连规则已存在");
        return;
    }
    let output = Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={rule_name}"),
            "dir=in",
            "action=allow",
            "protocol=TCP",
            &format!("localport={port}"),
            "profile=any",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match output {
        Ok(out) if out.status.success() => {
            tracing::info!(port, rule = %rule_name, "已添加 Windows 防火墙直连入站规则（TCP）");
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(
                port,
                %stderr,
                "自动添加 Windows 防火墙规则失败（需管理员权限）；请手动执行：netsh advfirewall firewall add rule name=\"{rule_name}\" dir=in action=allow protocol=TCP localport={port}"
            );
        }
        Err(err) => {
            tracing::warn!(%err, "执行 netsh 添加防火墙规则失败（可手动放行 TCP {port}）");
        }
    }
}

/// 已启动并完成注册的 Windows 被控端；销毁或 `shutdown` 时关闭网关。
pub struct WindowsHostHandle {
    pub info: HostInfo,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl WindowsHostHandle {
    /// 初始化目标显示器捕获与输入注入，并启动局域网网关与服务任务。
    pub async fn start(options: WindowsHostOptions) -> Result<Self> {
        let screen = WindowsScreen::new_for_monitor(&options.monitor)
            .context("初始化 Windows 屏幕捕获失败")?;
        let input = WindowsInput::new_for_monitor(screen.monitor())
            .context("初始化 Windows 输入注入失败")?;
        let host_config = HostConfig {
            bind: options.bind.clone(),
            device_id: options.device_id.clone(),
            password: options.password.clone(),
            name: options.name.clone(),
            platform: Platform::Windows,
            identity: options.identity.clone(),
            pairing: options.pairing.clone(),
            require_confirmation: options.require_confirmation,
        };
        let runtime = match &options.direct {
            Some(direct) => {
                ensure_direct_firewall_rule(direct_port(&direct.bind));
                HostRuntime::start_direct(
                    host_config,
                    &direct.bind,
                    &direct.cert_dir,
                    &direct.extra_sans,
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
                res = serve_loop(runtime, screen, input, options) => res,
            };
            if let Err(err) = result {
                tracing::error!(%err, "Windows 被控端服务退出");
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

impl Drop for WindowsHostHandle {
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
    mut screen: WindowsScreen,
    mut input: WindowsInput,
    options: WindowsHostOptions,
) -> Result<()> {
    let (width, height) = screen.size();
    tracing::info!(
        device_id = %options.device_id,
        screen = format!("{width}x{height}"),
        monitor = %screen.monitor().summary(),
        capture = screen.backend(),
        fps = options.fps,
        max_width = options.max_width,
        quality = options.quality,
        audio = options.audio,
        "Windows 被控端就绪，等待主控连接"
    );
    let initial_video_bitrate = video_bitrate(&SessionTuning::from_options(&options));
    let _keep_awake = options.keep_awake.then(KeepAwake::start);
    // 终端跨主控会话保留：断线/重连后 PowerShell 进程继续运行，输出暂存在管理器缓冲区。
    let terminal = TerminalManager::new();
    loop {
        let session = match runtime
            .accept_session_with_media(
                Duration::from_secs(24 * 3600),
                true,
                // 主控端可能默认携带 m=audio（Android 播放端）；即使本机未启用 --audio，
                // 也要协商一条空音频轨，避免 SDP m-line 数量不匹配导致整场连接失败。
                true,
                initial_video_bitrate,
            )
            .await
        {
            Ok(session) => session,
            Err(err) => {
                // 主控端在握手途中超时/断开不应让被控服务退出，继续等待下一次连接。
                tracing::warn!(error = %format!("{err:#}"), "接受主控会话失败，继续等待新连接");
                tokio::time::sleep(Duration::from_millis(300)).await;
                continue;
            }
        };
        let session_id = session.session_id.clone();
        let result = {
            let session_task =
                handle_session(&mut screen, &mut input, &options, session, &terminal);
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

/// 单次会话内可被主控端 `Config` 消息动态调整的串流参数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SessionTuning {
    fps: u64,
    max_width: u16,
    quality: u8,
}

impl SessionTuning {
    fn from_options(options: &WindowsHostOptions) -> Self {
        Self {
            fps: options.fps.clamp(1, 60) as u64,
            max_width: options.max_width.min(3840),
            quality: options.quality.clamp(1, 100),
        }
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis((1000 / self.fps).max(16))
    }

    fn apply(&mut self, fps: Option<u32>, max_width: Option<u16>, quality: Option<u8>) {
        if let Some(fps) = fps {
            self.fps = fps.clamp(1, 60) as u64;
        }
        if let Some(max_width) = max_width {
            self.max_width = max_width.min(3840);
        }
        if let Some(quality) = quality {
            self.quality = quality.clamp(1, 100);
        }
    }
}

#[derive(Default)]
struct HostMessageReply {
    /// 收到新的 `frame_ack`（用于刷新看门狗）。
    new_ack: bool,
    /// 需要回显的 `Ping` 时间戳。
    pong_ts: Option<u64>,
    /// `Config` 修改了串流参数，需要更新帧间隔与 ack 超时。
    config_changed: bool,
    /// 主控端发来的剪贴板文本，需要写入 Windows 剪贴板。
    remote_clipboard: Option<String>,
    /// 主控端发来的剪贴板图片（JPEG 字节），需要写入 Windows 剪贴板。
    remote_clipboard_image: Option<Vec<u8>>,
    /// 文件传输控制消息（交由 `FileReceiver` 处理或回绝）。
    file_control: Option<ControlMessage>,
    /// 主控端要求切换本地光标绘制。
    local_cursor: Option<bool>,
    /// 主控端要求切换仅观看模式。
    watch_only: Option<bool>,
    /// 主控端要求打开终端。
    terminal_open: Option<(u16, u16)>,
    /// 主控端发来的终端输入（已解码）。
    terminal_input: Option<Vec<u8>>,
    /// 主控端要求的终端尺寸。
    terminal_resize: Option<(u16, u16)>,
    /// 主控端要求关闭终端。
    terminal_close: bool,
    /// 主控端选择的新显示器序号（0 起始）。
    select_monitor: Option<u8>,
    /// 主控端选择的窗口序号（-1 回到桌面）。
    select_window: Option<i32>,
    /// 主控端要求刷新窗口列表。
    refresh_windows: bool,
}

async fn poll_optional_channel(channel: Option<Arc<dyn DataChannel>>) -> Option<DataChannelEvent> {
    match channel {
        Some(channel) => channel.poll().await,
        None => std::future::pending().await,
    }
}

async fn send_file_reply(dc: &Arc<dyn DataChannel>, reply: ControlMessage) {
    let kind = reply.kind();
    match reply.to_json() {
        Ok(json) => match dc.send_text(&json).await {
            Ok(()) => tracing::info!(kind, "已发送文件传输控制回复"),
            Err(err) => tracing::warn!(%err, kind, "发送文件传输控制回复失败"),
        },
        Err(err) => tracing::warn!(%err, kind, "序列化文件传输控制回复失败"),
    }
}

async fn send_terminal_message(dc: &Arc<dyn DataChannel>, message: ControlMessage) {
    let kind = message.kind();
    match message.to_json() {
        Ok(json) => {
            if let Err(err) = dc.send_text(&json).await {
                tracing::warn!(%err, kind, "发送终端控制消息失败");
            }
        }
        Err(err) => tracing::warn!(%err, kind, "序列化终端控制消息失败"),
    }
}

/// 处理终端独立通道上的输入/关闭/尺寸消息（打开仍走 control，便于统一回执）。
async fn handle_terminal_channel_message(
    message: RTCDataChannelMessage,
    terminal: &TerminalManager,
    watch_only: bool,
    dc: &Arc<dyn DataChannel>,
) {
    if !message.is_string {
        return;
    }
    let text = String::from_utf8_lossy(&message.data);
    match ControlMessage::from_json(&text) {
        Ok(ControlMessage::TerminalInput { data }) => {
            if watch_only {
                tracing::debug!("仅观看模式，忽略终端通道输入");
                return;
            }
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
                tracing::debug!("终端通道收到非法 base64 输入");
                return;
            };
            if let Err(err) = terminal.write(&bytes).await {
                tracing::warn!(%err, "写入远程终端失败");
                terminal.close().await;
                send_terminal_message(
                    dc,
                    ControlMessage::TerminalExit {
                        code: None,
                        error: Some(format!("{err:#}")),
                    },
                )
                .await;
            }
        }
        Ok(ControlMessage::TerminalResize { cols, rows }) => {
            if let Err(err) = terminal.resize(cols.max(1), rows.max(1)).await {
                tracing::warn!(%err, cols, rows, "应用终端通道 resize 失败");
            }
        }
        Ok(ControlMessage::TerminalClose) => {
            terminal.close().await;
            send_terminal_message(
                dc,
                ControlMessage::TerminalExit {
                    code: None,
                    error: None,
                },
            )
            .await;
        }
        Ok(other) => tracing::debug!(kind = other.kind(), "忽略终端通道上的非终端消息"),
        Err(err) => tracing::debug!(%err, "无法解析终端通道消息"),
    }
}

/// 终端输出优先走独立 `terminal` DataChannel，未打开时回退控制通道。
fn terminal_output_channel(
    terminal_open: bool,
    terminal: &Option<Arc<dyn DataChannel>>,
    control: &Arc<dyn DataChannel>,
) -> Arc<dyn DataChannel> {
    if terminal_open {
        terminal.clone().unwrap_or_else(|| control.clone())
    } else {
        control.clone()
    }
}

/// 把剪贴板图片缩放并编码为不超过 [`CLIPBOARD_IMAGE_MAX_BYTES`] 的 JPEG。
fn encode_clipboard_image(image: &RgbImage) -> Option<(Vec<u8>, u16, u16)> {
    let scaled = if image.width > CLIPBOARD_IMAGE_MAX_WIDTH {
        scale_down(image, CLIPBOARD_IMAGE_MAX_WIDTH)
    } else {
        image.clone()
    };
    for quality in [70u8, 55, 40, 30] {
        if let Ok(jpeg) = encode_jpeg(&scaled, quality) {
            if jpeg.len() <= CLIPBOARD_IMAGE_MAX_BYTES {
                return Some((jpeg, scaled.width, scaled.height));
            }
        }
    }
    None
}

async fn send_monitor_list(dc: &Arc<dyn DataChannel>, screen: &mut WindowsScreen) -> Result<()> {
    let monitors = enumerate_monitors()?
        .into_iter()
        .map(|monitor| MonitorDescription {
            index: monitor.index.min(u8::MAX as usize) as u8,
            name: if monitor.friendly_name.trim().is_empty() {
                monitor.device_name
            } else {
                monitor.friendly_name
            },
            width: u16::try_from(monitor.width).unwrap_or(0),
            height: u16::try_from(monitor.height).unwrap_or(0),
            primary: monitor.primary,
        })
        .collect();
    let message = ControlMessage::MonitorList {
        monitors,
        current: screen.monitor().index.min(u8::MAX as usize) as u8,
    }
    .to_json()?;
    dc.send_text(&message).await.context("发送显示器列表失败")?;
    Ok(())
}

async fn send_window_list(dc: &Arc<dyn DataChannel>, current: i32) -> Result<Vec<isize>> {
    let windows = enumerate_windows();
    let mut targets = Vec::with_capacity(windows.len());
    let descriptions = windows
        .into_iter()
        .map(|window| {
            targets.push(window.hwnd);
            WindowDescription {
                index: window.index,
                title: window.title.chars().take(120).collect(),
                width: window.width,
                height: window.height,
            }
        })
        .collect();
    let message = ControlMessage::WindowList {
        windows: descriptions,
        current,
    }
    .to_json()?;
    dc.send_text(&message).await.context("发送窗口列表失败")?;
    Ok(targets)
}

fn sync_window_geometry(
    screen: &WindowsScreen,
    input: &mut WindowsInput,
    last_rect: &mut Option<(i32, i32, i32, i32)>,
) {
    let Some(rect) = screen.window_input_rect() else {
        *last_rect = None;
        return;
    };
    if *last_rect == Some(rect) {
        return;
    }
    *last_rect = Some(rect);
    if let Err(err) = input.switch_to_rect(rect.0, rect.1, rect.2, rect.3) {
        tracing::warn!(%err, "同步远程应用窗口位置失败");
    } else {
        tracing::info!(
            left = rect.0,
            top = rect.1,
            width = rect.2,
            height = rect.3,
            "远程应用窗口位置已同步"
        );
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

/// 根据画质档位估算 H.264 目标码率（bps）。
fn video_bitrate(tuning: &SessionTuning) -> u32 {
    (tuning.quality as u32)
        .saturating_mul(40_000)
        .clamp(600_000, 6_000_000)
}

/// 本地光标模式：把光标位置/形状变化发给主控端。没有变化时几乎不产生流量。
async fn sync_local_cursor(
    dc: &Arc<dyn DataChannel>,
    input: &WindowsInput,
    tracker: &mut CursorTracker,
    force: bool,
) {
    let update = tracker.poll();
    if force || update.position_changed || update.visibility_changed {
        let normalized = input.normalized_screen_point(update.x, update.y);
        let (x, y) = normalized.unwrap_or((0.5, 0.5));
        let message = ControlMessage::Cursor {
            x: x as f32,
            y: y as f32,
            visible: update.visible && normalized.is_some(),
        };
        match message.to_json() {
            Ok(json) => {
                if let Err(err) = dc.send_text(&json).await {
                    tracing::debug!(%err, "发送本地光标位置失败");
                }
            }
            Err(err) => tracing::debug!(%err, "序列化本地光标位置失败"),
        }
    }
    if force || update.shape_changed {
        if let Some(shape) = update.shape.as_ref() {
            let message = ControlMessage::CursorShape {
                width: shape.width,
                height: shape.height,
                hot_x: shape.hot_x,
                hot_y: shape.hot_y,
                rgba: base64::engine::general_purpose::STANDARD.encode(&shape.rgba),
            };
            match message.to_json() {
                Ok(json) => {
                    if let Err(err) = dc.send_text(&json).await {
                        tracing::debug!(%err, "发送本地光标形状失败");
                    }
                }
                Err(err) => tracing::debug!(%err, "序列化本地光标形状失败"),
            }
        }
    }
}

async fn handle_session(
    screen: &mut WindowsScreen,
    input: &mut WindowsInput,
    options: &WindowsHostOptions,
    mut session: HostSession,
    terminal: &TerminalManager,
) -> Result<()> {
    let dc = session.channel.clone();
    let mut peer_states = session.take_connection_states();
    tracing::info!(
        session_id = %session.session_id,
        peer = %session.peer_name,
        "主控端已连接，等待 DataChannel 打开"
    );

    let mut tuning = SessionTuning::from_options(options);
    let mut adaptive = AdaptiveBitrate::new(video_bitrate(&tuning));
    let mut seen_gcc_updates: u64 = 0;
    let mut seen_rr_reports: u64 = 0;
    let mut gcc_announced = false;
    let mut screen_size = screen.size();
    let mut window_targets: Vec<isize> = Vec::new();
    let mut current_window: i32 = -1;
    let mut last_window_rect: Option<(i32, i32, i32, i32)> = None;
    let mut last_window_cursor: Option<(f64, f64)> = None;
    let video_sender = match session.video_sender().await {
        Ok(sender) => sender,
        Err(err) => {
            tracing::warn!(%err, "读取 H.264 视频轨协商参数失败，回退 JPEG 帧推流");
            None
        }
    };
    let audio_sender = if options.audio {
        match session.audio_sender().await {
            Ok(sender) => sender,
            Err(err) => {
                tracing::warn!(%err, "读取 Opus 音频轨协商参数失败，本次会话不发送系统音频");
                None
            }
        }
    } else {
        None
    };
    let mut audio_task: Option<AudioPipelineHandle> = None;
    // 文件接收（T3.9）：按需创建 FileReceiver；后台等待 file DataChannel，避免阻塞 Android 等
    // 未创建 file 通道的主控会话。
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
    let want_file = file_receiver.is_some();
    let pending_file = if want_file {
        session.take_file_channel()
    } else {
        None
    };
    let pending_terminal = session.take_terminal_channel();
    let pending_channel_rx = session.take_channel_receiver();
    let (file_dc_tx, mut file_dc_rx) = mpsc::unbounded_channel::<Arc<dyn DataChannel>>();
    let (terminal_dc_tx, mut terminal_dc_rx) = mpsc::unbounded_channel::<Arc<dyn DataChannel>>();
    let terminal_router_tx = terminal_dc_tx.clone();
    let mut file_dc_rx_open = want_file;
    let mut terminal_dc_rx_open = true;
    if let Some(channel) = pending_file {
        let _ = file_dc_tx.send(channel);
        file_dc_rx_open = false;
    }
    if let Some(channel) = pending_terminal {
        let _ = terminal_dc_tx.send(channel);
    }
    if let Some(mut channel_rx) = pending_channel_rx {
        tokio::spawn(async move {
            while let Some(channel) = channel_rx.recv().await {
                let label = channel.label().await.unwrap_or_default();
                match label.as_str() {
                    "file" if want_file => {
                        let _ = file_dc_tx.send(channel);
                    }
                    "terminal" => {
                        let _ = terminal_router_tx.send(channel);
                    }
                    other => tracing::debug!(label = other, "忽略未知 DataChannel"),
                }
            }
        });
    }
    let mut file_channel: Option<Arc<dyn DataChannel>> = None;
    let mut terminal_channel: Option<Arc<dyn DataChannel>> = None;
    let mut terminal_channel_open = false;
    let mut h264: Option<(H264Encoder, mz_lan::VideoSampleSender)> =
        video_sender.and_then(|sender| {
            let (vw, vh) = video_dimensions(screen_size.0, screen_size.1, tuning.max_width);
            let bitrate = video_bitrate(&tuning);
            match H264Encoder::new_with_preference(
                vw,
                vh,
                tuning.fps as u32,
                bitrate,
                !options.software_encoder,
            ) {
                Ok(encoder) => {
                    tracing::info!(
                        width = vw,
                        height = vh,
                        fps = tuning.fps,
                        bitrate,
                        ssrc = sender.ssrc(),
                        payload_type = sender.payload_type(),
                        "H.264 视频轨已就绪"
                    );
                    Some((encoder, sender))
                }
                Err(err) => {
                    tracing::warn!(%err, "H.264 编码器初始化失败，回退 JPEG 帧推流");
                    None
                }
            }
        });
    let mut frame_interval = tuning.frame_interval();
    let mut ack_timeout = (frame_interval * 3).max(Duration::from_millis(500));
    let mut next_frame_at = Instant::now();
    // 内容未变化的画面不再重复缩放/编码/发送（借鉴 Airhand 的按画面变化送帧）。
    let mut frame_dedupe = FrameDeduper::new();
    // 上一次成功写入 H.264 视频轨的时刻：跳帧后的下一帧据此算出与真实时间一致的 RTP 时长。
    let mut last_video_sample_at: Option<StdInstant> = None;
    // 上一次成功发送 JPEG 回退帧的时刻（用于静止画面的低频刷新，维持 frame_ack 看门狗）。
    let mut last_jpeg_sent_at: Option<Instant> = None;
    // 收到关键帧请求或重建编码器后，下一帧即使画面未变化也必须发送。
    let mut force_next_frame = false;
    let mut skipped_static_frames: u64 = 0;
    // 主控端可以在会话中要求本地绘制光标：被控端停止把光标合进视频，改发形状/位置。
    let mut local_cursor = false;
    let mut cursor_tracker = CursorTracker::new();
    // 仅观看模式：主控端请求后，被控端拒绝输入与剪贴板写入（避免客户端漏洞绕过 UI）。
    let mut watch_only = false;
    let mut next_terminal_poll = Instant::now() + Duration::from_millis(40);

    let mut opened = false;
    let mut seq: u32 = 0;
    let mut awaiting_ack: Option<(u32, Instant)> = None;
    let mut last_acked_seq: u32 = 0;
    let mut sent_frames: u64 = 0;
    let mut last_ack_at = Instant::now();
    let ack_watchdog = Duration::from_secs(15);
    let clipboard_poll = Duration::from_millis(600);
    let mut next_clipboard_at = Instant::now() + clipboard_poll;
    // 最近一次同步过的剪贴板文本（无论来自本机还是主控端），用于去回声。
    let mut last_clipboard: Option<String> = None;
    // 最近一次同步过的剪贴板图片 JPEG 字节，用于去回声。
    let mut last_clipboard_image: Option<Vec<u8>> = None;
    // 隐私屏：会话建立后在所选显示器上开启，会话结束/出错时由 Drop 自动关闭。
    let mut privacy_screen: Option<WindowsPrivacyScreen> = None;
    let monitor_rect = screen.monitor().rect();
    // 终端输出分片/每轮上限：避免一次大段输出长时间占用控制 DataChannel。
    const TERMINAL_OUTPUT_CHUNK_BYTES: usize = 32 * 1024;
    const TERMINAL_OUTPUT_PER_TICK: usize = 128 * 1024;

    loop {
        tokio::select! {
                _ = sleep_until(next_terminal_poll) => {
                    next_terminal_poll = Instant::now() + Duration::from_millis(40);
                    if !opened {
                        continue;
                    }
                    let output = terminal.drain_output_chunk(TERMINAL_OUTPUT_PER_TICK);
                    let terminal_out = if terminal_channel_open {
                        terminal_channel.clone().unwrap_or_else(|| dc.clone())
                    } else {
                        dc.clone()
                    };
                    for chunk in output.chunks(TERMINAL_OUTPUT_CHUNK_BYTES) {
                        send_terminal_message(
                            &terminal_out,
                            ControlMessage::TerminalOutput {
                                data: base64::engine::general_purpose::STANDARD.encode(chunk),
                            },
                        )
                        .await;
                    }
                    if terminal.has_pending_output() {
                        tracing::debug!("终端输出有积压，留待下一轮继续发送");
                    }
                    if let Ok(Some(code)) = terminal.poll_exit().await {
                        send_terminal_message(
                            &terminal_out,
                            ControlMessage::TerminalExit {
                                code: Some(code),
                                error: None,
                            },
                        )
                        .await;
                        tracing::info!(code, "远程终端已退出");
                    }
                }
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
                        last_clipboard = read_clipboard_text();
                        last_clipboard_image = None;
                            if h264.is_some() {
                                tracing::info!("被控端 DataChannel 已打开，使用 H.264 视频轨推送 Windows 屏幕画面");
                            } else {
                                tracing::info!("被控端 DataChannel 已打开，开始推送 Windows 屏幕画面");
                            }
                            if options.privacy_screen && privacy_screen.is_none() {
                                match WindowsPrivacyScreen::start_on_rect(
                                    monitor_rect.0,
                                    monitor_rect.1,
                                    monitor_rect.2,
                                    monitor_rect.3,
                                ) {
                                    Ok(screen) => {
                                        tracing::info!(
                                            left = monitor_rect.0,
                                            top = monitor_rect.1,
                                            width = monitor_rect.2,
                                            height = monitor_rect.3,
                                            "隐私屏已开启：所选显示器遮盖，抓屏已排除"
                                        );
                                        privacy_screen = Some(screen);
                                    }
                                    Err(err) => {
                                        tracing::warn!(
                                            error = %format!("{err:#}"),
                                            "开启隐私屏失败，继续无隐私屏会话"
                                        );
                                    }
                                }
                            }
                            let (width, height) = screen.size();
                            let hello = ControlMessage::Hello { width, height }.to_json()?;
                            dc.send_text(&hello).await.context("发送 hello 失败")?;
                            if let Err(err) = send_monitor_list(&dc, screen).await {
                                tracing::debug!(%err, "发送显示器列表失败");
                            }
                            match send_window_list(&dc, -1).await {
                                Ok(targets) => {
                                    window_targets = targets;
                                    current_window = -1;
                                }
                                Err(err) => tracing::debug!(%err, "发送窗口列表失败"),
                            }
                            let initial = input.normalized_cursor_position();
                            let (cursor_x, cursor_y) = initial.unwrap_or((0.5, 0.5));
                            let cursor = ControlMessage::Cursor {
                                x: cursor_x as f32,
                                y: cursor_y as f32,
                                visible: initial.is_some(),
                            }
                            .to_json()?;
                            if let Err(err) = dc.send_text(&cursor).await {
                                tracing::debug!(%err, "发送初始光标位置失败");
                            }
                            if options.audio && audio_task.is_none() {
                                if let Some(sender) = audio_sender.clone() {
                                    let (cancel_tx, cancel_rx) = watch::channel(false);
                                    let ssrc = sender.ssrc();
                                    let payload_type = sender.payload_type();
        let task = tokio::spawn(run_audio_pipeline(
            sender,
            cancel_rx,
            options.audio_test_tone,
        ));
                                    audio_task = Some(AudioPipelineHandle {
                                        cancel: cancel_tx,
                                        task: Some(task),
                                    });
                                    tracing::info!(
                                        ssrc,
                                        payload_type,
                                        "Opus 音频轨已启动：WASAPI loopback 采集系统播放"
                                    );
                                } else {
                                    tracing::info!(
                                        "已启用 --audio，但主控端 offer 未协商音频轨，跳过系统音频发送"
                                    );
                                }
                            }
                        }
                        Some(DataChannelEvent::OnMessage(message)) => {
                            let window_target = screen.window_hwnd().and_then(|hwnd| {
                                screen.window_input_rect().map(|(_, _, width, height)| {
                                    (hwnd, width as u16, height as u16)
                                })
                            });
                            let reply = handle_control_message_routed(
                                input,
                                message,
                                watch_only,
                                &mut awaiting_ack,
                                seq,
                                &mut last_acked_seq,
                                &mut tuning,
                                window_target,
                                &mut last_window_cursor,
                            );
                            if reply.new_ack {
                                last_ack_at = Instant::now();
                            }
                            if reply.config_changed {
                                frame_interval = tuning.frame_interval();
                                ack_timeout = (frame_interval * 3).max(Duration::from_millis(500));
                                next_frame_at = Instant::now() + frame_interval;
                                // 新编码器必须从关键帧重新开始，即使画面静止也要送一帧。
                                frame_dedupe.reset();
                                force_next_frame = true;
                                if let Some((encoder, sender)) = h264.take() {
                                    drop(encoder);
                                    let (vw, vh) =
                                        video_dimensions(screen_size.0, screen_size.1, tuning.max_width);
                                    let bitrate = video_bitrate(&tuning);
                                    match H264Encoder::new_with_preference(
                                        vw,
                                        vh,
                                        tuning.fps as u32,
                                        bitrate,
                                        !options.software_encoder,
                                    ) {
                                        Ok(new_encoder) => {
                                            tracing::info!(
                                                width = vw,
                                                height = vh,
                                                fps = tuning.fps,
                                                bitrate,
                                                "已按新串流配置重建 H.264 编码器"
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
                                            tracing::warn!(%err, "重建 H.264 编码器失败，回退 JPEG 帧推流");
                                        }
                                    }
                                }
                            }
                            if let Some(enable_local) = reply.local_cursor {
                                local_cursor = enable_local;
                                screen.set_cursor_composited(!enable_local);
                                if enable_local {
                                    // 主动发一次完整快照，控制端不用等下一帧。
                                    sync_local_cursor(&dc, input, &mut cursor_tracker, true).await;
                                }
                                tracing::info!(
                                    local = enable_local,
                                    "主控端切换本地光标模式"
                                );
                            }
                            if let Some(enabled) = reply.watch_only {
                                watch_only = enabled;
                                tracing::info!(enabled, "主控端切换仅观看模式");
                            }
                            if let Some((cols, rows)) = reply.terminal_open {
                                let terminal_out = terminal_output_channel(
                                    terminal_channel_open,
                                    &terminal_channel,
                                    &dc,
                                );
                                if !options.terminal_enabled {
                                    send_terminal_message(
                                        &terminal_out,
                                        ControlMessage::TerminalExit {
                                            code: None,
                                            error: Some("远程终端已被被控端禁用".to_string()),
                                        },
                                    )
                                    .await;
                                } else if watch_only {
                                    send_terminal_message(
                                        &terminal_out,
                                        ControlMessage::TerminalExit {
                                            code: None,
                                            error: Some("仅观看模式不支持远程终端".to_string()),
                                        },
                                    )
                                    .await;
                                } else {
                                    match terminal.open(cols.max(1), rows.max(1)).await {
                                        Ok(reused) => {
                                            send_terminal_message(
                                                &terminal_out,
                                                ControlMessage::TerminalOpened {
                                                    cols,
                                                    rows,
                                                    backend: terminal
                                                        .backend_name()
                                                        .map(|name| name.to_string()),
                                                },
                                            )
                                            .await;
                                            tracing::info!(
                                                cols,
                                                rows,
                                                reused,
                                                backend = ?terminal.backend_name(),
                                                "远程终端已就绪"
                                            );
                                        }
                                        Err(err) => {
                                            tracing::warn!(%err, "启动远程终端失败");
                                            send_terminal_message(
                                                &terminal_out,
                                                ControlMessage::TerminalExit {
                                                    code: None,
                                                    error: Some(format!("{err:#}")),
                                                },
                                            )
                                            .await;
                                        }
                                    }
                                }
                            }
                            if let Some(data) = reply.terminal_input {
                                if watch_only {
                                    tracing::debug!("仅观看模式，忽略终端输入");
                                } else if let Err(err) = terminal.write(&data).await {
                                    tracing::warn!(%err, "写入远程终端失败");
                                    terminal.close().await;
                                    let terminal_out = terminal_output_channel(
                                        terminal_channel_open,
                                        &terminal_channel,
                                        &dc,
                                    );
                                    send_terminal_message(
                                        &terminal_out,
                                        ControlMessage::TerminalExit {
                                            code: None,
                                            error: Some(format!("{err:#}")),
                                        },
                                    )
                                    .await;
                                }
                            }
                            if let Some((cols, rows)) = reply.terminal_resize {
                                if let Err(err) = terminal.resize(cols.max(1), rows.max(1)).await {
                                    tracing::warn!(%err, cols, rows, "应用终端 resize 失败");
                                } else {
                                    tracing::debug!(cols, rows, "已应用终端 resize");
                                }
                            }
                            if reply.terminal_close {
                                terminal.close().await;
                                let terminal_out = terminal_output_channel(
                                    terminal_channel_open,
                                    &terminal_channel,
                                    &dc,
                                );
                                send_terminal_message(
                                    &terminal_out,
                                    ControlMessage::TerminalExit {
                                        code: None,
                                        error: None,
                                    },
                                )
                                .await;
                            }
                            if let Some(index) = reply.select_monitor {
                                if privacy_screen.is_some() {
                                    tracing::warn!(index, "隐私屏开启期间不允许切换显示器");
                                } else {
                                    let selector = MonitorSelector::Index(index as usize);
                                    match screen.switch_monitor(&selector) {
                                        Ok(()) => {
                                            if let Err(err) = input.switch_monitor(&selector) {
                                                tracing::warn!(%err, "切换输入坐标映射失败");
                                            }
                                            screen_size = screen.size();
                                            let (width, height) = screen_size;
                                            let hello = ControlMessage::Hello { width, height }
                                                .to_json()?;
                                            dc.send_text(&hello)
                                                .await
                                                .context("发送切换显示器后的 hello 失败")?;
                                            if let Err(err) = send_monitor_list(&dc, screen).await {
                                                tracing::debug!(%err, "发送切换后的显示器列表失败");
                                            }
                                            current_window = -1;
                                            last_window_cursor = None;
                                            if let Ok(targets) = send_window_list(&dc, -1).await {
                                                window_targets = targets;
                                            }
                                            cursor_tracker = CursorTracker::new();
                                            frame_dedupe.reset();
                                            force_next_frame = true;
                                            next_frame_at = Instant::now();
                                            if let Some((encoder, sender)) = h264.take() {
                                                drop(encoder);
                                                let (vw, vh) = video_dimensions(
                                                    screen_size.0,
                                                    screen_size.1,
                                                    tuning.max_width,
                                                );
                                                let bitrate = video_bitrate(&tuning);
                                                match H264Encoder::new_with_preference(
                                                    vw,
                                                    vh,
                                                    tuning.fps as u32,
                                                    bitrate,
                                                    !options.software_encoder,
                                                ) {
                                                    Ok(new_encoder) => {
                                                        adaptive = AdaptiveBitrate::new(bitrate);
                                                        let stats = sender.bandwidth_stats();
                                                        seen_gcc_updates = stats.estimate_updates;
                                                        seen_rr_reports = stats.rr_reports;
                                                        h264 = Some((new_encoder, sender));
                                                        tracing::info!(
                                                            index,
                                                            width = vw,
                                                            height = vh,
                                                            "已切换显示器并重建 H.264 编码器"
                                                        );
                                                    }
                                                    Err(err) => {
                                                        tracing::warn!(%err, "切换显示器后重建编码器失败");
                                                    }
                                                }
                                            } else {
                                                tracing::info!(index, width, height, "已切换显示器");
                                            }
                                        }
                                        Err(err) => {
                                            tracing::warn!(%err, index, "切换显示器失败");
                                            if let Err(list_err) = send_monitor_list(&dc, screen).await
                                            {
                                                tracing::debug!(%list_err, "回退显示器列表发送失败");
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(index) = reply.select_window {
                                let switch_result = if index < 0 {
                                    let result =
                                        screen.switch_monitor(&MonitorSelector::Primary);
                                    if result.is_ok() {
                                        if let Err(err) =
                                            input.switch_monitor(&MonitorSelector::Primary)
                                        {
                                            tracing::warn!(%err, "恢复桌面输入坐标失败");
                                        }
                                    }
                                    result
                                } else if let Some(hwnd) =
                                    window_targets.get(index as usize).copied()
                                {
                                    let result = screen.switch_window(hwnd);
                                    if result.is_ok() {
                                        if let Some(rect) = screen.window_input_rect() {
                                            if let Err(err) = input.switch_to_rect(
                                                rect.0, rect.1, rect.2, rect.3,
                                            ) {
                                                tracing::warn!(%err, "切换窗口输入坐标失败");
                                            }
                                        }
                                    }
                                    result
                                } else {
                                    Err(anyhow::anyhow!("窗口序号不存在: {index}"))
                                };
                                match switch_result {
                                    Ok(()) => {
                                        current_window = index;
                                        last_window_cursor = if index >= 0 {
                                            Some((0.5, 0.5))
                                        } else {
                                            None
                                        };
                                        screen_size = screen.size();
                                        let (width, height) = screen_size;
                                        let hello =
                                            ControlMessage::Hello { width, height }.to_json()?;
                                        dc.send_text(&hello)
                                            .await
                                            .context("发送切换窗口后的 hello 失败")?;
                                        if let Err(err) = send_monitor_list(&dc, screen).await {
                                            tracing::debug!(%err, "发送切换后的显示器列表失败");
                                        }
                                        match send_window_list(&dc, current_window).await {
                                            Ok(targets) => window_targets = targets,
                                            Err(err) => {
                                                tracing::debug!(%err, "发送切换后的窗口列表失败")
                                            }
                                        }
                                        cursor_tracker = CursorTracker::new();
                                        frame_dedupe.reset();
                                        force_next_frame = true;
                                        next_frame_at = Instant::now();
                                        if let Some((encoder, sender)) = h264.take() {
                                            drop(encoder);
                                            let (vw, vh) = video_dimensions(
                                                screen_size.0,
                                                screen_size.1,
                                                tuning.max_width,
                                            );
                                            let bitrate = video_bitrate(&tuning);
                                            match H264Encoder::new_with_preference(
                                                vw,
                                                vh,
                                                tuning.fps as u32,
                                                bitrate,
                                                !options.software_encoder,
                                            ) {
                                                Ok(new_encoder) => {
                                                    adaptive = AdaptiveBitrate::new(bitrate);
                                                    let stats = sender.bandwidth_stats();
                                                    seen_gcc_updates = stats.estimate_updates;
                                                    seen_rr_reports = stats.rr_reports;
                                                    h264 = Some((new_encoder, sender));
                                                    tracing::info!(
                                                        index,
                                                        width = vw,
                                                        height = vh,
                                                        "已切换远程应用窗口并重建 H.264 编码器"
                                                    );
                                                }
                                                Err(err) => {
                                                    tracing::warn!(%err, "切换窗口后重建编码器失败");
                                                }
                                            }
                                        } else {
                                            tracing::info!(
                                                index,
                                                width,
                                                height,
                                                "已切换远程应用窗口"
                                            );
                                        }
                                    }
                                    Err(err) => {
                                        tracing::warn!(%err, index, "切换远程应用窗口失败");
                                        if let Err(list_err) =
                                            send_window_list(&dc, current_window).await
                                        {
                                            tracing::debug!(%list_err, "回退窗口列表发送失败");
                                        }
                                    }
                                }
                            }
                            if reply.refresh_windows {
                                match send_window_list(&dc, current_window).await {
                                    Ok(targets) => window_targets = targets,
                                    Err(err) => tracing::debug!(%err, "刷新窗口列表失败"),
                                }
                            }
                            if let Some(ts) = reply.pong_ts {
                                let pong = ControlMessage::Pong { ts }.to_json()?;
                                if let Err(err) = dc.send_text(&pong).await {
                                    tracing::warn!(%err, ts, "发送 pong 失败");
                                } else {
                                    tracing::debug!(ts, "已回显 pong");
                                }
                            }
                            if let Some(text) = reply.remote_clipboard {
                                match write_clipboard_text(&text) {
                                    Ok(()) => {
                                        tracing::info!(
                                            chars = text.chars().count(),
                                            "已应用主控端剪贴板文本到 Windows 剪贴板"
                                        );
                                        last_clipboard = Some(text);
                                        last_clipboard_image = None;
                                    }
                                    Err(err) => {
                                        tracing::warn!(%err, "写入 Windows 剪贴板失败");
                                    }
                                }
                            }
                            if let Some(bytes) = reply.remote_clipboard_image {
                                match decode_jpeg(&bytes) {
                                    Ok(image) => match write_clipboard_image(&image) {
                                        Ok(()) => {
                                            tracing::info!(
                                                width = image.width,
                                                height = image.height,
                                                "已应用主控端剪贴板图片到 Windows 剪贴板"
                                            );
                                            last_clipboard = None;
                                            // 用同一编码参数重新生成基准，避免下一轮剪贴板轮询把刚写入
                                            // 的图片再次回发给主控端。
                                            last_clipboard_image = Some(
                                                encode_clipboard_image(&image)
                                                    .map(|(jpeg, _, _)| jpeg)
                                                    .unwrap_or(bytes),
                                            );
                                        }
                                        Err(err) => {
                                            tracing::warn!(%err, "写入 Windows 剪贴板图片失败");
                                        }
                                    },
                                    Err(err) => tracing::warn!(%err, "解码主控端剪贴板图片失败"),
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
                        Some(DataChannelEvent::OnMessage(message)) => {
                            let target = terminal_channel.clone().unwrap_or_else(|| dc.clone());
                            handle_terminal_channel_message(
                                message,
                                terminal,
                                watch_only,
                                &target,
                            )
                            .await;
                        }
                        Some(DataChannelEvent::OnClose) | None => {
                            tracing::debug!("文件 DataChannel 已关闭");
                            file_channel = None;
                        }
                        _ => {}
                    }
                }
                incoming_terminal = terminal_dc_rx.recv(), if terminal_dc_rx_open => {
                    match incoming_terminal {
                        Some(channel) => {
                            tracing::info!("终端 DataChannel 已就绪，终端输出改走独立通道");
                            terminal_channel = Some(channel);
                        }
                        None => tracing::debug!("终端 DataChannel 接收端已关闭"),
                    }
                    terminal_dc_rx_open = false;
                }
                terminal_event = poll_optional_channel(terminal_channel.clone()) => {
                    match terminal_event {
                        Some(DataChannelEvent::OnOpen) => {
                            terminal_channel_open = true;
                            tracing::info!("终端 DataChannel 已打开");
                        }
                        Some(DataChannelEvent::OnMessage(_)) => {}
                        Some(DataChannelEvent::OnClose) | None => {
                            terminal_channel_open = false;
                            terminal_channel = None;
                            tracing::debug!("终端 DataChannel 已关闭，终端输出回退 control");
                        }
                        _ => {}
                    }
                }
                _ = sleep_until(next_clipboard_at) => {
                    next_clipboard_at = Instant::now() + clipboard_poll;
                    if !opened {
                        continue;
                    }
                    if let Some(text) = read_clipboard_text() {
                        if last_clipboard.as_deref() != Some(text.as_str()) {
                            let outbound = truncate_clipboard(&text);
                            last_clipboard = Some(text);
                            last_clipboard_image = None;
                            let payload = ControlMessage::Clipboard { text: outbound.clone() }.to_json()?;
                            match dc.send_text(&payload).await {
                                Ok(()) => tracing::info!(
                                    chars = outbound.chars().count(),
                                    "已发送 Windows 剪贴板文本到主控端"
                                ),
                                Err(err) => tracing::warn!(%err, "发送剪贴板文本失败"),
                            }
                        }
                    } else if let Some(image) = read_clipboard_image() {
                        if let Some((jpeg, width, height)) = encode_clipboard_image(&image) {
                            if last_clipboard_image.as_deref() != Some(jpeg.as_slice()) {
                                let payload = ControlMessage::ClipboardImage {
                                    format: "jpeg".to_string(),
                                    width,
                                    height,
                                    data: base64::engine::general_purpose::STANDARD.encode(&jpeg),
                                }
                                .to_json()?;
                                match dc.send_text(&payload).await {
                                    Ok(()) => tracing::info!(
                                        width,
                                        height,
                                        bytes = jpeg.len(),
                                        "已发送 Windows 剪贴板图片到主控端"
                                    ),
                                    Err(err) => tracing::warn!(%err, "发送剪贴板图片失败"),
                                }
                                last_clipboard = None;
                                last_clipboard_image = Some(jpeg);
                            }
                        }
                    }
                }
                _ = sleep_until(next_frame_at) => {
                    // 以上一拍的计划时刻为准推进：处理耗时不会累积成帧率漂移，落后时跳过槽位。
                    next_frame_at = next_frame_deadline(next_frame_at, frame_interval, Instant::now());
                    if !opened {
                        continue;
                    }
                    if local_cursor {
                        sync_local_cursor(&dc, input, &mut cursor_tracker, false).await;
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
                        // 读取 TWCC/GCC 估计与 RR 丢包统计，按自适应策略在线调整编码码率。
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
                                        "收到 TWCC/GCC 带宽估计，启用 H.264 码率自适应"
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
                                "码率自适应调整 H.264 目标码率"
                            );
                        }
                        let started = StdInstant::now();
                        sync_window_geometry(screen, input, &mut last_window_rect);
                        let capture = if screen.window_alive() {
                            screen.capture()
                        } else {
                            Err(anyhow::anyhow!("远程应用窗口已关闭"))
                        };
                        let full = match capture {
                            Ok(frame) => frame,
                            Err(err) if screen.window_hwnd().is_some() => {
                                tracing::warn!(
                                    %err,
                                    "远程应用窗口已失效，回退到完整桌面"
                                );
                                screen.switch_monitor(&MonitorSelector::Primary)?;
                                input.switch_monitor(&MonitorSelector::Primary)?;
                                screen_size = screen.size();
                                let (width, height) = screen_size;
                                let hello = ControlMessage::Hello { width, height }.to_json()?;
                                dc.send_text(&hello)
                                    .await
                                    .context("发送回退桌面后的 hello 失败")?;
                                let _ = send_monitor_list(&dc, screen).await;
                                match send_window_list(&dc, -1).await {
                                    Ok(targets) => window_targets = targets,
                                    Err(err) => {
                                        tracing::debug!(%err, "回退桌面后刷新窗口列表失败")
                                    }
                                }
                                current_window = -1;
                                last_window_rect = None;
                                last_window_cursor = None;
                                frame_dedupe.reset();
                                force_next_frame = true;
                                next_frame_at = Instant::now();
                                if let Some((encoder, sender)) = h264.take() {
                                    drop(encoder);
                                    let (vw, vh) = video_dimensions(
                                        screen_size.0,
                                        screen_size.1,
                                        tuning.max_width,
                                    );
                                    let bitrate = video_bitrate(&tuning);
                                    if let Ok(new_encoder) = H264Encoder::new_with_preference(
                                        vw,
                                        vh,
                                        tuning.fps as u32,
                                        bitrate,
                                        !options.software_encoder,
                                    ) {
                                        adaptive = AdaptiveBitrate::new(bitrate);
                                        let stats = sender.bandwidth_stats();
                                        seen_gcc_updates = stats.estimate_updates;
                                        seen_rr_reports = stats.rr_reports;
                                        h264 = Some((new_encoder, sender));
                                    }
                                }
                                continue;
                            }
                            Err(err) => {
                                return Err(err).context("捕获 Windows 屏幕失败");
                            }
                        };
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
                        let encoded = encoder.encode(aligned)?;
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
                                            "画面恢复变化，重新开始发送 H.264 视频"
                                        );
                                        skipped_static_frames = 0;
                                    }
                                    if sent_frames == 1 {
                                        tracing::info!(
                                            width = encoder.dimensions().0,
                                            height = encoder.dimensions().1,
                                            bytes = encoded.len(),
                                            "已发送首帧 H.264 视频（含 SPS/PPS/IDR）"
                                        );
                                    }
                                    tracing::debug!(
                                        bytes = encoded.len(),
                                        elapsed_ms = started.elapsed().as_millis(),
                                        write_ms = write_elapsed.as_millis(),
                                        sent_frames,
                                        "已发送 H.264 视频帧"
                                    );
                                }
                                Err(err) => tracing::warn!(%err, "写入 H.264 视频样本失败"),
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
                    sync_window_geometry(screen, input, &mut last_window_rect);
                    let full = screen.capture().context("捕获 Windows 屏幕失败")?;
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
                    let jpeg = encode_jpeg(scaled, tuning.quality)?;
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
                    if sent_frames == 1 {
                        tracing::info!(
                            seq,
                            width = scaled.width,
                            height = scaled.height,
                            bytes = jpeg.len(),
                            chunks = total_chunks,
                            "已发送首帧 Windows 屏幕画面"
                        );
                    }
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
    if let Some(task) = audio_task.take() {
        task.shutdown().await;
    }
    Ok(())
}

/// 会话内音频采集/编码任务句柄：Drop 时发送取消信号，正常结束时由 [`shutdown`](Self::shutdown) 限时等待。
struct AudioPipelineHandle {
    cancel: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl AudioPipelineHandle {
    async fn shutdown(mut self) {
        let _ = self.cancel.send(true);
        if let Some(task) = self.task.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
    }
}

impl Drop for AudioPipelineHandle {
    fn drop(&mut self) {
        let _ = self.cancel.send(true);
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// WASAPI loopback 系统播放 → 48kHz 立体声 PCM → Opus 20ms 帧 → WebRTC 音频轨。
async fn run_audio_pipeline(
    sender: AudioSampleSender,
    mut cancel_rx: watch::Receiver<bool>,
    test_tone: bool,
) {
    if test_tone {
        run_audio_test_tone(sender, cancel_rx).await;
        return;
    }
    let started: std::result::Result<Result<WindowsAudioLoopback>, tokio::task::JoinError> =
        tokio::task::spawn_blocking(WindowsAudioLoopback::start).await;
    let mut loopback = match started {
        Ok(Ok(loopback)) => loopback,
        Ok(Err(err)) => {
            tracing::warn!(
                error = %format!("{err:#}"),
                "启动 WASAPI loopback 系统音频采集失败，本次会话无音频"
            );
            return;
        }
        Err(err) => {
            tracing::warn!(%err, "启动音频采集初始化任务失败");
            return;
        }
    };
    let format = loopback.format();
    let mut converter = match format.to_pcm_converter() {
        Ok(converter) => converter,
        Err(err) => {
            tracing::warn!(
                error = %format!("{err:#}"),
                sample_rate = format.sample_rate,
                channels = format.channels,
                bits_per_sample = format.bits_per_sample,
                is_float = format.is_float,
                "创建 WASAPI 音频 PCM 转换器失败"
            );
            return;
        }
    };
    let mut encoder = match OpusAudioEncoder::new(DEFAULT_AUDIO_BITRATE_BPS) {
        Ok(encoder) => encoder,
        Err(err) => {
            tracing::warn!(error = %format!("{err:#}"), "创建 Opus 音频编码器失败");
            return;
        }
    };
    tracing::info!(
        sample_rate = format.sample_rate,
        channels = format.channels,
        bits_per_sample = format.bits_per_sample,
        is_float = format.is_float,
        block_align = format.block_align,
        bitrate_bps = encoder.bitrate_bps(),
        ssrc = sender.ssrc(),
        payload_type = sender.payload_type(),
        "WASAPI loopback 音频采集已启动（48kHz 立体声 Opus 20ms）"
    );
    let frame_duration = Duration::from_millis(OPUS_FRAME_MS as u64);
    let mut frames_sent: u64 = 0;
    loop {
        let chunk = tokio::select! {
            _ = cancel_rx.changed() => break,
            chunk = loopback.recv_chunk() => match chunk {
                Some(chunk) => chunk,
                None => {
                    tracing::warn!("WASAPI loopback 音频采集已停止（通道关闭）");
                    break;
                }
            },
        };
        for pcm in converter.push(&chunk) {
            let packet = match encoder.encode_frame(&pcm) {
                Ok(packet) => packet,
                Err(err) => {
                    tracing::warn!(%err, "Opus 音频编码失败，跳过当前帧");
                    continue;
                }
            };
            match sender.write_opus(&packet, frame_duration).await {
                Ok(()) => {
                    frames_sent += 1;
                    if frames_sent == 1 {
                        tracing::info!(bytes = packet.len(), "已发送首帧 Opus 系统音频");
                    } else if frames_sent.is_multiple_of(1000) {
                        tracing::debug!(frames_sent, "已发送 Opus 音频帧");
                    }
                }
                Err(err) => {
                    tracing::warn!(%err, "写入 Opus 音频样本失败，停止系统音频采集");
                    return;
                }
            }
        }
    }
    tracing::info!(frames_sent, "系统音频采集已停止");
}

/// 诊断音频源：不依赖 WASAPI/声卡，发送 440Hz 立体声测试音，用于验证 Android/桌面播放链路。
async fn run_audio_test_tone(sender: AudioSampleSender, mut cancel_rx: watch::Receiver<bool>) {
    let mut encoder = match OpusAudioEncoder::new(DEFAULT_AUDIO_BITRATE_BPS) {
        Ok(encoder) => encoder,
        Err(err) => {
            tracing::warn!(error = %format!("{err:#}"), "创建 Opus 测试音编码器失败");
            return;
        }
    };
    let frame_duration = Duration::from_millis(OPUS_FRAME_MS as u64);
    let samples_per_frame = 48_000usize * OPUS_FRAME_MS as usize / 1000;
    let mut pcm = vec![0i16; samples_per_frame * 2];
    let mut phase = 0.0f32;
    let step = std::f32::consts::TAU * 440.0 / 48_000.0;
    let mut frames_sent: u64 = 0;
    tracing::info!(
        ssrc = sender.ssrc(),
        payload_type = sender.payload_type(),
        "音频测试音已启动（440Hz 立体声 Opus 20ms）"
    );
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => break,
            _ = tokio::time::sleep(frame_duration) => {}
        }
        for sample in pcm.as_chunks_mut::<2>().0.iter_mut() {
            let value = (phase.sin() * 0.18 * 32_767.0) as i16;
            sample[0] = value;
            sample[1] = value;
            phase = (phase + step) % std::f32::consts::TAU;
        }
        let packet = match encoder.encode_frame(&pcm) {
            Ok(packet) => packet,
            Err(err) => {
                tracing::warn!(%err, "测试音编码失败");
                break;
            }
        };
        match sender.write_opus(&packet, frame_duration).await {
            Ok(()) => {
                frames_sent += 1;
                if frames_sent == 1 {
                    tracing::info!(bytes = packet.len(), "已发送首帧测试音");
                } else if frames_sent.is_multiple_of(1000) {
                    tracing::debug!(frames_sent, "已发送测试音帧");
                }
            }
            Err(err) => {
                tracing::warn!(%err, "写入测试音失败");
                break;
            }
        }
    }
    tracing::info!(frames_sent, "音频测试音已停止");
}

#[allow(clippy::too_many_arguments)]
/// 处理来自主控端的一条消息；收到新的 `frame_ack` 时返回 `true`。
fn handle_control_message_routed(
    input: &WindowsInput,
    message: RTCDataChannelMessage,
    watch_only: bool,
    awaiting_ack: &mut Option<(u32, Instant)>,
    last_sent_seq: u32,
    last_acked_seq: &mut u32,
    tuning: &mut SessionTuning,
    window_target: Option<(isize, u16, u16)>,
    last_window_cursor: &mut Option<(f64, f64)>,
) -> HostMessageReply {
    let mut reply = HostMessageReply::default();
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
                tracing::debug!(seq, "收到 frame_ack");
            }
            reply.new_ack = is_new;
        }
        Ok(ControlMessage::Input { event }) => {
            if watch_only {
                tracing::debug!(event = event.kind(), "仅观看模式，忽略远端输入事件");
            } else if let Some((hwnd, width, height)) = window_target {
                let routed = match &event {
                    InputEvent::MouseMove { x, y } => {
                        *last_window_cursor = Some((*x, *y));
                        if let Err(err) =
                            post_window_mouse(hwnd, WindowMouseEvent::Move, *x, *y, width, height)
                        {
                            tracing::debug!(%err, "窗口鼠标移动投递失败");
                        }
                        true
                    }
                    InputEvent::MouseButton { button, down } => {
                        let (x, y) = (*last_window_cursor).unwrap_or((0.5, 0.5));
                        let mapped = match (button, down) {
                            (1, true) => Some(WindowMouseEvent::LeftDown),
                            (1, false) => Some(WindowMouseEvent::LeftUp),
                            (2, true) => Some(WindowMouseEvent::MiddleDown),
                            (2, false) => Some(WindowMouseEvent::MiddleUp),
                            (3, true) => Some(WindowMouseEvent::RightDown),
                            (3, false) => Some(WindowMouseEvent::RightUp),
                            (4, true) => Some(WindowMouseEvent::XButton1Down),
                            (4, false) => Some(WindowMouseEvent::XButton1Up),
                            (5, true) => Some(WindowMouseEvent::XButton2Down),
                            (5, false) => Some(WindowMouseEvent::XButton2Up),
                            _ => None,
                        };
                        if let Some(mapped) = mapped {
                            if let Err(err) = post_window_mouse(hwnd, mapped, x, y, width, height) {
                                tracing::debug!(%err, "窗口鼠标按键投递失败");
                            }
                            true
                        } else {
                            false
                        }
                    }
                    InputEvent::Wheel { dx, dy } => {
                        let (x, y) = (*last_window_cursor).unwrap_or((0.5, 0.5));
                        if let Err(err) = post_window_wheel(hwnd, *dx, *dy, x, y, width, height) {
                            tracing::debug!(%err, "窗口滚轮投递失败");
                        }
                        true
                    }
                    InputEvent::Key { keysym, down } => {
                        if crate::input::is_window_foreground(hwnd) {
                            false
                        } else {
                            match crate::input::post_window_key(hwnd, *keysym, *down) {
                                Ok(()) => true,
                                Err(err) => {
                                    // UIPI/权限更高的窗口无法 PostMessage；回退到前台 SendInput。
                                    tracing::debug!(%err, "窗口键盘投递失败，回退 SendInput");
                                    false
                                }
                            }
                        }
                    }
                    InputEvent::Touch { phase, x, y, .. } => {
                        *last_window_cursor = Some((*x, *y));
                        let mapped = match phase {
                            TouchPhase::Down => WindowMouseEvent::LeftDown,
                            TouchPhase::Move => WindowMouseEvent::Move,
                            TouchPhase::Up | TouchPhase::Cancel => WindowMouseEvent::LeftUp,
                        };
                        if let Err(err) = post_window_mouse(hwnd, mapped, *x, *y, width, height) {
                            tracing::debug!(%err, "窗口触摸转鼠标投递失败");
                        }
                        true
                    }
                };
                if !routed {
                    if let Err(err) = input.apply_input(&event) {
                        tracing::warn!(%err, event = event.kind(), "应用远端输入事件失败");
                    }
                }
            } else if let Err(err) = input.apply_input(&event) {
                tracing::warn!(%err, event = event.kind(), "应用远端输入事件失败");
            } else {
                tracing::debug!(event = event.kind(), "已应用远端输入事件");
            }
        }
        Ok(ControlMessage::Config {
            fps,
            max_width,
            quality,
        }) => {
            let before = *tuning;
            tuning.apply(fps, max_width, quality);
            if *tuning != before {
                tracing::info!(
                    fps = tuning.fps,
                    max_width = tuning.max_width,
                    quality = tuning.quality,
                    "已应用主控端串流配置"
                );
                reply.config_changed = true;
            }
        }
        Ok(ControlMessage::Ping { ts }) => {
            reply.pong_ts = Some(ts);
        }
        Ok(ControlMessage::CursorMode { local }) => {
            reply.local_cursor = Some(local);
        }
        Ok(ControlMessage::WatchOnly { enabled }) => {
            reply.watch_only = Some(enabled);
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
        Ok(ControlMessage::SelectMonitor { index }) => {
            reply.select_monitor = Some(index);
        }
        Ok(ControlMessage::SelectWindow { index }) => {
            reply.select_window = Some(index);
        }
        Ok(ControlMessage::RefreshWindows) => {
            reply.refresh_windows = true;
        }
        Ok(ControlMessage::Clipboard { text }) => {
            if !text.is_empty() && !watch_only {
                reply.remote_clipboard = Some(truncate_clipboard(&text));
            }
        }
        Ok(ControlMessage::ClipboardImage { format, data, .. }) => {
            if !watch_only && format.eq_ignore_ascii_case("jpeg") {
                match base64::engine::general_purpose::STANDARD.decode(data) {
                    Ok(bytes) if bytes.len() <= CLIPBOARD_IMAGE_MAX_BYTES => {
                        reply.remote_clipboard_image = Some(bytes);
                    }
                    Ok(bytes) => tracing::debug!(
                        bytes = bytes.len(),
                        limit = CLIPBOARD_IMAGE_MAX_BYTES,
                        "忽略超过上限的剪贴板图片"
                    ),
                    Err(err) => tracing::debug!(%err, "剪贴板图片 base64 解码失败"),
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use mz_core::stream::InputEvent;

    fn handle_control_message(
        input: &WindowsInput,
        message: RTCDataChannelMessage,
        watch_only: bool,
        awaiting_ack: &mut Option<(u32, Instant)>,
        last_sent_seq: u32,
        last_acked_seq: &mut u32,
        tuning: &mut SessionTuning,
    ) -> HostMessageReply {
        let mut last_window_cursor = None;
        handle_control_message_routed(
            input,
            message,
            watch_only,
            awaiting_ack,
            last_sent_seq,
            last_acked_seq,
            tuning,
            None,
            &mut last_window_cursor,
        )
    }

    #[test]
    fn default_options_are_windows_and_lan_friendly() {
        let opts = WindowsHostOptions::default();
        assert_eq!(opts.bind, "0.0.0.0:8080");
        assert_eq!(opts.name, "Windows 工作站");
        assert_eq!(opts.monitor, MonitorSelector::Primary);
        assert!(opts.fps >= 1);
    }

    #[test]
    fn options_debug_redacts_password() {
        let opts = WindowsHostOptions {
            password: "321654".to_string(),
            ..Default::default()
        };
        let debug = format!("{opts:?}");
        assert!(!debug.contains("321654"));
        assert!(debug.contains(REDACTED_SECRET));
        assert!(debug.contains("monitor"));
    }

    #[test]
    fn rejects_non_text_messages_without_ack() {
        let input = WindowsInput::new().expect("初始化输入注入失败");
        let msg = RTCDataChannelMessage {
            data: BytesMut::from(&b"not used"[..]),
            is_string: false,
        };
        let mut awaiting = None;
        let mut last_acked = 0;
        let mut tuning = SessionTuning::from_options(&WindowsHostOptions::default());
        let reply = handle_control_message(
            &input,
            msg,
            false,
            &mut awaiting,
            10,
            &mut last_acked,
            &mut tuning,
        );
        assert!(!reply.new_ack);
        assert!(reply.pong_ts.is_none());
        assert!(!reply.config_changed);
        assert!(reply.remote_clipboard.is_none());
        let _ = InputEvent::MouseMove { x: 0.0, y: 0.0 };
    }

    #[test]
    fn ping_and_clipboard_messages_are_replied() {
        let input = WindowsInput::new().expect("初始化输入注入失败");
        let mut awaiting = None;
        let mut last_acked = 0;
        let mut tuning = SessionTuning::from_options(&WindowsHostOptions::default());
        let ping = RTCDataChannelMessage {
            data: BytesMut::from(&br#"{"t":"ping","ts":12345}"#[..]),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            ping,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert_eq!(reply.pong_ts, Some(12345));

        let long_text = "汉".repeat(mz_core::stream::CLIPBOARD_MAX_CHARS + 10);
        let clipboard = RTCDataChannelMessage {
            data: BytesMut::from(
                ControlMessage::Clipboard { text: long_text }
                    .to_json()
                    .unwrap()
                    .as_bytes(),
            ),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            clipboard,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        let received = reply.remote_clipboard.expect("应返回待写入的剪贴板文本");
        assert_eq!(
            received.chars().count(),
            mz_core::stream::CLIPBOARD_MAX_CHARS
        );
    }

    #[test]
    fn config_message_updates_tuning_and_requests_ticker_update() {
        let input = WindowsInput::new().expect("初始化输入注入失败");
        let mut awaiting = None;
        let mut last_acked = 0;
        let mut tuning = SessionTuning::from_options(&WindowsHostOptions::default());
        let msg = RTCDataChannelMessage {
            data: BytesMut::from(&br#"{"t":"config","fps":12,"max_width":1600,"quality":78}"#[..]),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            msg,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert!(reply.config_changed);
        assert_eq!(tuning.fps, 12);
        assert_eq!(tuning.max_width, 1600);
        assert_eq!(tuning.quality, 78);
        assert_eq!(tuning.frame_interval(), Duration::from_millis(83));
    }

    #[test]
    fn file_control_messages_are_forwarded_to_file_receiver() {
        let input = WindowsInput::new().expect("初始化输入注入失败");
        let mut awaiting = None;
        let mut last_acked = 0;
        let mut tuning = SessionTuning::from_options(&WindowsHostOptions::default());
        let offer = RTCDataChannelMessage {
            data: BytesMut::from(
                &br#"{"t":"file_offer","id":"f1","name":"a.pdf","size":12345,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#[..],
            ),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            offer,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert!(matches!(
            reply.file_control,
            Some(ControlMessage::FileOffer { ref id, size: 12345, .. }) if id == "f1"
        ));
        let complete = RTCDataChannelMessage {
            data: BytesMut::from(&br#"{"t":"file_complete","id":"f1"}"#[..]),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            complete,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert!(matches!(
            reply.file_control,
            Some(ControlMessage::FileComplete { ref id }) if id == "f1"
        ));
    }

    #[test]
    fn watch_only_message_disables_remote_clipboard_and_input_acknowledges() {
        let input = WindowsInput::new().expect("初始化输入注入失败");
        let mut awaiting = None;
        let mut last_acked = 0;
        let mut tuning = SessionTuning::from_options(&WindowsHostOptions::default());
        let watch = RTCDataChannelMessage {
            data: BytesMut::from(&br#"{"t":"watch_only","enabled":true}"#[..]),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            watch,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert_eq!(reply.watch_only, Some(true));

        let clipboard = RTCDataChannelMessage {
            data: BytesMut::from(
                ControlMessage::Clipboard {
                    text: "不应写入".to_string(),
                }
                .to_json()
                .unwrap()
                .as_bytes(),
            ),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            clipboard,
            true,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert!(reply.remote_clipboard.is_none());
    }

    #[test]
    fn terminal_control_messages_are_decoded() {
        let input = WindowsInput::new().expect("初始化输入注入失败");
        let mut awaiting = None;
        let mut last_acked = 0;
        let mut tuning = SessionTuning::from_options(&WindowsHostOptions::default());
        let open = RTCDataChannelMessage {
            data: BytesMut::from(&br#"{"t":"terminal_open","cols":100,"rows":30}"#[..]),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            open,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert_eq!(reply.terminal_open, Some((100, 30)));

        let data = RTCDataChannelMessage {
            data: BytesMut::from(
                &ControlMessage::TerminalInput {
                    data: "ZWNobyBoaQo=".to_string(),
                }
                .to_json()
                .unwrap()
                .into_bytes()[..],
            ),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            data,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert_eq!(reply.terminal_input.as_deref(), Some(&b"echo hi\n"[..]));

        let close = RTCDataChannelMessage {
            data: BytesMut::from(&br#"{"t":"terminal_close"}"#[..]),
            is_string: true,
        };
        let reply = handle_control_message(
            &input,
            close,
            false,
            &mut awaiting,
            0,
            &mut last_acked,
            &mut tuning,
        );
        assert!(reply.terminal_close);
    }
}
