//! Linux 端与主控端之间经 `control` DataChannel 传输的应用层协议。
//!
//! - 文本消息：JSON 控制消息（`frame` / `frame_ack` / `input` / `hello`）；
//! - 二进制消息：一帧 JPEG 被拆成固定大小的分片，头 12 字节后紧跟载荷。

use serde::{Deserialize, Serialize};

/// 单个 JPEG 帧分片的最大载荷字节数，避免超过 SCTP 单消息大小的实现上限。
pub const CHUNK_SIZE: usize = 24_000;

/// 帧分片魔数 + 版本 1 + 类型 1（frame chunk）。
pub const CHUNK_MAGIC: [u8; 4] = *b"MZ\x01\x01";
pub const CHUNK_HEADER_LEN: usize = 12;

/// 经 DataChannel 文本发送的控制消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
}

/// 输入事件；坐标使用相对被控屏幕的 0.0–1.0 归一化值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum InputEvent {
    MouseMove {
        x: f64,
        y: f64,
    },
    /// X11 按键编号：1 左键、2 中键、3 右键。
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
}
