//! Windows 剪贴板纯文本读写（`CF_UNICODETEXT`）。
//!
//! 被控端是控制台进程，直接使用 `OpenClipboard(NULL)` + `GetClipboardData` /
//! `SetClipboardData`；若剪贴板被其他进程短暂占用则重试几次。

use anyhow::{bail, Result};
use std::ptr;
use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_text_roundtrip() {
        let sample = format!("猫爪剪贴板测试 clipboard {}", std::process::id());
        write_clipboard_text(&sample).expect("写入剪贴板失败");
        assert_eq!(read_clipboard_text().as_deref(), Some(sample.as_str()));
        // 清理测试内容。
        let _ = write_clipboard_text("");
    }
}
