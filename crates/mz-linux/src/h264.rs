//! Linux 端 H.264 编码/解码（基于 BSD-2-Clause 的 Cisco OpenH264）。
//!
//! 编码用于被控端 WebRTC 视频轨；解码用于主控端验证/调试窗口显示远端 H.264 画面。

use crate::h264_vaapi::VaapiH264Encoder;
use anyhow::{anyhow, bail, Result};
use mz_core::image::RgbImage;
use openh264::decoder::Decoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, Profile,
    RateControlMode, UsageType,
};
use openh264::formats::{RgbSliceU8, YUVBuffer, YUVSource};
use openh264::OpenH264API;

/// 目标码率下限/上限（bps），与 Windows 端保持同一自适应范围。
pub const MIN_BITRATE_BPS: u32 = 200_000;
pub const MAX_BITRATE_BPS: u32 = 8_000_000;

/// 把画面裁剪到 16 像素对齐尺寸（H.264 宏块对齐要求）。
pub fn crop_to_multiple_of_16(image: &RgbImage) -> Result<RgbImage> {
    let width = (image.width / 16) * 16;
    let height = (image.height / 16) * 16;
    if width == 0 || height == 0 {
        bail!(
            "帧尺寸过小，无法对齐到 16 像素: {}x{}",
            image.width,
            image.height
        );
    }
    if width == image.width && height == image.height {
        return Ok(image.clone());
    }
    let src_stride = image.width as usize * 3;
    let dst_stride = width as usize * 3;
    let mut data = Vec::with_capacity(dst_stride * height as usize);
    for y in 0..height as usize {
        let start = y * src_stride;
        data.extend_from_slice(&image.data[start..start + dst_stride]);
    }
    RgbImage::new(width, height, data)
}

/// 按 `max_width` 计算与 [`crop_to_multiple_of_16`] 一致的目标编码尺寸。
pub fn video_dimensions(screen_width: u16, screen_height: u16, max_width: u16) -> (u16, u16) {
    let sw = screen_width as u32;
    let sh = screen_height as u32;
    let dw = if max_width == 0 || sw <= max_width as u32 {
        sw
    } else {
        max_width as u32
    };
    let dh = ((sh * dw + sw / 2) / sw).max(1);
    (
        ((dw / 16) * 16).max(16) as u16,
        ((dh / 16) * 16).max(16) as u16,
    )
}

/// Linux 被控端 H.264 编码器（OpenH264，Baseline + ScreenContentRealTime + CBR）。
///
/// 支持运行中动态调整目标码率（`ENCODER_OPTION_BITRATE`），不重建编码器。
pub struct LinuxH264Encoder {
    encoder: Encoder,
    width: u16,
    height: u16,
    fps: u32,
    bitrate: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LinuxEncoderKind {
    #[default]
    OpenH264,
    Vaapi,
}

impl LinuxEncoderKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "openh264" | "sw" | "software" => Some(Self::OpenH264),
            "vaapi" | "hw" | "hardware" => Some(Self::Vaapi),
            _ => None,
        }
    }
}

pub enum LinuxVideoEncoder {
    OpenH264(Box<LinuxH264Encoder>),
    Vaapi(VaapiH264Encoder),
}

impl LinuxVideoEncoder {
    pub fn new(
        kind: LinuxEncoderKind,
        width: u16,
        height: u16,
        fps: u32,
        bitrate: u32,
    ) -> Result<Self> {
        match kind {
            LinuxEncoderKind::OpenH264 => Ok(Self::OpenH264(Box::new(LinuxH264Encoder::new(
                width, height, fps, bitrate,
            )?))),
            LinuxEncoderKind::Vaapi => Ok(Self::Vaapi(VaapiH264Encoder::new(
                width, height, fps, bitrate,
            )?)),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::OpenH264(_) => "OpenH264",
            Self::Vaapi(_) => "VA-API",
        }
    }

    pub fn dimensions(&self) -> (u16, u16) {
        match self {
            Self::OpenH264(encoder) => encoder.dimensions(),
            Self::Vaapi(encoder) => encoder.dimensions(),
        }
    }

    pub fn fps(&self) -> u32 {
        match self {
            Self::OpenH264(encoder) => encoder.fps(),
            Self::Vaapi(encoder) => encoder.fps(),
        }
    }

    pub fn bitrate(&self) -> u32 {
        match self {
            Self::OpenH264(encoder) => encoder.bitrate(),
            Self::Vaapi(encoder) => encoder.bitrate(),
        }
    }

    pub fn request_key_frame(&mut self) {
        match self {
            Self::OpenH264(encoder) => encoder.request_key_frame(),
            Self::Vaapi(encoder) => encoder.request_key_frame(),
        }
    }

    pub fn set_bitrate(&mut self, bitrate: u32) -> u32 {
        match self {
            Self::OpenH264(encoder) => encoder.set_bitrate(bitrate),
            Self::Vaapi(encoder) => encoder.set_bitrate(bitrate),
        }
    }

    pub fn encode(&mut self, image: &RgbImage) -> Result<Vec<u8>> {
        match self {
            Self::OpenH264(encoder) => encoder.encode(image),
            Self::Vaapi(encoder) => encoder.encode(image),
        }
    }
}

impl LinuxH264Encoder {
    /// 创建固定尺寸编码器；`width`/`height` 需为 16 的倍数（I420 4:2:0 要求偶数）。
    pub fn new(width: u16, height: u16, fps: u32, bitrate: u32) -> Result<Self> {
        if width == 0 || height == 0 || !width.is_multiple_of(16) || !height.is_multiple_of(16) {
            bail!("H.264 编码尺寸需为 16 的正整数倍: {width}x{height}");
        }
        let fps = fps.clamp(1, 60);
        let bitrate = bitrate.clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS);
        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(FrameRate::from_hz(fps as f32))
            .profile(Profile::Baseline)
            .complexity(Complexity::Low)
            .intra_frame_period(IntraFramePeriod::from_num_frames((fps * 2).min(600)))
            .skip_frames(true)
            .num_threads(0);
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config)
            .map_err(|err| anyhow!("初始化 OpenH264 编码器失败: {err:?}"))?;
        Ok(Self {
            encoder,
            width,
            height,
            fps,
            bitrate,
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

    /// 请求下一帧输出 IDR 关键帧（响应主控端 RTCP PLI/FIR）。
    pub fn request_key_frame(&mut self) {
        self.encoder.force_intra_frame();
    }

    /// 在线更新目标码率（bps），返回钳制后的实际值。
    pub fn set_bitrate(&mut self, bitrate: u32) -> u32 {
        let clamped = bitrate.clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS);
        if clamped == self.bitrate {
            return clamped;
        }
        let mut info = openh264_sys2::SBitrateInfo {
            iLayer: openh264_sys2::SPATIAL_LAYER_ALL,
            iBitrate: clamped as i32,
        };
        // SAFETY: 仅在编码器初始化后设置码率选项，参数类型与 OpenH264 C API 一致。
        let result = unsafe {
            self.encoder.raw_api().set_option(
                openh264_sys2::ENCODER_OPTION_BITRATE,
                (&mut info as *mut openh264_sys2::SBitrateInfo).cast(),
            )
        };
        if result == 0 {
            tracing::info!(
                previous_bitrate = self.bitrate,
                bitrate = clamped,
                "OpenH264 目标码率已动态更新"
            );
            self.bitrate = clamped;
        } else {
            tracing::warn!(
                bitrate = clamped,
                code = result,
                "OpenH264 动态更新码率失败"
            );
        }
        clamped
    }

    /// 将 RGB24 画面编码为 Annex-B H.264 码流；码控跳帧时返回空 `Vec`。
    pub fn encode(&mut self, image: &RgbImage) -> Result<Vec<u8>> {
        if image.width != self.width || image.height != self.height {
            bail!(
                "输入帧尺寸 {}x{} 与编码器 {}x{} 不一致",
                image.width,
                image.height,
                self.width,
                self.height
            );
        }
        let rgb = RgbSliceU8::new(&image.data, (self.width as usize, self.height as usize));
        let yuv = YUVBuffer::from_rgb8_source(rgb);
        let stream = self
            .encoder
            .encode(&yuv)
            .map_err(|err| anyhow!("OpenH264 编码失败: {err:?}"))?;
        if stream.frame_type() == FrameType::Skip {
            return Ok(Vec::new());
        }
        Ok(stream.to_vec())
    }
}

/// Linux 主控端 H.264 解码器（Annex-B 完整访问单元 → RGB24）。
pub struct LinuxH264Decoder {
    decoder: Decoder,
}

impl LinuxH264Decoder {
    pub fn new() -> Result<Self> {
        let decoder =
            Decoder::new().map_err(|err| anyhow!("初始化 OpenH264 解码器失败: {err:?}"))?;
        Ok(Self { decoder })
    }

    /// 解码一个完整访问单元（含起始码的 Annex-B 数据）；无输出帧时返回 `Ok(None)`。
    pub fn decode(&mut self, annex_b: &[u8]) -> Result<Option<RgbImage>> {
        let Some(decoded) = self
            .decoder
            .decode(annex_b)
            .map_err(|err| anyhow!("OpenH264 解码失败: {err:?}"))?
        else {
            return Ok(None);
        };
        let (width, height) = decoded.dimensions();
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let mut rgb = vec![0u8; width * height * 3];
        decoded.write_rgb8(&mut rgb);
        Ok(Some(RgbImage::new(width as u16, height as u16, rgb)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_image(width: u16, height: u16, seed: u8) -> RgbImage {
        let mut data = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height {
            for x in 0..width {
                data.push((x as u8).wrapping_mul(3).wrapping_add(seed));
                data.push((y as u8).wrapping_mul(5).wrapping_add(seed.wrapping_mul(3)));
                data.push(((x ^ y) as u8).wrapping_add(seed));
            }
        }
        RgbImage::new(width, height, data).expect("构造测试图像失败")
    }

    fn nal_types(annex_b: &[u8]) -> Vec<u8> {
        let mut types = Vec::new();
        let mut i = 0;
        while i + 4 <= annex_b.len() {
            let start_len = if annex_b[i..].starts_with(&[0, 0, 0, 1]) {
                4
            } else if annex_b[i..].starts_with(&[0, 0, 1]) {
                3
            } else {
                i += 1;
                continue;
            };
            i += start_len;
            if i < annex_b.len() {
                types.push(annex_b[i] & 0x1f);
            }
        }
        types
    }

    #[test]
    fn crops_and_computes_dimensions() {
        let image = test_image(100, 60, 0);
        let cropped = crop_to_multiple_of_16(&image).unwrap();
        assert_eq!((cropped.width, cropped.height), (96, 48));
        assert_eq!(video_dimensions(1920, 1080, 1280), (1280, 720));
        assert_eq!(video_dimensions(1024, 768, 0), (1024, 768));
        assert_eq!(video_dimensions(100, 60, 0), (96, 48));
    }

    #[test]
    fn encodes_annexb_h264_with_sps_pps_and_idr_and_dynamic_bitrate() {
        let width = 320;
        let height = 240;
        let mut encoder = LinuxH264Encoder::new(width, height, 10, 800_000).unwrap();
        let first = encoder.encode(&test_image(width, height, 0)).unwrap();
        let types = nal_types(&first);
        assert!(types.contains(&7), "首帧应含 SPS: {types:?}");
        assert!(types.contains(&8), "首帧应含 PPS: {types:?}");
        assert!(types.contains(&5), "首帧应为 IDR: {types:?}");

        // 连续编码后请求关键帧，应再次出现 IDR。
        for i in 1..=4u8 {
            let _ = encoder.encode(&test_image(width, height, i * 7)).unwrap();
        }
        encoder.request_key_frame();
        let forced = encoder.encode(&test_image(width, height, 40)).unwrap();
        assert!(
            nal_types(&forced).contains(&5),
            "request_key_frame 后应输出 IDR: {:?}",
            nal_types(&forced)
        );

        // 动态码率更新后继续正常编码。
        assert_eq!(encoder.set_bitrate(400_000), 400_000);
        assert_eq!(encoder.bitrate(), 400_000);
        let after = encoder.encode(&test_image(width, height, 55)).unwrap();
        assert!(!after.is_empty(), "调整码率后应继续输出码流");
        assert_eq!(encoder.set_bitrate(10), MIN_BITRATE_BPS);
        assert_eq!(encoder.set_bitrate(100_000_000), MAX_BITRATE_BPS);

        // 编解码闭环：首帧 IDR 应可被解码为接近原始尺寸的画面。
        let mut decoder = LinuxH264Decoder::new().unwrap();
        let decoded = decoder.decode(&first).unwrap();
        assert!(decoded.is_some(), "首帧应可被 OpenH264 解码");
        let decoded = decoded.unwrap();
        assert_eq!((decoded.width, decoded.height), (width, height));
    }
}
