//! Windows 剪贴板纯文本读写（`CF_UNICODETEXT`）。
//!
//! 被控端是控制台进程，直接使用 `OpenClipboard(NULL)` + `GetClipboardData` /
//! `SetClipboardData`；若剪贴板被其他进程短暂占用则重试几次。

use anyhow::{bail, Result};
use mz_core::image::RgbImage;
use std::ptr;
use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};

const CF_UNICODETEXT_U32: u32 = CF_UNICODETEXT as u32;

/// 打开剪贴板并在离开作用域时关闭。
struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> Option<Self> {
        for _ in 0..5 {
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                return Some(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        None
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

/// 读取 Windows 剪贴板文本；剪贴板中没有文本或暂时不可访问时返回 `None`。
pub fn read_clipboard_text() -> Option<String> {
    let _guard = ClipboardGuard::open()?;
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT_U32) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT_U32);
        if handle.is_null() {
            return None;
        }
        let ptr = GlobalLock(handle as HGLOBAL);
        if ptr.is_null() {
            return None;
        }
        let wide = ptr as *const u16;
        let mut len = 0usize;
        while *wide.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(wide, len);
        let text = String::from_utf16_lossy(slice);
        GlobalUnlock(handle as HGLOBAL);
        Some(text)
    }
}

/// 用 `text` 覆盖 Windows 剪贴板文本。
pub fn write_clipboard_text(text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    let _guard = ClipboardGuard::open().ok_or_else(|| anyhow::anyhow!("打开剪贴板失败"))?;
    unsafe {
        if EmptyClipboard() == 0 {
            bail!("清空剪贴板失败");
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            bail!("分配剪贴板内存失败");
        }
        let dst = GlobalLock(hmem);
        if dst.is_null() {
            GlobalFree(hmem);
            bail!("锁定剪贴板内存失败");
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), dst as *mut u16, wide.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT_U32, hmem).is_null() {
            GlobalFree(hmem);
            bail!("写入剪贴板失败");
        }
    }
    Ok(())
}

/// 读取 Windows 剪贴板图片（`CF_DIB`，支持常见的 24/32bpp BI_RGB）。
pub fn read_clipboard_image() -> Option<RgbImage> {
    let _guard = ClipboardGuard::open()?;
    unsafe {
        if IsClipboardFormatAvailable(CF_DIB as u32) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_DIB as u32);
        if handle.is_null() {
            return None;
        }
        let size = GlobalSize(handle as HGLOBAL);
        if size < 40 {
            return None;
        }
        let ptr = GlobalLock(handle as HGLOBAL);
        if ptr.is_null() {
            return None;
        }
        let dib = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
        GlobalUnlock(handle as HGLOBAL);
        dib_to_rgb(&dib)
    }
}

/// 用 `image` 覆盖 Windows 剪贴板图片（写入 32bpp BI_RGB `CF_DIB`）。
pub fn write_clipboard_image(image: &RgbImage) -> Result<()> {
    let dib = rgb_to_dib(image);
    let _guard = ClipboardGuard::open().ok_or_else(|| anyhow::anyhow!("打开剪贴板失败"))?;
    unsafe {
        if EmptyClipboard() == 0 {
            bail!("清空剪贴板失败");
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, dib.len());
        if hmem.is_null() {
            bail!("分配剪贴板内存失败");
        }
        let dst = GlobalLock(hmem);
        if dst.is_null() {
            GlobalFree(hmem);
            bail!("锁定剪贴板内存失败");
        }
        ptr::copy_nonoverlapping(dib.as_ptr(), dst as *mut u8, dib.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_DIB as u32, hmem).is_null() {
            GlobalFree(hmem);
            bail!("写入剪贴板图片失败");
        }
    }
    Ok(())
}

fn dib_to_rgb(dib: &[u8]) -> Option<RgbImage> {
    let header_size = read_u32(dib, 0)? as usize;
    if header_size < 40 || dib.len() < header_size {
        return None;
    }
    let width = read_i32(dib, 4)?;
    let height_raw = read_i32(dib, 8)?;
    let bit_count = read_u16(dib, 14)?;
    let compression = read_u32(dib, 16)?;
    let colors_used = read_u32(dib, 32)?;
    if width <= 0
        || height_raw == 0
        || !(bit_count == 24 || bit_count == 32)
        || compression != 0
        || colors_used != 0
    {
        return None;
    }
    let width = width as usize;
    let height = height_raw.unsigned_abs() as usize;
    if width > u16::MAX as usize || height > u16::MAX as usize {
        return None;
    }
    let bytes_per_pixel = bit_count as usize / 8;
    let stride = (width * bit_count as usize).div_ceil(32) * 4;
    let pixel_offset = header_size;
    if dib.len() < pixel_offset + stride * height {
        return None;
    }
    let top_down = height_raw < 0;
    let mut data = vec![0u8; width * height * 3];
    for y in 0..height {
        let source_y = if top_down { y } else { height - 1 - y };
        let row = &dib[pixel_offset + source_y * stride..];
        for x in 0..width {
            let pixel = &row[x * bytes_per_pixel..];
            let dst = (y * width + x) * 3;
            data[dst] = pixel[2];
            data[dst + 1] = pixel[1];
            data[dst + 2] = pixel[0];
        }
    }
    RgbImage::new(width as u16, height as u16, data).ok()
}

fn rgb_to_dib(image: &RgbImage) -> Vec<u8> {
    let width = image.width as usize;
    let height = image.height as usize;
    let stride = width * 4;
    let mut dib = vec![0u8; 40 + stride * height];
    dib[0..4].copy_from_slice(&40u32.to_le_bytes());
    dib[4..8].copy_from_slice(&(width as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(height as i32).to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&32u16.to_le_bytes());
    dib[16..20].copy_from_slice(&0u32.to_le_bytes());
    dib[20..24].copy_from_slice(&((stride * height) as u32).to_le_bytes());
    for y in 0..height {
        let source_y = height - 1 - y;
        for x in 0..width {
            let src = (source_y * width + x) * 3;
            let dst = 40 + y * stride + x * 4;
            dib[dst] = image.data[src + 2];
            dib[dst + 1] = image.data[src + 1];
            dib[dst + 2] = image.data[src];
            dib[dst + 3] = 255;
        }
    }
    dib
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_i32(data: &[u8], offset: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CLIPBOARD_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn unicode_text_roundtrip() {
        let _lock = CLIPBOARD_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let sample = format!("猫爪剪贴板测试 clipboard {}", std::process::id());
        write_clipboard_text(&sample).expect("写入剪贴板失败");
        assert_eq!(read_clipboard_text().as_deref(), Some(sample.as_str()));
        // 清理测试内容。
        let _ = write_clipboard_text("");
    }

    #[test]
    fn dib_roundtrip_preserves_rgb_pixels() {
        let image = RgbImage::new(
            3,
            2,
            vec![
                255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0, 0, 255, 255, 255, 0, 255,
            ],
        )
        .expect("创建测试图片失败");
        let dib = rgb_to_dib(&image);
        assert_eq!(dib_to_rgb(&dib).as_ref(), Some(&image));
    }

    #[test]
    fn clipboard_image_roundtrip() {
        let _lock = CLIPBOARD_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let image = RgbImage::new(
            4,
            3,
            (0..36)
                .map(|index| (index * 7 % 256) as u8)
                .collect::<Vec<u8>>(),
        )
        .expect("创建测试图片失败");
        let mut last = None;
        for _ in 0..10 {
            write_clipboard_image(&image).expect("写入剪贴板图片失败");
            std::thread::sleep(std::time::Duration::from_millis(100));
            last = read_clipboard_image();
            if last.as_ref() == Some(&image) {
                break;
            }
        }
        assert_eq!(last.as_ref(), Some(&image));
    }
}
