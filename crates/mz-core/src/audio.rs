//! 音频传输辅助（T3.7）：系统播放 PCM 转 48 kHz 双声道 20ms 帧，以及纯 Rust Opus 编解码。
//!
//! WebRTC 音频轨固定协商 `audio/opus`（48 kHz、双声道、20ms 帧）。Windows 被控端通过
//! WASAPI loopback 采集系统混音输出后交给 [`AudioPcmConverter`] 转成 1920 个 i16 的
//! 立体声帧，再由 [`OpusAudioEncoder`] 编码为 Opus 包经 RTP 发送；主控端可用
//! [`OpusAudioDecoder`] 将收到的 Opus 包解码回 PCM 播放。

use anyhow::{anyhow, bail, Result};
use opus_pure::{Application, OpusDecoder, OpusEncoder, MAX_PACKET_BYTES};

/// Opus 编码采样率。
pub const OPUS_SAMPLE_RATE: u32 = 48_000;
/// Opus 声道数（立体声）。
pub const OPUS_CHANNELS: usize = 2;
/// Opus 帧时长（毫秒）。
pub const OPUS_FRAME_MS: u32 = 20;
/// 每帧每声道样本数（48 kHz × 20ms）。
pub const OPUS_FRAME_SAMPLES: usize = 960;
/// 每帧交织立体声 i16 样本总数（960 × 2）。
pub const OPUS_FRAME_PCM_SAMPLES: usize = OPUS_FRAME_SAMPLES * OPUS_CHANNELS;
/// 默认音频目标码率（bps）。
pub const DEFAULT_AUDIO_BITRATE_BPS: u32 = 96_000;
/// 允许的音频码率下限（bps）。
pub const MIN_AUDIO_BITRATE_BPS: u32 = 16_000;
/// 允许的音频码率上限（bps）。
pub const MAX_AUDIO_BITRATE_BPS: u32 = 128_000;

const MIN_SOURCE_SAMPLE_RATE: u32 = 8_000;
const MAX_SOURCE_SAMPLE_RATE: u32 = 192_000;
const MAX_SOURCE_CHANNELS: u16 = 8;

/// 输入 PCM 采样格式（均为小端字节序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmSampleFormat {
    /// 32 位浮点 PCM（`WAVE_FORMAT_IEEE_FLOAT` / `WAVE_FORMAT_EXTENSIBLE` float）。
    F32Le,
    /// 16 位有符号整数 PCM（`WAVE_FORMAT_PCM`）。
    I16Le,
}

impl PcmSampleFormat {
    /// 每个采样点的字节数。
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::F32Le => 4,
            Self::I16Le => 2,
        }
    }
}

fn f32_to_i16(sample: f32) -> i16 {
    let clamped = if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (clamped * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

/// 将任意采样率/声道的 PCM 流转换为 48 kHz 立体声、每帧 960 样本（20ms）的 i16 PCM。
///
/// 支持 1–8 声道：单声道复制到左右声道；双声道直通；多声道按奇偶声道分别取平均
/// 降混为左右声道（例如 4 声道 `FL/FR/BL/BR` → 左 `(FL+BL)/2`、右 `(FR+BR)/2`）。
/// 输入被任意切分（半样本、跨帧字节）时会保留余量；非 48 kHz 输入使用流式线性插值
/// 重采样（存在 1 个源样本的插值前瞻延迟，连续流不受影响）。
#[derive(Debug)]
pub struct AudioPcmConverter {
    source_rate: u32,
    channels: u16,
    format: PcmSampleFormat,
    pending_bytes: Vec<u8>,
    resample_src: Vec<[f32; 2]>,
    next_pos: f64,
    ratio: f64,
    pending_pcm: Vec<i16>,
}

impl AudioPcmConverter {
    /// 根据采集格式创建转换器；采样率需在 8–192 kHz、声道数 1–8。
    pub fn new(sample_rate: u32, channels: u16, format: PcmSampleFormat) -> Result<Self> {
        if !(MIN_SOURCE_SAMPLE_RATE..=MAX_SOURCE_SAMPLE_RATE).contains(&sample_rate) {
            bail!("不支持的音频采样率: {sample_rate}（需在 8000..=192000 之间）");
        }
        if channels == 0 || channels > MAX_SOURCE_CHANNELS {
            bail!("不支持的音频声道数: {channels}（需在 1..=8 之间）");
        }
        Ok(Self {
            source_rate: sample_rate,
            channels,
            format,
            pending_bytes: Vec::new(),
            resample_src: Vec::new(),
            next_pos: 0.0,
            ratio: sample_rate as f64 / OPUS_SAMPLE_RATE as f64,
            pending_pcm: Vec::new(),
        })
    }

    /// 输入源采样率。
    pub fn source_rate(&self) -> u32 {
        self.source_rate
    }

    /// 输入源声道数。
    pub fn source_channels(&self) -> u16 {
        self.channels
    }

    /// 输入采样格式。
    pub fn sample_format(&self) -> PcmSampleFormat {
        self.format
    }

    /// 当前缓存、尚未凑满一个 20ms 帧的立体声 i16 样本数（含左右声道）。
    pub fn pending_pcm_samples(&self) -> usize {
        self.pending_pcm.len()
    }

    /// 追加一段原始 PCM 字节，返回本次凑满的所有 20ms 立体声帧（每帧 1920 个 i16）。
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<i16>> {
        if bytes.is_empty() {
            return Vec::new();
        }
        self.pending_bytes.extend_from_slice(bytes);
        let frame_bytes = self.channels as usize * self.format.bytes_per_sample();
        let complete_frames = self.pending_bytes.len() / frame_bytes;
        if complete_frames > 0 {
            let consumed = complete_frames * frame_bytes;
            let direct_48k = self.source_rate == OPUS_SAMPLE_RATE;
            for frame in self.pending_bytes[..consumed].chunks_exact(frame_bytes) {
                let stereo = self.decode_stereo_frame(frame);
                if direct_48k {
                    self.pending_pcm.push(f32_to_i16(stereo[0]));
                    self.pending_pcm.push(f32_to_i16(stereo[1]));
                } else {
                    self.resample_src.push(stereo);
                }
            }
            self.pending_bytes.drain(..consumed);
        }
        if self.source_rate != OPUS_SAMPLE_RATE {
            self.resample_available();
        }
        let mut frames = Vec::new();
        while self.pending_pcm.len() >= OPUS_FRAME_PCM_SAMPLES {
            let frame: Vec<i16> = self.pending_pcm.drain(..OPUS_FRAME_PCM_SAMPLES).collect();
            frames.push(frame);
        }
        frames
    }

    fn decode_stereo_frame(&self, frame: &[u8]) -> [f32; 2] {
        let mut samples = [0.0f32; MAX_SOURCE_CHANNELS as usize];
        let bps = self.format.bytes_per_sample();
        for (index, sample) in samples.iter_mut().take(self.channels as usize).enumerate() {
            let chunk = &frame[index * bps..(index + 1) * bps];
            let value = match self.format {
                PcmSampleFormat::F32Le => {
                    f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
                }
                PcmSampleFormat::I16Le => i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0,
            };
            *sample = if value.is_finite() {
                value.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        match self.channels {
            1 => [samples[0], samples[0]],
            2 => [samples[0], samples[1]],
            count => {
                let count = count as usize;
                let mut left = 0.0f32;
                let mut right = 0.0f32;
                let mut left_count = 0usize;
                let mut right_count = 0usize;
                for (index, sample) in samples.iter().take(count).enumerate() {
                    if index % 2 == 0 {
                        left += *sample;
                        left_count += 1;
                    } else {
                        right += *sample;
                        right_count += 1;
                    }
                }
                [
                    left / left_count.max(1) as f32,
                    right / right_count.max(1) as f32,
                ]
            }
        }
    }

    fn resample_available(&mut self) {
        while self.resample_src.len() >= 2 {
            let index = self.next_pos.floor() as usize;
            if index + 1 >= self.resample_src.len() {
                break;
            }
            let frac = (self.next_pos - index as f64) as f32;
            let a = self.resample_src[index];
            let b = self.resample_src[index + 1];
            let left = a[0] + (b[0] - a[0]) * frac;
            let right = a[1] + (b[1] - a[1]) * frac;
            self.pending_pcm.push(f32_to_i16(left));
            self.pending_pcm.push(f32_to_i16(right));
            self.next_pos += self.ratio;
        }
        let drop = (self.next_pos.floor() as usize).min(self.resample_src.len());
        if drop > 0 {
            self.resample_src.drain(..drop);
            self.next_pos -= drop as f64;
        }
    }
}

/// Opus 音频编码器：48 kHz 双声道、固定 20ms 帧（960 样本/声道）。
pub struct OpusAudioEncoder {
    inner: OpusEncoder,
    bitrate_bps: u32,
}

impl OpusAudioEncoder {
    /// 创建编码器；`bitrate_bps` 会限制在 16–128 kbps 之间。
    pub fn new(bitrate_bps: u32) -> Result<Self> {
        let bitrate_bps = bitrate_bps.clamp(MIN_AUDIO_BITRATE_BPS, MAX_AUDIO_BITRATE_BPS);
        let mut inner =
            OpusEncoder::new(OPUS_SAMPLE_RATE as i32, OPUS_CHANNELS, Application::Audio)
                .map_err(|err| anyhow!("创建 Opus 编码器失败: {err}"))?;
        inner.bitrate_bps = bitrate_bps as i32;
        // 屏幕音频包含音乐与系统提示音，使用中等复杂度平衡编码质量与 CPU 占用。
        inner.complexity = 5;
        Ok(Self { inner, bitrate_bps })
    }

    /// 实际生效的目标码率（bps）。
    pub fn bitrate_bps(&self) -> u32 {
        self.bitrate_bps
    }

    /// 编码一帧 20ms 立体声 PCM（必须恰好 1920 个 i16），返回 Opus 包。
    pub fn encode_frame(&mut self, pcm: &[i16]) -> Result<Vec<u8>> {
        if pcm.len() != OPUS_FRAME_PCM_SAMPLES {
            bail!(
                "Opus 编码需要 {} 个 i16 样本，实际 {}",
                OPUS_FRAME_PCM_SAMPLES,
                pcm.len()
            );
        }
        let mut output = vec![0u8; MAX_PACKET_BYTES];
        let len = self
            .inner
            .encode_s16(pcm, OPUS_FRAME_SAMPLES, &mut output)
            .map_err(|err| anyhow!("Opus 编码失败: {err}"))?;
        if len == 0 {
            bail!("Opus 编码器返回空包");
        }
        output.truncate(len);
        Ok(output)
    }
}

/// Opus 音频解码器：48 kHz 双声道，输出 20ms 立体声 i16 PCM。
pub struct OpusAudioDecoder {
    inner: OpusDecoder,
}

impl OpusAudioDecoder {
    pub fn new() -> Result<Self> {
        let inner = OpusDecoder::new(OPUS_SAMPLE_RATE as i32, OPUS_CHANNELS)
            .map_err(|err| anyhow!("创建 Opus 解码器失败: {err}"))?;
        Ok(Self { inner })
    }

    /// 解码一个 Opus 包，返回交织立体声 i16 PCM（标准 20ms 包为 1920 个样本）。
    pub fn decode_frame(&mut self, packet: &[u8]) -> Result<Vec<i16>> {
        if packet.is_empty() {
            bail!("Opus 包为空");
        }
        if packet.len() > MAX_PACKET_BYTES {
            bail!("Opus 包过大: {} 字节", packet.len());
        }
        let mut pcm = vec![0i16; OPUS_FRAME_PCM_SAMPLES];
        let samples = self
            .inner
            .decode_s16(packet, OPUS_FRAME_SAMPLES, &mut pcm)
            .map_err(|err| anyhow!("Opus 解码失败: {err}"))?;
        if samples == 0 {
            bail!("Opus 解码得到 0 个样本");
        }
        pcm.truncate((samples * OPUS_CHANNELS).min(OPUS_FRAME_PCM_SAMPLES));
        Ok(pcm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_stereo_f32(frames: usize, sample_rate: u32, freq: f32, amplitude: f32) -> Vec<u8> {
        let mut out = Vec::with_capacity(frames * 2 * 4);
        for i in 0..frames {
            let t = i as f32 / sample_rate as f32;
            let left = (t * freq * std::f32::consts::TAU).sin() * amplitude;
            let right = left * 0.5;
            out.extend_from_slice(&left.to_le_bytes());
            out.extend_from_slice(&right.to_le_bytes());
        }
        out
    }

    fn sine_stereo_i16(frames: usize, sample_rate: u32, freq: f32, amplitude: f32) -> Vec<i16> {
        let bytes = sine_stereo_f32(frames, sample_rate, freq, amplitude);
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32_to_i16(f32::from_le_bytes(*chunk)))
            .collect()
    }

    fn peak(pcm: &[i16]) -> i32 {
        pcm.iter().map(|&s| (s as i32).abs()).max().unwrap_or(0)
    }

    #[test]
    fn converts_48k_stereo_f32_with_split_bytes() {
        let mut converter = AudioPcmConverter::new(48_000, 2, PcmSampleFormat::F32Le).unwrap();
        let bytes = sine_stereo_f32(OPUS_FRAME_SAMPLES, 48_000, 440.0, 0.5);
        assert_eq!(bytes.len(), OPUS_FRAME_SAMPLES * 2 * 4);
        let mut frames = Vec::new();
        for chunk in bytes.chunks(333) {
            frames.extend(converter.push(chunk));
        }
        assert_eq!(frames.len(), 1, "7680 字节应恰好形成 1 个 20ms 帧");
        let frame = &frames[0];
        assert_eq!(frame.len(), OPUS_FRAME_PCM_SAMPLES);
        assert!(peak(frame) > 10_000, "正弦波应保留明显幅值");
        assert!(peak(frame) <= 16_400, "0.5 幅度不超过满幅一半");
        // 右声道为左声道一半，验证立体声未错位。
        for pair in frame.as_chunks::<2>().0 {
            assert!((pair[0] as i32 - pair[1] as i32 * 2).abs() <= 2);
        }
        assert_eq!(converter.pending_pcm_samples(), 0);
    }

    #[test]
    fn upmixes_mono_i16_to_stereo() {
        let mut converter = AudioPcmConverter::new(48_000, 1, PcmSampleFormat::I16Le).unwrap();
        let mono: Vec<i16> = (0..OPUS_FRAME_SAMPLES)
            .map(|i| {
                (((i as f32) / OPUS_FRAME_SAMPLES as f32 * std::f32::consts::TAU * 3.0).sin()
                    * 8000.0) as i16
            })
            .collect();
        let mut bytes = Vec::new();
        for sample in &mono {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let first = converter.push(&bytes[..960]);
        assert!(first.is_empty(), "10ms 不足以形成 20ms 帧");
        assert_eq!(converter.pending_pcm_samples(), 480 * 2);
        let second = converter.push(&bytes[960..]);
        assert_eq!(second.len(), 1);
        let frame = &second[0];
        assert_eq!(frame.len(), OPUS_FRAME_PCM_SAMPLES);
        for (index, pair) in frame.as_chunks::<2>().0.iter().enumerate() {
            assert_eq!(pair[0], pair[1], "单声道应复制到左右声道");
            assert_eq!(pair[0], mono[index]);
        }
    }

    #[test]
    fn downmixes_multichannel_by_even_and_odd_channels() {
        let mut converter = AudioPcmConverter::new(48_000, 4, PcmSampleFormat::I16Le).unwrap();
        let mut bytes = Vec::new();
        for _ in 0..OPUS_FRAME_SAMPLES {
            for value in [1000i16, -1000, 3000, -3000] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        let frames = converter.push(&bytes);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0][0], 2000, "左声道取 FL 与 BL 平均");
        assert_eq!(frames[0][1], -2000, "右声道取 FR 与 BR 平均");
    }

    #[test]
    fn resamples_44k1_to_48k_across_chunks() {
        let mut converter = AudioPcmConverter::new(44_100, 2, PcmSampleFormat::F32Le).unwrap();
        let first = sine_stereo_f32(4410, 44_100, 440.0, 0.5);
        let frames = converter.push(&first);
        assert_eq!(frames.len(), 4, "100ms 44.1kHz 应先产出 4 个完整 20ms 帧");
        assert_eq!(converter.pending_pcm_samples(), 1918);
        let extra = sine_stereo_f32(10, 44_100, 440.0, 0.5);
        let more = converter.push(&extra);
        assert_eq!(more.len(), 1, "补少量样本后应凑满第 5 帧");
        assert_eq!(converter.pending_pcm_samples(), 20);
        for frame in frames.iter().chain(more.iter()) {
            assert_eq!(frame.len(), OPUS_FRAME_PCM_SAMPLES);
            assert!(peak(frame) > 8000);
        }
    }

    #[test]
    fn rejects_invalid_converter_configuration() {
        assert!(
            AudioPcmConverter::new(0, 2, PcmSampleFormat::F32Le).is_err(),
            "采样率 0 应被拒绝"
        );
        assert!(
            AudioPcmConverter::new(48_000, 0, PcmSampleFormat::F32Le).is_err(),
            "0 声道应被拒绝"
        );
        assert!(
            AudioPcmConverter::new(48_000, 9, PcmSampleFormat::I16Le).is_err(),
            "超过 8 声道应被拒绝"
        );
        assert!(AudioPcmConverter::new(192_000, 2, PcmSampleFormat::I16Le).is_ok());
    }

    #[test]
    fn opus_roundtrip_keeps_sine_audible() {
        let mut encoder = OpusAudioEncoder::new(DEFAULT_AUDIO_BITRATE_BPS).unwrap();
        assert_eq!(encoder.bitrate_bps(), DEFAULT_AUDIO_BITRATE_BPS);
        let pcm = sine_stereo_i16(OPUS_FRAME_SAMPLES, 48_000, 440.0, 0.4);
        let packet = encoder.encode_frame(&pcm).expect("Opus 编码失败");
        assert!(!packet.is_empty());
        assert!(
            packet.len() < 960,
            "96kbps 下 20ms 包应远小于 960 字节，实际 {}",
            packet.len()
        );
        assert!(packet.len() <= MAX_PACKET_BYTES);

        let mut decoder = OpusAudioDecoder::new().unwrap();
        let decoded = decoder.decode_frame(&packet).expect("Opus 解码失败");
        assert_eq!(decoded.len(), OPUS_FRAME_PCM_SAMPLES);
        assert!(peak(&decoded) > 3000, "解码结果不应为静音");
        // 编码器有少量算法延迟，能量应仍然可观。
        let rms = (decoded
            .iter()
            .map(|&s| (s as f64) * (s as f64))
            .sum::<f64>()
            / decoded.len() as f64)
            .sqrt();
        assert!(rms > 1500.0, "解码 RMS 过低: {rms}");
    }

    #[test]
    fn opus_clamps_bitrate_and_rejects_bad_frames() {
        let low = OpusAudioEncoder::new(1_000).unwrap();
        assert_eq!(low.bitrate_bps(), MIN_AUDIO_BITRATE_BPS);
        let high = OpusAudioEncoder::new(999_999).unwrap();
        assert_eq!(high.bitrate_bps(), MAX_AUDIO_BITRATE_BPS);

        let mut encoder = OpusAudioEncoder::new(DEFAULT_AUDIO_BITRATE_BPS).unwrap();
        assert!(encoder.encode_frame(&[0i16; 100]).is_err());
        let mut decoder = OpusAudioDecoder::new().unwrap();
        assert!(decoder.decode_frame(&[]).is_err());
        assert!(decoder
            .decode_frame(&vec![0u8; MAX_PACKET_BYTES + 1])
            .is_err());
    }

    #[test]
    fn opus_encodes_silence_to_small_packet() {
        let mut encoder = OpusAudioEncoder::new(DEFAULT_AUDIO_BITRATE_BPS).unwrap();
        let packet = encoder
            .encode_frame(&vec![0i16; OPUS_FRAME_PCM_SAMPLES])
            .unwrap();
        assert!(!packet.is_empty());
        let mut decoder = OpusAudioDecoder::new().unwrap();
        let decoded = decoder.decode_frame(&packet).unwrap();
        assert_eq!(decoded.len(), OPUS_FRAME_PCM_SAMPLES);
        assert!(peak(&decoded) < 500, "静音帧解码不应产生明显噪声");
    }
}
