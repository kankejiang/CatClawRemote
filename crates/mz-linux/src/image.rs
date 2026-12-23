//! RGB 帧结构、最近邻缩放与 JPEG 编解码。

use anyhow::{anyhow, bail, Context, Result};
use jpeg_decoder::PixelFormat;
use jpeg_encoder::{ColorType, Encoder};

/// 紧凑的 8 位 RGB 图像（行优先，每像素 3 字节）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbImage {
    pub width: u16,
    pub height: u16,
    pub data: Vec<u8>,
}

impl RgbImage {
    pub fn new(width: u16, height: u16, data: Vec<u8>) -> Result<Self> {
        let expected = width as usize * height as usize * 3;
        if data.len() != expected {
            bail!(
                "RGB 缓冲区长度不匹配: 期望 {expected} 字节，实际 {} 字节",
                data.len()
            );
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    pub fn pixel(&self, x: u16, y: u16) -> (u8, u8, u8) {
        let idx = (y as usize * self.width as usize + x as usize) * 3;
        (self.data[idx], self.data[idx + 1], self.data[idx + 2])
    }
}

/// 当图像宽度超过 `max_width` 时按比例最近邻缩小；否则原样返回。
pub fn scale_down(src: &RgbImage, max_width: u16) -> RgbImage {
    if max_width == 0 || src.width <= max_width {
        return src.clone();
    }
    let sw = src.width as u32;
    let sh = src.height as u32;
    let dw = max_width as u32;
    let dh = ((sh * dw + sw / 2) / sw).max(1) as u16;
    let dw_u16 = dw as u16;
    let mut out = vec![0u8; dw as usize * dh as usize * 3];
    for y in 0..dh as usize {
        let sy = (((2 * y as u32 + 1) * sh) / (2 * dh as u32)).min(sh - 1) as usize;
        let src_row = sy * sw as usize * 3;
        let dst_row = y * dw as usize * 3;
        for x in 0..dw as usize {
            let sx = (((2 * x as u32 + 1) * sw) / (2 * dw)).min(sw - 1) as usize;
            let s = src_row + sx * 3;
            let d = dst_row + x * 3;
            out[d..d + 3].copy_from_slice(&src.data[s..s + 3]);
        }
    }
    RgbImage {
        width: dw_u16,
        height: dh,
        data: out,
    }
}

/// 将 RGB 帧编码为 JPEG。
pub fn encode_jpeg(image: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let encoder = Encoder::new(&mut out, quality);
    encoder
        .encode(&image.data, image.width, image.height, ColorType::Rgb)
        .context("JPEG 编码失败")?;
    Ok(out)
}

/// 将 JPEG 解码为 RGB 帧（支持常见的 RGB24 与灰度 L8）。
pub fn decode_jpeg(data: &[u8]) -> Result<RgbImage> {
    let mut decoder = jpeg_decoder::Decoder::new(data);
    let pixels = decoder.decode().context("JPEG 解码失败")?;
    let info = decoder.info().ok_or_else(|| anyhow!("JPEG 缺少图像信息"))?;
    match info.pixel_format {
        PixelFormat::RGB24 => RgbImage::new(info.width, info.height, pixels),
        PixelFormat::L8 => {
            let mut rgb = Vec::with_capacity(pixels.len() * 3);
            for v in pixels {
                rgb.extend_from_slice(&[v, v, v]);
            }
            RgbImage::new(info.width, info.height, rgb)
        }
        other => bail!("不支持的 JPEG 像素格式: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(width: u16, height: u16) -> RgbImage {
        let mut data = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height {
            for x in 0..width {
                let cell = ((x / 8) + (y / 8)) % 2;
                if cell == 0 {
                    data.extend_from_slice(&[230, 40, 40]);
                } else {
                    data.extend_from_slice(&[30, 200, 240]);
                }
            }
        }
        RgbImage::new(width, height, data).unwrap()
    }

    #[test]
    fn rgb_image_validates_length() {
        assert!(RgbImage::new(2, 2, vec![0; 12]).is_ok());
        assert!(RgbImage::new(2, 2, vec![0; 11]).is_err());
    }

    #[test]
    fn scale_down_preserves_aspect_ratio() {
        let img = checker(1920, 1080);
        let scaled = scale_down(&img, 1280);
        assert_eq!((scaled.width, scaled.height), (1280, 720));
        assert_eq!(scaled.data.len(), 1280 * 720 * 3);
        // 最近邻：左上角 8x8 区域仍为第一个颜色。
        assert_eq!(scaled.pixel(0, 0), (230, 40, 40));
        assert_eq!(scaled.pixel(16, 0), (30, 200, 240));
        // 未超过上限时原样返回。
        let small = checker(640, 360);
        assert_eq!(scale_down(&small, 1280), small);
    }

    #[test]
    fn scale_down_handles_odd_aspect() {
        let img = checker(1600, 1200);
        let scaled = scale_down(&img, 1280);
        assert_eq!((scaled.width, scaled.height), (1280, 960));
    }

    #[test]
    fn jpeg_roundtrip_keeps_dimensions_and_colors() {
        let img = checker(128, 72);
        let jpeg = encode_jpeg(&img, 85).unwrap();
        assert!(jpeg.len() > 100);
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
        let decoded = decode_jpeg(&jpeg).unwrap();
        assert_eq!((decoded.width, decoded.height), (128, 72));
        let (r, g, b) = decoded.pixel(4, 4);
        assert!(r > 180 && g < 100 && b < 100, "got ({r},{g},{b})");
        let (r, g, b) = decoded.pixel(12, 4);
        assert!(r < 100 && g > 150 && b > 180, "got ({r},{g},{b})");
    }

    #[test]
    fn decode_invalid_jpeg_errors() {
        assert!(decode_jpeg(b"not a jpeg").is_err());
    }
}
