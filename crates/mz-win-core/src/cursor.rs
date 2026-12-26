//! Windows 光标快照：位置/可见性 + 当前光标形状的 RGBA 像素。
//!
//! 远端桌面采用“本地光标”模式时，视频帧不再合成光标；由控制端按这里发送的
//! 形状和位置本地绘制，避免光标跟 15fps 视频一起延迟。

use std::mem::size_of;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, CURSOR_SUPPRESSED, HCURSOR, ICONINFO,
};

/// 光标位图：像素按 RGBA 排列，热点相对左上角。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorShape {
    pub width: u16,
    pub height: u16,
    pub hot_x: u16,
    pub hot_y: u16,
    pub rgba: Vec<u8>,
}

/// 一次光标轮询的结果。位置是屏幕物理像素。
#[derive(Clone, Debug, Default)]
pub struct CursorUpdate {
    pub visible: bool,
    pub x: i32,
    pub y: i32,
    pub shape: Option<CursorShape>,
    pub shape_changed: bool,
    pub position_changed: bool,
    pub visibility_changed: bool,
}

/// 光标轮询器：缓存上一次的形状，避免每帧重新读位图。
#[derive(Default)]
pub struct CursorTracker {
    last_handle: usize,
    last_visible: bool,
    last_x: i32,
    last_y: i32,
    last_shape: Option<CursorShape>,
}

impl CursorTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取当前光标状态；形状只在 HCURSOR 改变时重新提取。
    pub fn poll(&mut self) -> CursorUpdate {
        let mut cursor = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        let ok = unsafe { GetCursorInfo(&mut cursor) } != 0;
        let visible = ok
            && cursor.flags & CURSOR_SHOWING != 0
            && cursor.flags & CURSOR_SUPPRESSED == 0
            && !cursor.hCursor.is_null();
        let x = if ok {
            cursor.ptScreenPos.x
        } else {
            self.last_x
        };
        let y = if ok {
            cursor.ptScreenPos.y
        } else {
            self.last_y
        };
        let handle = if visible { cursor.hCursor as usize } else { 0 };
        let mut shape_changed = false;
        if visible && handle != self.last_handle {
            if let Some(shape) = unsafe { extract_shape(cursor.hCursor) } {
                self.last_shape = Some(shape);
                shape_changed = true;
            }
        }
        if !visible {
            // 形状保留着：隐藏后重新显示时如果还是同一个 HCURSOR 就不用重发。
            self.last_handle = 0;
        } else {
            self.last_handle = handle;
        }
        let update = CursorUpdate {
            visible,
            x,
            y,
            shape: if visible {
                self.last_shape.clone()
            } else {
                None
            },
            shape_changed,
            position_changed: x != self.last_x || y != self.last_y,
            visibility_changed: visible != self.last_visible,
        };
        self.last_visible = visible;
        self.last_x = x;
        self.last_y = y;
        update
    }
}

unsafe fn extract_shape(cursor: HCURSOR) -> Option<CursorShape> {
    let mut info = ICONINFO::default();
    if unsafe { GetIconInfo(cursor, &mut info) } == 0 {
        return None;
    }
    let result = (|| {
        let (width, height) = unsafe { bitmap_dimensions(info.hbmColor)? };
        if width == 0 || height == 0 || width > 256 || height > 256 {
            return None;
        }
        let color = unsafe { read_color_bitmap(info.hbmColor, width, height)? };
        // 现代 .cur 大多自带 alpha；旧图标 alpha 全 0，需要用 AND mask 还原透明区域。
        let has_alpha = color.as_chunks::<4>().0.iter().any(|px| px[3] != 0);
        let mask = if has_alpha {
            None
        } else {
            unsafe { read_monochrome_mask(info.hbmMask, width, height) }
        };
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        for (index, pixel) in color.as_chunks::<4>().0.iter().enumerate() {
            let alpha = if has_alpha {
                pixel[3]
            } else if let Some(mask) = &mask {
                if mask_bit(mask, width, index) {
                    0
                } else {
                    255
                }
            } else {
                0
            };
            let out = index * 4;
            rgba[out] = pixel[2];
            rgba[out + 1] = pixel[1];
            rgba[out + 2] = pixel[0];
            rgba[out + 3] = alpha;
        }
        if rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 0) {
            return None;
        }
        Some(CursorShape {
            width,
            height,
            hot_x: (info.xHotspot as u16).min(width.saturating_sub(1)),
            hot_y: (info.yHotspot as u16).min(height.saturating_sub(1)),
            rgba,
        })
    })();
    unsafe {
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask as HGDIOBJ);
        }
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor as HGDIOBJ);
        }
    }
    result
}

unsafe fn bitmap_dimensions(bitmap: HBITMAP) -> Option<(u16, u16)> {
    if bitmap.is_null() {
        return None;
    }
    let mut info = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            bitmap as HGDIOBJ,
            size_of::<BITMAP>() as i32,
            &mut info as *mut _ as *mut _,
        )
    };
    if got == 0 || info.bmWidth <= 0 || info.bmHeight <= 0 {
        return None;
    }
    Some((
        u16::try_from(info.bmWidth).ok()?,
        u16::try_from(info.bmHeight).ok()?,
    ))
}

unsafe fn read_color_bitmap(bitmap: HBITMAP, width: u16, height: u16) -> Option<Vec<u8>> {
    let dc = unsafe { GetDC(null_mut()) };
    if dc.is_null() {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: i32::from(width),
            biHeight: -i32::from(height),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            u32::from(height),
            pixels.as_mut_ptr() as *mut _,
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(null_mut(), dc) };
    (lines == i32::from(height)).then_some(pixels)
}

unsafe fn read_monochrome_mask(bitmap: HBITMAP, width: u16, height: u16) -> Option<Vec<u8>> {
    if bitmap.is_null() {
        return None;
    }
    let dc = unsafe { GetDC(null_mut()) };
    if dc.is_null() {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: i32::from(width),
            biHeight: -i32::from(height),
            biPlanes: 1,
            biBitCount: 1,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let stride = usize::from(width).div_ceil(32) * 4;
    let mut pixels = vec![0u8; stride * usize::from(height)];
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            u32::from(height),
            pixels.as_mut_ptr() as *mut _,
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(null_mut(), dc) };
    (lines == i32::from(height)).then_some(pixels)
}

fn mask_bit(mask: &[u8], width: u16, index: usize) -> bool {
    let stride = usize::from(width).div_ceil(32) * 4;
    let x = index % usize::from(width);
    let y = index / usize::from(width);
    let byte = y * stride + x / 8;
    mask.get(byte)
        .is_some_and(|value| value & (0x80 >> (x % 8)) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_bit_reads_msb_first_rows() {
        let mask = [0b1000_0000, 0, 0, 0, 0, 0, 0, 0];
        assert!(mask_bit(&mask, 1, 0));
        assert!(!mask_bit(&mask, 1, 1));
    }
}
