//! Windows 系统声音采集（T3.7）：WASAPI 共享模式 loopback 抓取默认播放设备的混音输出。
//!
//! 采集在独立线程中运行（COM MTA），通过有界 tokio 通道把原始 PCM 分块交给异步编码
//! 任务；[`WindowsAudioLoopback`] 销毁时通知线程停止并回收 COM 资源。

use anyhow::{bail, Context, Result};
use mz_core::audio::{AudioPcmConverter, PcmSampleFormat};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use windows::core::{IUnknown, GUID};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

const WAVE_FORMAT_PCM_TAG: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
const WAVE_FORMAT_EXTENSIBLE_MIN_CB_SIZE: u16 = 22;
/// 共享模式循环采集的缓冲时长（100ns 单位，1 秒；按 10ms 轮询排空不会引入额外发送延迟）。
const LOOPBACK_BUFFER_DURATION_100NS: i64 = 10_000_000;
/// 采集线程与异步编码任务之间的分块通道容量（约 64 × 10ms）。
const CHUNK_CHANNEL_CAPACITY: usize = 64;
const CAPTURE_POLL_INTERVAL: Duration = Duration::from_millis(10);

// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT / KSDATAFORMAT_SUBTYPE_PCM。
const SUBFORMAT_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const SUBFORMAT_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

/// 已解析的 WASAPI 混音格式（当前支持 16 位整数 PCM 与 32 位浮点 PCM）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioStreamFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub block_align: u16,
    pub is_float: bool,
}

impl AudioStreamFormat {
    /// 每帧（所有声道）字节数。
    pub fn bytes_per_frame(&self) -> usize {
        self.block_align as usize
    }

    /// 采样格式（小端）。
    pub fn sample_format(&self) -> PcmSampleFormat {
        if self.is_float {
            PcmSampleFormat::F32Le
        } else {
            PcmSampleFormat::I16Le
        }
    }

    /// 创建把该采集格式转换为 48 kHz 立体声 20ms 帧的 PCM 转换器。
    pub fn to_pcm_converter(&self) -> Result<AudioPcmConverter> {
        AudioPcmConverter::new(self.sample_rate, self.channels, self.sample_format())
    }
}

fn parse_wave_format(
    format_tag: u16,
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    bits_per_sample: u16,
    subformat: Option<GUID>,
) -> Result<AudioStreamFormat> {
    let is_float = match format_tag {
        WAVE_FORMAT_PCM_TAG => false,
        WAVE_FORMAT_IEEE_FLOAT_TAG => true,
        WAVE_FORMAT_EXTENSIBLE_TAG => {
            let Some(subformat) = subformat else {
                bail!("WAVE_FORMAT_EXTENSIBLE 缺少子格式 GUID");
            };
            if subformat == SUBFORMAT_IEEE_FLOAT {
                true
            } else if subformat == SUBFORMAT_PCM {
                false
            } else {
                bail!("不支持的 WAVE_FORMAT_EXTENSIBLE 子格式: {subformat:?}");
            }
        }
        other => bail!("不支持的 WASAPI 混音格式标签: 0x{other:04x}"),
    };
    match (is_float, bits_per_sample) {
        (true, 32) => {}
        (true, bits) => bail!("不支持的浮点位深: {bits}（仅支持 32 位浮点）"),
        (false, 16) => {}
        (false, bits) => bail!("不支持的 PCM 位深: {bits}（仅支持 16 位整数 PCM）"),
    }
    if channels == 0 || channels > 8 {
        bail!("不支持的 WASAPI 声道数: {channels}（需在 1..=8 之间）");
    }
    if !(8_000..=192_000).contains(&sample_rate) {
        bail!("不支持的 WASAPI 采样率: {sample_rate}");
    }
    let expected_block_align = channels as usize * (bits_per_sample as usize / 8);
    if expected_block_align != block_align as usize {
        bail!(
            "WASAPI block_align 不匹配: 期望 {} 字节，实际 {}",
            expected_block_align,
            block_align
        );
    }
    Ok(AudioStreamFormat {
        sample_rate,
        channels,
        bits_per_sample,
        block_align,
        is_float,
    })
}

unsafe fn parse_mix_format(ptr: *const WAVEFORMATEX) -> Result<AudioStreamFormat> {
    if ptr.is_null() {
        bail!("WASAPI 返回了空的混音格式指针");
    }
    let base = unsafe { std::ptr::read_unaligned(ptr) };
    let tag = base.wFormatTag;
    let channels = base.nChannels;
    let sample_rate = base.nSamplesPerSec;
    let block_align = base.nBlockAlign;
    let bits_per_sample = base.wBitsPerSample;
    let cb_size = base.cbSize;
    let subformat = if tag == WAVE_FORMAT_EXTENSIBLE_TAG {
        if cb_size < WAVE_FORMAT_EXTENSIBLE_MIN_CB_SIZE {
            bail!("WAVE_FORMAT_EXTENSIBLE 的 cbSize 过小: {cb_size}");
        }
        let ext = unsafe { std::ptr::read_unaligned(ptr as *const WAVEFORMATEXTENSIBLE) };
        Some(ext.SubFormat)
    } else {
        None
    };
    parse_wave_format(
        tag,
        channels,
        sample_rate,
        block_align,
        bits_per_sample,
        subformat,
    )
}

unsafe fn init_loopback() -> Result<(AudioStreamFormat, IAudioClient, IAudioCaptureClient)> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_ALL) }
            .context("创建 WASAPI 音频设备枚举器失败")?;
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .context("未找到默认音频输出端点（WASAPI loopback 不可用）")?;
    let client: IAudioClient =
        unsafe { device.Activate(CLSCTX_ALL, None) }.context("激活默认音频输出端点失败")?;
    let mix_ptr = unsafe { client.GetMixFormat() }.context("读取 WASAPI 系统混音格式失败")?;
    let init_result = (|| -> Result<(AudioStreamFormat, IAudioCaptureClient)> {
        let format = unsafe { parse_mix_format(mix_ptr) }?;
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                LOOPBACK_BUFFER_DURATION_100NS,
                0,
                mix_ptr,
                None,
            )
        }
        .context("初始化 WASAPI loopback 共享流失败")?;
        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.context("获取 WASAPI 音频采集客户端失败")?;
        unsafe { client.Start() }.context("启动 WASAPI loopback 采集失败")?;
        Ok((format, capture))
    })();
    unsafe { CoTaskMemFree(Some(mix_ptr as *const c_void)) };
    let (format, capture) = init_result?;
    Ok((format, client, capture))
}

fn capture_loop(
    chunk_tx: mpsc::Sender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    format: AudioStreamFormat,
) {
    let frame_bytes = format.bytes_per_frame();
    // 单次数据块上限设为 1 秒，防止异常驱动返回超大长度导致内存膨胀。
    let max_chunk_bytes = frame_bytes.saturating_mul(format.sample_rate as usize);
    let mut dropped_chunks: u64 = 0;
    'outer: while !stop.load(Ordering::Acquire) {
        let mut saw_packet = false;
        loop {
            let packet_frames = match unsafe { capture.GetNextPacketSize() } {
                Ok(frames) => frames,
                Err(err) => {
                    tracing::warn!(%err, "读取 WASAPI 音频包长度失败，停止采集");
                    break 'outer;
                }
            };
            if packet_frames == 0 {
                break;
            }
            saw_packet = true;
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            if let Err(err) =
                unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }
            {
                tracing::warn!(%err, "获取 WASAPI 音频采集缓冲区失败，停止采集");
                break 'outer;
            }
            let byte_len = (frames as usize).saturating_mul(frame_bytes);
            let silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
            let payload = if byte_len == 0 || byte_len > max_chunk_bytes {
                if byte_len > max_chunk_bytes {
                    tracing::warn!(byte_len, max_chunk_bytes, "WASAPI 音频分块过大，已丢弃");
                }
                Vec::new()
            } else if silent || data.is_null() {
                vec![0u8; byte_len]
            } else {
                unsafe { std::slice::from_raw_parts(data, byte_len).to_vec() }
            };
            if let Err(err) = unsafe { capture.ReleaseBuffer(frames) } {
                tracing::warn!(%err, "释放 WASAPI 采集缓冲区失败，停止采集");
                break 'outer;
            }
            if payload.is_empty() {
                continue;
            }
            match chunk_tx.try_send(payload) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    dropped_chunks += 1;
                    if dropped_chunks == 1 || dropped_chunks.is_multiple_of(100) {
                        tracing::warn!(
                            dropped_chunks,
                            "音频采集缓冲已满（编码/网络较慢），丢弃分块"
                        );
                    }
                }
                Err(mpsc::error::TrySendError::Closed(_)) => break 'outer,
            }
        }
        if !saw_packet {
            std::thread::sleep(CAPTURE_POLL_INTERVAL);
        }
    }
    if let Err(err) = unsafe { client.Stop() } {
        tracing::debug!(%err, "停止 WASAPI loopback 流失败");
    }
}

/// 已启动的 WASAPI loopback 系统声音采集会话。
///
/// 采集线程在后台持续把系统播放混音（PCM 原始字节）推入内部有界通道，调用方通过
/// [`recv_chunk`](Self::recv_chunk) 获取后交给 `mz_core::audio` 转换与 Opus 编码。
pub struct WindowsAudioLoopback {
    format: AudioStreamFormat,
    chunk_rx: mpsc::Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl WindowsAudioLoopback {
    /// 启动默认播放设备（`eRender` / `eConsole`）的 WASAPI 共享模式 loopback 采集。
    ///
    /// 无默认音频输出端点、格式不支持或初始化失败时返回带明确上下文的错误。
    pub fn start() -> Result<Self> {
        let (init_tx, init_rx) =
            std::sync::mpsc::channel::<std::result::Result<AudioStreamFormat, String>>();
        let (chunk_tx, chunk_rx) = mpsc::channel(CHUNK_CHANNEL_CAPACITY);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let join = std::thread::Builder::new()
            .name("mz-wasapi-loopback".to_string())
            .spawn(move || {
                let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                if com_hr.is_err() {
                    let _ = init_tx.send(Err(format!("初始化 COM(MTA) 失败: 0x{:08X}", com_hr.0)));
                    return;
                }
                match unsafe { init_loopback() } {
                    Ok((format, client, capture)) => {
                        if init_tx.send(Ok(format)).is_err() {
                            let _ = unsafe { client.Stop() };
                        } else {
                            capture_loop(chunk_tx, thread_stop, client, capture, format);
                        }
                    }
                    Err(err) => {
                        let _ = init_tx.send(Err(format!("{err:#}")));
                    }
                }
                unsafe { CoUninitialize() };
            })
            .context("创建 WASAPI 采集线程失败")?;
        let format = match init_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(format)) => format,
            Ok(Err(err)) => {
                let _ = join.join();
                bail!("启动 WASAPI loopback 失败: {err}");
            }
            Err(_) => {
                stop.store(true, Ordering::Release);
                let _ = join.join();
                bail!("等待 WASAPI loopback 初始化超时");
            }
        };
        Ok(Self {
            format,
            chunk_rx,
            stop,
            join: Some(join),
        })
    }

    /// 采集到的系统混音格式。
    pub fn format(&self) -> AudioStreamFormat {
        self.format
    }

    /// 等待下一段原始 PCM 字节（通道关闭说明采集线程已停止）。
    pub async fn recv_chunk(&mut self) -> Option<Vec<u8>> {
        self.chunk_rx.recv().await
    }
}

impl Drop for WindowsAudioLoopback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pcm16_and_float32_wave_formats() {
        let pcm = parse_wave_format(1, 2, 44_100, 4, 16, None).unwrap();
        assert_eq!(
            pcm,
            AudioStreamFormat {
                sample_rate: 44_100,
                channels: 2,
                bits_per_sample: 16,
                block_align: 4,
                is_float: false,
            }
        );
        assert_eq!(pcm.sample_format(), PcmSampleFormat::I16Le);
        let converter = pcm.to_pcm_converter().unwrap();
        assert_eq!(converter.source_rate(), 44_100);
        assert_eq!(converter.source_channels(), 2);
        assert_eq!(converter.sample_format(), PcmSampleFormat::I16Le);

        let float = parse_wave_format(3, 2, 48_000, 8, 32, None).unwrap();
        assert!(float.is_float);
        assert_eq!(float.sample_format(), PcmSampleFormat::F32Le);
        assert_eq!(float.bytes_per_frame(), 8);
    }

    #[test]
    fn parses_extensible_subformats() {
        let float_ext =
            parse_wave_format(0xFFFE, 2, 48_000, 8, 32, Some(SUBFORMAT_IEEE_FLOAT)).unwrap();
        assert!(float_ext.is_float);
        assert_eq!(float_ext.sample_format(), PcmSampleFormat::F32Le);

        let pcm_ext = parse_wave_format(0xFFFE, 2, 48_000, 4, 16, Some(SUBFORMAT_PCM)).unwrap();
        assert!(!pcm_ext.is_float);
        assert_eq!(pcm_ext.sample_format(), PcmSampleFormat::I16Le);
    }

    #[test]
    fn rejects_unsupported_or_malformed_wave_formats() {
        assert!(
            parse_wave_format(0xFFFE, 2, 48_000, 8, 32, None).is_err(),
            "extensible 缺少子格式应失败"
        );
        assert!(
            parse_wave_format(0x0040, 2, 48_000, 4, 16, None).is_err(),
            "不支持格式标签应失败"
        );
        assert!(
            parse_wave_format(1, 2, 48_000, 6, 24, None).is_err(),
            "24 位 PCM 暂不支持"
        );
        assert!(
            parse_wave_format(3, 2, 48_000, 16, 64, None).is_err(),
            "64 位浮点暂不支持"
        );
        assert!(
            parse_wave_format(1, 2, 48_000, 8, 16, None).is_err(),
            "block_align 不匹配应失败"
        );
        assert!(
            parse_wave_format(1, 0, 48_000, 2, 16, None).is_err(),
            "0 声道应失败"
        );
        assert!(
            parse_wave_format(1, 2, 1_000, 4, 16, None).is_err(),
            "非法采样率应失败"
        );
    }

    #[test]
    fn loopback_start_returns_format_or_clear_device_error() {
        match WindowsAudioLoopback::start() {
            Ok(loopback) => {
                let format = loopback.format();
                println!("WASAPI loopback 已启动: {format:?}");
                assert!(format.sample_rate >= 8_000);
                assert!((1..=8).contains(&format.channels));
                assert_eq!(
                    format.block_align as usize,
                    format.channels as usize * (format.bits_per_sample as usize / 8)
                );
                assert!(format.to_pcm_converter().is_ok());
            }
            Err(err) => {
                let message = format!("{err:#}");
                println!("WASAPI loopback 启动失败（可能无音频端点）: {message}");
                assert!(
                    message.contains("WASAPI")
                        || message.contains("音频")
                        || message.contains("端点"),
                    "错误信息应明确指出音频采集/端点问题: {message}"
                );
            }
        }
    }
}
