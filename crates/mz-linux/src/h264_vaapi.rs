//! Linux VA-API H.264 编码器（Intel iHD / `h264_vaapi`）。
//!
//! 通过 ffmpeg 子进程完成 RGB24 → NV12 → VA-API 编码，输出 Annex-B 访问单元。
//! 帧边界由 [`AuSplitter`] 解析；PLI 关键帧请求暂不强制插入 IDR，依赖 2 秒 GOP。

use anyhow::{bail, Context, Result};
use mz_core::image::RgbImage;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct VaapiH264Encoder {
    child: Child,
    stdin: ChildStdin,
    frames: Receiver<Vec<u8>>,
    reader: Option<JoinHandle<()>>,
    width: u16,
    height: u16,
    fps: u32,
    bitrate: u32,
    primed: u8,
    force_keyframe: bool,
}

impl VaapiH264Encoder {
    pub fn new(width: u16, height: u16, fps: u32, bitrate: u32) -> Result<Self> {
        if width == 0 || height == 0 || !width.is_multiple_of(16) || !height.is_multiple_of(16) {
            bail!("VA-API H.264 编码尺寸需为 16 的正整数倍: {width}x{height}");
        }
        let fps = fps.clamp(1, 60);
        let device =
            std::env::var("MZ_VAAPI_DEVICE").unwrap_or_else(|_| "/dev/dri/renderD128".to_string());
        if !Path::new(&device).exists() {
            bail!("VA-API 设备不存在: {device}（可用 MZ_VAAPI_DEVICE 指定 render node）");
        }
        let probe = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-vaapi_device",
                &device,
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=64x64:r=1",
                "-frames:v",
                "1",
                "-vf",
                "format=nv12,hwupload",
                "-c:v",
                "h264_vaapi",
                "-f",
                "null",
                "-",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("执行 VA-API 预检失败（请确认已安装 ffmpeg）")?;
        if !probe.success() {
            bail!("VA-API 设备不可用或 h264_vaapi 不可用: {device}");
        }
        let gop = (fps.saturating_mul(2)).max(1);
        let bitrate = bitrate.clamp(super::h264::MIN_BITRATE_BPS, super::h264::MAX_BITRATE_BPS);
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-vaapi_device",
                &device,
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-s",
                &format!("{width}x{height}"),
                "-framerate",
                &fps.to_string(),
                "-i",
                "pipe:0",
                "-vf",
                "format=nv12,hwupload",
                "-c:v",
                "h264_vaapi",
                "-profile:v",
                "high",
                "-bf",
                "0",
                "-g",
                &gop.to_string(),
                "-b:v",
                &bitrate.to_string(),
                "-maxrate",
                &bitrate.to_string(),
                "-bufsize",
                &bitrate.to_string(),
                "-async_depth",
                "1",
                "-flush_packets",
                "1",
                "-f",
                "h264",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("启动 ffmpeg/h264_vaapi 失败（请确认已安装 ffmpeg 与 iHD 驱动）")?;
        let stdin = child.stdin.take().context("读取 ffmpeg stdin 失败")?;
        let stdout = child.stdout.take().context("读取 ffmpeg stdout 失败")?;
        let (tx, frames) = mpsc::channel();
        let reader = thread::Builder::new()
            .name("mz-linux-vaapi".to_string())
            .spawn(move || read_access_units(stdout, tx))
            .context("启动 VA-API 输出读取线程失败")?;
        Ok(Self {
            child,
            stdin,
            frames,
            reader: Some(reader),
            width,
            height,
            fps,
            bitrate,
            primed: 0,
            force_keyframe: false,
        })
    }

    pub fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn bitrate(&self) -> u32 {
        self.bitrate
    }

    pub fn request_key_frame(&mut self) {
        // ffmpeg 管道无法直接插入 IDR；下一次编码前重启编码器，输出新的 SPS/PPS/IDR。
        self.force_keyframe = true;
    }

    pub fn set_bitrate(&mut self, bitrate: u32) -> u32 {
        self.bitrate = bitrate.clamp(super::h264::MIN_BITRATE_BPS, super::h264::MAX_BITRATE_BPS);
        self.bitrate
    }

    pub fn encode(&mut self, image: &RgbImage) -> Result<Vec<u8>> {
        if image.width != self.width || image.height != self.height {
            bail!(
                "输入帧尺寸 {}x{} 与 VA-API 编码器 {}x{} 不一致",
                image.width,
                image.height,
                self.width,
                self.height
            );
        }
        if self.force_keyframe {
            let replacement = Self::new(self.width, self.height, self.fps, self.bitrate)?;
            let old = std::mem::replace(self, replacement);
            drop(old);
        }
        self.stdin
            .write_all(&image.data)
            .context("写入 VA-API 编码器输入失败")?;
        self.stdin.flush().context("刷新 VA-API 编码器输入失败")?;
        // h264_vaapi 至少需要再输入两帧才会输出第一帧的访问单元；前两帧先返回空，
        // 从第三帧开始每次读取到上一帧，形成固定两帧延迟。
        if self.primed < 2 {
            self.primed += 1;
            return Ok(Vec::new());
        }
        match self.frames.recv_timeout(Duration::from_secs(5)) {
            Ok(frame) => Ok(frame),
            Err(RecvTimeoutError::Timeout) => {
                bail!("等待 VA-API 编码输出超时（ffmpeg 可能未启用 h264_vaapi）")
            }
            Err(RecvTimeoutError::Disconnected) => {
                bail!("VA-API 编码进程已退出（请检查 /dev/dri/renderD128 与 iHD 驱动）")
            }
        }
    }
}

impl Drop for VaapiH264Encoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// 从 ffmpeg 的 Annex-B 字节流中切出访问单元。
struct AuSplitter {
    buffer: Vec<u8>,
    current: Vec<Vec<u8>>,
    seen_vcl: bool,
}

impl AuSplitter {
    fn new() -> Self {
        Self {
            buffer: Vec::new(),
            current: Vec::new(),
            seen_vcl: false,
        }
    }

    fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buffer.extend_from_slice(data);
        let starts = start_codes(&self.buffer);
        if starts.len() < 2 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for pair in starts.windows(2) {
            let start = pair[0];
            let end = pair[1];
            let nal = self.buffer[start..end].to_vec();
            self.accept_nal(nal, &mut out);
        }
        let last = *starts.last().unwrap_or(&0);
        self.buffer.drain(..last);
        out
    }

    fn accept_nal(&mut self, nal: Vec<u8>, out: &mut Vec<Vec<u8>>) {
        let Some(header) = nal_header_type(&nal) else {
            return;
        };
        let is_vcl = header == 1 || header == 5;
        if is_vcl {
            if self.seen_vcl {
                let au = take_joined(&mut self.current);
                if !au.is_empty() {
                    out.push(au);
                }
            }
            self.current.push(nal);
            self.seen_vcl = true;
        } else if self.seen_vcl {
            // VCL 之后的 SEI 属于下一个访问单元；它同时也标志着当前访问单元结束。
            let au = take_joined(&mut self.current);
            if !au.is_empty() {
                out.push(au);
            }
            self.current.push(nal);
            self.seen_vcl = false;
        } else {
            self.current.push(nal);
        }
    }

    fn flush(&mut self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if !self.buffer.is_empty() {
            let nal = std::mem::take(&mut self.buffer);
            self.accept_nal(nal, &mut out);
        }
        if self.seen_vcl {
            let au = take_joined(&mut self.current);
            if !au.is_empty() {
                out.push(au);
            }
        }
        self.current.clear();
        self.seen_vcl = false;
        out
    }
}

fn take_joined(parts: &mut Vec<Vec<u8>>) -> Vec<u8> {
    let total: usize = parts.iter().map(Vec::len).sum();
    let mut out = Vec::with_capacity(total);
    for part in parts.drain(..) {
        out.extend_from_slice(&part);
    }
    out
}

fn start_codes(data: &[u8]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 2 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                starts.push(i);
                i += 3;
                continue;
            }
            if i + 3 < data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                starts.push(i);
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    starts
}

fn nal_header_type(nal: &[u8]) -> Option<u8> {
    let start = start_codes(nal).first().copied()?;
    let sc = if nal.get(start + 2) == Some(&1) { 3 } else { 4 };
    nal.get(start + sc).map(|byte| byte & 0x1f)
}

fn read_access_units(mut stdout: impl Read, tx: mpsc::Sender<Vec<u8>>) {
    let mut splitter = AuSplitter::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        match stdout.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                for au in splitter.push(&buffer[..n]) {
                    if tx.send(au).is_err() {
                        return;
                    }
                }
            }
            Err(_) => break,
        }
    }
    for au in splitter.flush() {
        let _ = tx.send(au);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nal(nal_type: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0, 0, 0, 1, nal_type & 0x1f];
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn splits_access_units_after_vcl_and_sei() {
        let mut splitter = AuSplitter::new();
        let mut out = Vec::new();
        for unit in [
            nal(7, &[0x11]),
            nal(8, &[0x22]),
            nal(6, &[0x33]),
            nal(5, &[0x44]),
            nal(6, &[0x55]),
            nal(1, &[0x66]),
            nal(6, &[0x77]),
        ] {
            out.extend(splitter.push(&unit));
        }
        out.extend(splitter.flush());
        assert_eq!(out.len(), 2, "应得到 IDR 与 P 两个访问单元");
        assert!(out[0].windows(5).any(|w| w == [0, 0, 0, 1, 5]));
        assert!(out[1].windows(5).any(|w| w == [0, 0, 0, 1, 1]));
    }

    #[test]
    fn splits_on_next_vcl_when_no_sei_follows() {
        let mut splitter = AuSplitter::new();
        let mut out = Vec::new();
        for unit in [nal(5, &[0x11]), nal(1, &[0x22]), nal(1, &[0x33])] {
            out.extend(splitter.push(&unit));
        }
        out.extend(splitter.flush());
        assert_eq!(out.len(), 3);
    }
}
