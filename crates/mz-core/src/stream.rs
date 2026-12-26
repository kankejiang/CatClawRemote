//! 被控端与主控端之间经 `control` DataChannel 传输的应用层串流协议。
//!
//! - 文本消息：JSON 控制消息（`frame` / `frame_ack` / `input` / `hello`）；
//! - 二进制消息：一帧 JPEG 被拆成固定大小的分片，头 12 字节后紧跟载荷。

use crate::REDACTED_SECRET;
use serde::{Deserialize, Serialize};
use std::fmt;

/// 单个 JPEG 帧分片的最大载荷字节数，避免超过 SCTP 单消息大小的实现上限。
pub const CHUNK_SIZE: usize = 24_000;

/// 帧分片魔数 + 版本 1 + 类型 1（frame chunk）。
pub const CHUNK_MAGIC: [u8; 4] = *b"MZ\x01\x01";
pub const CHUNK_HEADER_LEN: usize = 12;

/// 被控端显示器摘要（`MonitorList`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorDescription {
    pub index: u8,
    pub name: String,
    pub width: u16,
    pub height: u16,
    pub primary: bool,
}

/// 被控端可捕获的顶层窗口摘要（`WindowList`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowDescription {
    pub index: u8,
    pub title: String,
    pub width: u16,
    pub height: u16,
}

/// 经 DataChannel 文本发送的控制消息。
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ControlMessage {
    /// 被控端 → 主控端：一帧 JPEG 即将按分片发送。
    Frame {
        seq: u32,
        width: u16,
        height: u16,
        size: u32,
        chunks: u16,
    },
    /// 主控端 → 被控端：已收齐该帧，可发送下一帧（简单背压）。
    FrameAck { seq: u32 },
    /// 主控端 → 被控端：输入事件。
    Input { event: InputEvent },
    /// 被控端 → 主控端：被控屏幕尺寸（初始提示）。
    Hello { width: u16, height: u16 },
    /// 主控端 → 被控端：动态调整串流参数（缺省字段保持不变）。
    Config {
        #[serde(default)]
        fps: Option<u32>,
        #[serde(default)]
        max_width: Option<u16>,
        #[serde(default)]
        quality: Option<u8>,
    },
    /// 主控端 → 被控端：应用层 RTT 探测。
    Ping { ts: u64 },
    /// 被控端 → 主控端：回显 `Ping` 的时间戳。
    Pong { ts: u64 },
    /// 主控端 → 被控端：是否由主控端本地绘制光标（true 时被控端不把光标合成进视频帧）。
    CursorMode { local: bool },
    /// 被控端 → 主控端：光标位置与可见性（归一化到被控显示器）。
    Cursor { x: f32, y: f32, visible: bool },
    /// 被控端 → 主控端：光标形状（RGBA 像素按 base64 传输，仅在形状变化时发送）。
    CursorShape {
        width: u16,
        height: u16,
        hot_x: u16,
        hot_y: u16,
        rgba: String,
    },
    /// 主控端 → 被控端：仅观看模式（true 时被控端忽略输入与剪贴板写入）。
    WatchOnly { enabled: bool },
    /// 主控端 → 被控端：打开远程终端。
    TerminalOpen { cols: u16, rows: u16 },
    /// 被控端 → 主控端：终端已启动。`backend` 为 `conpty` / `pipe`（旧字段可选）。
    TerminalOpened {
        cols: u16,
        rows: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backend: Option<String>,
    },
    /// 主控端 → 被控端：终端输入（base64 字节）。
    TerminalInput { data: String },
    /// 被控端 → 主控端：终端输出（base64 字节）。
    TerminalOutput { data: String },
    /// 主控端 → 被控端：终端尺寸变化（Pipe 终端暂不 reshape）。
    TerminalResize { cols: u16, rows: u16 },
    /// 被控端 → 主控端：终端退出；`error` 为启动/运行错误。
    TerminalExit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// 主控端 → 被控端：关闭终端。
    TerminalClose,
    /// 被控端 → 主控端：可选显示器列表与当前选中项。
    MonitorList {
        monitors: Vec<MonitorDescription>,
        current: u8,
    },
    /// 主控端 → 被控端：切换捕获/控制的显示器。
    SelectMonitor { index: u8 },
    /// 被控端 → 主控端：可捕获的顶层窗口；current=-1 表示完整桌面。
    WindowList {
        windows: Vec<WindowDescription>,
        current: i32,
    },
    /// 主控端 → 被控端：捕获指定窗口；index=-1 回到完整桌面。
    SelectWindow { index: i32 },
    /// 主控端 → 被控端：重新枚举窗口并返回 `WindowList`。
    RefreshWindows,
    /// 双向：剪贴板纯文本（单条最多 [`CLIPBOARD_MAX_CHARS`] 个 UTF-16 码元）。
    Clipboard { text: String },
    /// 双向：剪贴板图片（JPEG，base64；单条最多 [`CLIPBOARD_IMAGE_MAX_BYTES`] 字节）。
    ClipboardImage {
        /// 编码格式；当前固定为 `jpeg`。
        format: String,
        width: u16,
        height: u16,
        data: String,
    },
    /// 双向：文件传输请求（发送方 → 接收方）；接收方回复 `FileAccept` 或 `FileReject`。
    FileOffer {
        id: String,
        name: String,
        size: u64,
        sha256: String,
    },
    /// 接收方 → 发送方：接受文件传输，并告知已持久化的字节偏移（0 表示从头开始）。
    FileAccept { id: String, offset: u64 },
    /// 接收方 → 发送方：拒绝文件传输（`reason` 为机器可读原因）。
    FileReject { id: String, reason: String },
    /// 发送方 → 接收方：全部 64KB 分块已发出。
    FileComplete { id: String },
    /// 发送方 → 接收方：取消当前文件传输（已写完的分片保留用于断点续传）。
    FileCancel { id: String },
    /// 接收方 → 发送方：文件校验结果（`ok=false` 时带 `reason`）。
    FileResult {
        id: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

impl ControlMessage {
    /// 消息类型短名，用于脱敏日志（不包含剪贴板文本等内容）。
    pub const fn kind(&self) -> &'static str {
        match self {
            ControlMessage::Frame { .. } => "frame",
            ControlMessage::FrameAck { .. } => "frame_ack",
            ControlMessage::Input { .. } => "input",
            ControlMessage::Hello { .. } => "hello",
            ControlMessage::Config { .. } => "config",
            ControlMessage::Ping { .. } => "ping",
            ControlMessage::Pong { .. } => "pong",
            ControlMessage::CursorMode { .. } => "cursor_mode",
            ControlMessage::Cursor { .. } => "cursor",
            ControlMessage::CursorShape { .. } => "cursor_shape",
            ControlMessage::WatchOnly { .. } => "watch_only",
            ControlMessage::TerminalOpen { .. } => "terminal_open",
            ControlMessage::TerminalOpened { .. } => "terminal_opened",
            ControlMessage::TerminalInput { .. } => "terminal_input",
            ControlMessage::TerminalOutput { .. } => "terminal_output",
            ControlMessage::TerminalResize { .. } => "terminal_resize",
            ControlMessage::TerminalExit { .. } => "terminal_exit",
            ControlMessage::TerminalClose => "terminal_close",
            ControlMessage::MonitorList { .. } => "monitor_list",
            ControlMessage::SelectMonitor { .. } => "select_monitor",
            ControlMessage::WindowList { .. } => "window_list",
            ControlMessage::SelectWindow { .. } => "select_window",
            ControlMessage::RefreshWindows => "refresh_windows",
            ControlMessage::Clipboard { .. } => "clipboard",
            ControlMessage::ClipboardImage { .. } => "clipboard_image",
            ControlMessage::FileOffer { .. } => "file_offer",
            ControlMessage::FileAccept { .. } => "file_accept",
            ControlMessage::FileReject { .. } => "file_reject",
            ControlMessage::FileComplete { .. } => "file_complete",
            ControlMessage::FileCancel { .. } => "file_cancel",
            ControlMessage::FileResult { .. } => "file_result",
        }
    }
}

impl fmt::Debug for ControlMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ControlMessage::Frame {
                seq,
                width,
                height,
                size,
                chunks,
            } => f
                .debug_struct("Frame")
                .field("seq", seq)
                .field("width", width)
                .field("height", height)
                .field("size", size)
                .field("chunks", chunks)
                .finish(),
            ControlMessage::FrameAck { seq } => {
                f.debug_struct("FrameAck").field("seq", seq).finish()
            }
            ControlMessage::Input { event } => f
                .debug_struct("Input")
                .field("event", &event.kind())
                .finish(),
            ControlMessage::Hello { width, height } => f
                .debug_struct("Hello")
                .field("width", width)
                .field("height", height)
                .finish(),
            ControlMessage::Config {
                fps,
                max_width,
                quality,
            } => f
                .debug_struct("Config")
                .field("fps", fps)
                .field("max_width", max_width)
                .field("quality", quality)
                .finish(),
            ControlMessage::Ping { ts } => f.debug_struct("Ping").field("ts", ts).finish(),
            ControlMessage::Pong { ts } => f.debug_struct("Pong").field("ts", ts).finish(),
            ControlMessage::CursorMode { local } => {
                f.debug_struct("CursorMode").field("local", local).finish()
            }
            ControlMessage::Cursor { x, y, visible } => f
                .debug_struct("Cursor")
                .field("x", x)
                .field("y", y)
                .field("visible", visible)
                .finish(),
            ControlMessage::CursorShape {
                width,
                height,
                hot_x,
                hot_y,
                rgba,
            } => f
                .debug_struct("CursorShape")
                .field("width", width)
                .field("height", height)
                .field("hot_x", hot_x)
                .field("hot_y", hot_y)
                .field("rgba_len", &rgba.len())
                .finish(),
            ControlMessage::WatchOnly { enabled } => f
                .debug_struct("WatchOnly")
                .field("enabled", enabled)
                .finish(),
            ControlMessage::TerminalOpen { cols, rows } => f
                .debug_struct("TerminalOpen")
                .field("cols", cols)
                .field("rows", rows)
                .finish(),
            ControlMessage::TerminalOpened {
                cols,
                rows,
                backend,
            } => f
                .debug_struct("TerminalOpened")
                .field("cols", cols)
                .field("rows", rows)
                .field("backend", backend)
                .finish(),
            ControlMessage::TerminalInput { data } => f
                .debug_struct("TerminalInput")
                .field("bytes", &data.len())
                .finish(),
            ControlMessage::TerminalOutput { data } => f
                .debug_struct("TerminalOutput")
                .field("bytes", &data.len())
                .finish(),
            ControlMessage::TerminalResize { cols, rows } => f
                .debug_struct("TerminalResize")
                .field("cols", cols)
                .field("rows", rows)
                .finish(),
            ControlMessage::TerminalExit { code, error } => f
                .debug_struct("TerminalExit")
                .field("code", code)
                .field("error", error)
                .finish(),
            ControlMessage::TerminalClose => f.debug_struct("TerminalClose").finish(),
            ControlMessage::MonitorList { monitors, current } => f
                .debug_struct("MonitorList")
                .field("monitors", monitors)
                .field("current", current)
                .finish(),
            ControlMessage::SelectMonitor { index } => f
                .debug_struct("SelectMonitor")
                .field("index", index)
                .finish(),
            ControlMessage::WindowList { windows, current } => f
                .debug_struct("WindowList")
                .field("windows", windows)
                .field("current", current)
                .finish(),
            ControlMessage::SelectWindow { index } => f
                .debug_struct("SelectWindow")
                .field("index", index)
                .finish(),
            ControlMessage::RefreshWindows => f.debug_struct("RefreshWindows").finish(),
            ControlMessage::Clipboard { text } => f
                .debug_struct("Clipboard")
                .field("chars", &text.chars().count())
                .field("text", &REDACTED_SECRET)
                .finish(),
            ControlMessage::ClipboardImage {
                format,
                width,
                height,
                data,
            } => f
                .debug_struct("ClipboardImage")
                .field("format", format)
                .field("width", width)
                .field("height", height)
                .field("bytes", &data.len())
                .finish(),
            ControlMessage::FileOffer {
                id,
                name: _,
                size,
                sha256,
            } => f
                .debug_struct("FileOffer")
                .field("id", id)
                .field("name", &REDACTED_SECRET)
                .field("size", size)
                .field("sha256", sha256)
                .finish(),
            ControlMessage::FileAccept { id, offset } => f
                .debug_struct("FileAccept")
                .field("id", id)
                .field("offset", offset)
                .finish(),
            ControlMessage::FileReject { id, reason } => f
                .debug_struct("FileReject")
                .field("id", id)
                .field("reason", reason)
                .finish(),
            ControlMessage::FileComplete { id } => {
                f.debug_struct("FileComplete").field("id", id).finish()
            }
            ControlMessage::FileCancel { id } => {
                f.debug_struct("FileCancel").field("id", id).finish()
            }
            ControlMessage::FileResult { id, ok, reason } => f
                .debug_struct("FileResult")
                .field("id", id)
                .field("ok", ok)
                .field("reason", reason)
                .finish(),
        }
    }
}

/// 剪贴板文本同步的单条上限（字符数），避免大段文本长时间占用 DataChannel。
pub const CLIPBOARD_MAX_CHARS: usize = 8000;
/// 剪贴板图片同步的 JPEG 原始字节上限（base64 后约 213KB，控制在 DataChannel 单条上限内）。
pub const CLIPBOARD_IMAGE_MAX_BYTES: usize = 160 * 1024;
/// 剪贴板图片同步的最大边长，超过时先缩放再编码。
pub const CLIPBOARD_IMAGE_MAX_WIDTH: u16 = 1280;

/// 按 [`CLIPBOARD_MAX_CHARS`] 截断剪贴板文本，保留完整字符边界。
pub fn truncate_clipboard(text: &str) -> String {
    if text.chars().count() <= CLIPBOARD_MAX_CHARS {
        text.to_string()
    } else {
        text.chars().take(CLIPBOARD_MAX_CHARS).collect()
    }
}

/// 触摸阶段（触屏模式）：按下、移动、抬起、取消。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// 输入事件；坐标使用相对被控屏幕的 0.0–1.0 归一化值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum InputEvent {
    MouseMove {
        x: f64,
        y: f64,
    },
    /// 按键编号：1 左键、2 中键、3 右键、4 后退、5 前进（Windows 端映射为 XBUTTON1/2，Linux 端映射为 X11 按钮 8/9）。
    MouseButton {
        button: u8,
        down: bool,
    },
    /// 滚轮：`dy > 0` 向上，`dx > 0` 向右，单位为滚轮格。
    Wheel {
        dx: f64,
        dy: f64,
    },
    /// X11 keysym（例如 `0x0061` = `a`，`0xff1b` = Escape）。
    Key {
        keysym: u32,
        down: bool,
    },
    /// 触摸屏类输入（触屏模式）：`id` 为触点编号 0–9；Windows 端通过
    /// `InjectTouchInput` 注入，Linux 端暂不支持并忽略。
    Touch {
        id: u8,
        phase: TouchPhase,
        x: f64,
        y: f64,
    },
}

impl InputEvent {
    /// 输入事件类型短名，用于脱敏日志（不包含按键、坐标等细节）。
    pub const fn kind(&self) -> &'static str {
        match self {
            InputEvent::MouseMove { .. } => "mouse_move",
            InputEvent::MouseButton { .. } => "mouse_button",
            InputEvent::Wheel { .. } => "wheel",
            InputEvent::Key { .. } => "key",
            InputEvent::Touch { .. } => "touch",
        }
    }
}

impl ControlMessage {
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

/// 解析后的帧分片视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameChunk<'a> {
    pub seq: u32,
    pub index: u16,
    pub total: u16,
    pub payload: &'a [u8],
}

/// 把一帧 JPEG 编码为若干分片消息。
pub fn encode_frame_chunks(seq: u32, jpeg: &[u8]) -> Vec<Vec<u8>> {
    let total = jpeg.len().div_ceil(CHUNK_SIZE).max(1);
    let total_u16 = u16::try_from(total).unwrap_or(u16::MAX);
    let mut out = Vec::with_capacity(total);
    for (i, chunk) in jpeg.chunks(CHUNK_SIZE).enumerate() {
        if i >= total_u16 as usize {
            break;
        }
        let mut buf = Vec::with_capacity(CHUNK_HEADER_LEN + chunk.len());
        buf.extend_from_slice(&CHUNK_MAGIC);
        buf.extend_from_slice(&seq.to_be_bytes());
        buf.extend_from_slice(&(i as u16).to_be_bytes());
        buf.extend_from_slice(&total_u16.to_be_bytes());
        buf.extend_from_slice(chunk);
        out.push(buf);
    }
    out
}

/// 解析一个二进制帧分片；魔数或长度不合法时返回 `None`。
pub fn decode_frame_chunk(data: &[u8]) -> Option<FrameChunk<'_>> {
    if data.len() < CHUNK_HEADER_LEN || data[..4] != CHUNK_MAGIC {
        return None;
    }
    let seq = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let index = u16::from_be_bytes([data[8], data[9]]);
    let total = u16::from_be_bytes([data[10], data[11]]);
    if total == 0 || index >= total {
        return None;
    }
    Some(FrameChunk {
        seq,
        index,
        total,
        payload: &data[CHUNK_HEADER_LEN..],
    })
}

/// 收齐完整 JPEG 帧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledFrame {
    pub seq: u32,
    pub jpeg: Vec<u8>,
}

/// 按分片组装一帧 JPEG；乱序/重复分片可容忍，切换 `seq` 时丢弃旧帧。
#[derive(Debug, Default)]
pub struct FrameAssembler {
    seq: Option<u32>,
    total: u16,
    chunks: Vec<Option<Vec<u8>>>,
}

impl FrameAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// 输入一个分片；收齐一帧时返回 `Some(frame)` 并重置状态。
    pub fn push(&mut self, data: &[u8]) -> Option<AssembledFrame> {
        let chunk = decode_frame_chunk(data)?;
        if self.seq != Some(chunk.seq) {
            self.seq = Some(chunk.seq);
            self.total = chunk.total;
            self.chunks = vec![None; chunk.total as usize];
        } else if self.total != chunk.total {
            return None;
        }
        self.chunks[chunk.index as usize] = Some(chunk.payload.to_vec());
        if self.chunks.iter().any(|c| c.is_none()) {
            return None;
        }
        let seq = chunk.seq;
        let jpeg: Vec<u8> = self
            .chunks
            .drain(..)
            .flat_map(|c| c.unwrap_or_default())
            .collect();
        self.seq = None;
        self.total = 0;
        Some(AssembledFrame { seq, jpeg })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_message_roundtrip() {
        let msgs = vec![
            ControlMessage::Frame {
                seq: 7,
                width: 1280,
                height: 720,
                size: 60_000,
                chunks: 3,
            },
            ControlMessage::FrameAck { seq: 7 },
            ControlMessage::Hello {
                width: 1920,
                height: 1080,
            },
            ControlMessage::Config {
                fps: Some(12),
                max_width: Some(1600),
                quality: Some(78),
            },
            ControlMessage::Config {
                fps: None,
                max_width: None,
                quality: Some(50),
            },
            ControlMessage::Ping {
                ts: 1_700_000_000_000,
            },
            ControlMessage::Pong {
                ts: 1_700_000_000_000,
            },
            ControlMessage::CursorMode { local: true },
            ControlMessage::Cursor {
                x: 0.25,
                y: 0.75,
                visible: true,
            },
            ControlMessage::CursorShape {
                width: 2,
                height: 2,
                hot_x: 1,
                hot_y: 0,
                rgba: "AQIDBA==".to_string(),
            },
            ControlMessage::WatchOnly { enabled: true },
            ControlMessage::TerminalOpen {
                cols: 120,
                rows: 32,
            },
            ControlMessage::TerminalOpened {
                cols: 120,
                rows: 32,
                backend: Some("conpty".to_string()),
            },
            ControlMessage::TerminalInput {
                data: "ZWNobyBoaQo=".to_string(),
            },
            ControlMessage::TerminalOutput {
                data: "aGVsbG8K".to_string(),
            },
            ControlMessage::TerminalResize {
                cols: 100,
                rows: 30,
            },
            ControlMessage::TerminalExit {
                code: Some(0),
                error: None,
            },
            ControlMessage::TerminalClose,
            ControlMessage::MonitorList {
                monitors: vec![MonitorDescription {
                    index: 0,
                    name: "\\\\.\\DISPLAY1".to_string(),
                    width: 1920,
                    height: 1080,
                    primary: true,
                }],
                current: 0,
            },
            ControlMessage::SelectMonitor { index: 1 },
            ControlMessage::WindowList {
                windows: vec![WindowDescription {
                    index: 0,
                    title: "记事本".to_string(),
                    width: 800,
                    height: 600,
                }],
                current: -1,
            },
            ControlMessage::SelectWindow { index: 0 },
            ControlMessage::RefreshWindows,
            ControlMessage::Clipboard {
                text: "你好，剪贴板 hello".to_string(),
            },
            ControlMessage::ClipboardImage {
                format: "jpeg".to_string(),
                width: 16,
                height: 8,
                data: "aW1hZ2U=".to_string(),
            },
            ControlMessage::FileOffer {
                id: "f1".to_string(),
                name: "a.pdf".to_string(),
                size: 12345,
                sha256: "a".repeat(64),
            },
            ControlMessage::FileAccept {
                id: "f1".to_string(),
                offset: 65536,
            },
            ControlMessage::FileReject {
                id: "f1".to_string(),
                reason: "too_large".to_string(),
            },
            ControlMessage::FileComplete {
                id: "f1".to_string(),
            },
            ControlMessage::FileResult {
                id: "f1".to_string(),
                ok: false,
                reason: Some("hash_mismatch".to_string()),
            },
            ControlMessage::Input {
                event: InputEvent::MouseMove { x: 0.25, y: 0.75 },
            },
            ControlMessage::Input {
                event: InputEvent::MouseButton {
                    button: 1,
                    down: true,
                },
            },
            ControlMessage::Input {
                event: InputEvent::Wheel { dx: 0.0, dy: -1.0 },
            },
            ControlMessage::Input {
                event: InputEvent::Key {
                    keysym: 0x0061,
                    down: false,
                },
            },
            ControlMessage::Input {
                event: InputEvent::Touch {
                    id: 0,
                    phase: TouchPhase::Down,
                    x: 0.25,
                    y: 0.75,
                },
            },
        ];
        for msg in msgs {
            let json = msg.to_json().unwrap();
            assert_eq!(ControlMessage::from_json(&json).unwrap(), msg);
        }
        let json = ControlMessage::Input {
            event: InputEvent::Key {
                keysym: 0x0061,
                down: true,
            },
        }
        .to_json()
        .unwrap();
        assert!(json.contains("\"t\":\"input\""));
        assert!(json.contains("\"k\":\"key\""));
        let touch = ControlMessage::Input {
            event: InputEvent::Touch {
                id: 1,
                phase: TouchPhase::Move,
                x: 0.5,
                y: 0.5,
            },
        };
        let json = touch.to_json().unwrap();
        assert!(json.contains("\"k\":\"touch\""));
        assert!(json.contains("\"phase\":\"move\""));
        assert_eq!(ControlMessage::from_json(&json).unwrap(), touch);

        let config = ControlMessage::Config {
            fps: Some(10),
            max_width: None,
            quality: Some(65),
        };
        let json = config.to_json().unwrap();
        assert!(json.contains("\"t\":\"config\""));
        assert_eq!(ControlMessage::from_json(&json).unwrap(), config);
        // 缺省字段可省略，反序列化为 None。
        let partial = ControlMessage::from_json(r#"{"t":"config","quality":80}"#).unwrap();
        assert_eq!(
            partial,
            ControlMessage::Config {
                fps: None,
                max_width: None,
                quality: Some(80),
            }
        );
    }

    #[test]
    fn clipboard_truncates_at_char_boundary() {
        let short = "abc";
        assert_eq!(truncate_clipboard(short), short);
        let long: String = "汉".repeat(CLIPBOARD_MAX_CHARS + 5);
        let cut = truncate_clipboard(&long);
        assert_eq!(cut.chars().count(), CLIPBOARD_MAX_CHARS);
        assert!(cut.ends_with('汉'));
    }

    #[test]
    fn frame_chunks_roundtrip_in_order() {
        let jpeg: Vec<u8> = (0..(CHUNK_SIZE * 2 + 123))
            .map(|i| (i % 251) as u8)
            .collect();
        let chunks = encode_frame_chunks(42, &jpeg);
        assert_eq!(chunks.len(), 3);
        let mut assembler = FrameAssembler::new();
        assert!(assembler.push(&chunks[0]).is_none());
        assert!(assembler.push(&chunks[1]).is_none());
        let frame = assembler
            .push(&chunks[2])
            .expect("third chunk completes frame");
        assert_eq!(frame.seq, 42);
        assert_eq!(frame.jpeg, jpeg);
    }

    #[test]
    fn frame_assembler_handles_out_of_order_and_duplicate_chunks() {
        let jpeg: Vec<u8> = (0..(CHUNK_SIZE + 5)).map(|i| (i % 97) as u8).collect();
        let chunks = encode_frame_chunks(9, &jpeg);
        let mut assembler = FrameAssembler::new();
        assert!(assembler.push(&chunks[1]).is_none());
        assert!(assembler.push(&chunks[1]).is_none());
        let frame = assembler.push(&chunks[0]).expect("frame complete");
        assert_eq!(frame.seq, 9);
        assert_eq!(frame.jpeg, jpeg);
    }

    #[test]
    fn frame_assembler_drops_stale_seq() {
        let first = encode_frame_chunks(1, &vec![1u8; CHUNK_SIZE + 1]);
        let second = encode_frame_chunks(2, &[2u8; 10]);
        let mut assembler = FrameAssembler::new();
        assert!(assembler.push(&first[0]).is_none());
        // 新帧到来后丢弃未收齐的旧帧。
        let frame = assembler
            .push(&second[0])
            .expect("new sequence starts fresh");
        assert_eq!(frame.seq, 2);
        assert_eq!(frame.jpeg, vec![2u8; 10]);
    }

    #[test]
    fn rejects_invalid_chunk() {
        assert!(decode_frame_chunk(b"short").is_none());
        let mut bad = encode_frame_chunks(1, b"abc")[0].clone();
        bad[0] = b'X';
        assert!(decode_frame_chunk(&bad).is_none());
        assert!(FrameAssembler::new().push(&bad).is_none());
    }

    #[test]
    fn debug_output_redacts_clipboard_text_and_input_details() {
        let clipboard = ControlMessage::Clipboard {
            text: "密码是 123456".to_string(),
        };
        let debug = format!("{clipboard:?}");
        assert!(!debug.contains("123456"));
        assert!(debug.contains(REDACTED_SECRET));
        assert_eq!(clipboard.kind(), "clipboard");

        let image = ControlMessage::ClipboardImage {
            format: "jpeg".to_string(),
            width: 2,
            height: 2,
            data: "c2VjcmV0LWltYWdl".to_string(),
        };
        let image_debug = format!("{image:?}");
        assert!(!image_debug.contains("c2VjcmV0LWltYWdl"));
        assert_eq!(image.kind(), "clipboard_image");

        let input = ControlMessage::Input {
            event: InputEvent::Key {
                keysym: 0x0061,
                down: true,
            },
        };
        let debug = format!("{input:?}");
        assert!(debug.contains("key"));
        assert!(!debug.contains("0x61"));
        assert_eq!(input.kind(), "input");
        assert_eq!(
            InputEvent::MouseMove { x: 0.5, y: 0.5 }.kind(),
            "mouse_move"
        );
        assert_eq!(
            InputEvent::MouseButton {
                button: 1,
                down: true
            }
            .kind(),
            "mouse_button"
        );
        assert_eq!(InputEvent::Wheel { dx: 0.0, dy: 1.0 }.kind(), "wheel");
    }

    #[test]
    fn debug_output_redacts_file_offer_name() {
        let offer = ControlMessage::FileOffer {
            id: "f1".to_string(),
            name: "机密合同.pdf".to_string(),
            size: 1024,
            sha256: "b".repeat(64),
        };
        let debug = format!("{offer:?}");
        assert!(!debug.contains("机密合同"), "{debug}");
        assert!(debug.contains(REDACTED_SECRET));
        assert_eq!(offer.kind(), "file_offer");
        assert_eq!(
            ControlMessage::FileAccept {
                id: "f1".to_string(),
                offset: 0
            }
            .kind(),
            "file_accept"
        );
        assert_eq!(
            ControlMessage::FileReject {
                id: "f1".to_string(),
                reason: "busy".to_string()
            }
            .kind(),
            "file_reject"
        );
        assert_eq!(
            ControlMessage::FileComplete {
                id: "f1".to_string()
            }
            .kind(),
            "file_complete"
        );
        let result = ControlMessage::FileResult {
            id: "f1".to_string(),
            ok: true,
            reason: None,
        };
        assert_eq!(result.kind(), "file_result");
        let json = result.to_json().unwrap();
        assert!(
            !json.contains("reason"),
            "成功结果应省略 reason 字段: {json}"
        );
        let back = ControlMessage::from_json(
            r#"{"t":"file_result","id":"f1","ok":false,"reason":"hash_mismatch"}"#,
        )
        .unwrap();
        assert_eq!(
            back,
            ControlMessage::FileResult {
                id: "f1".to_string(),
                ok: false,
                reason: Some("hash_mismatch".to_string())
            }
        );
    }
}
