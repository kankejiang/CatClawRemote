//! 隐私屏（T3.6/T3.4）：远端会话期间在目标显示器（默认主显示器）上显示全黑置顶窗口，并通过
//! `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` 从抓屏/录屏中排除，
//! 使本地旁观者看不到远端操作内容，而主控端仍能正常看到真实桌面。

use crate::display::{resolve_monitor, MonitorSelector};
use anyhow::{bail, Context, Result};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, GetStockObject, MonitorFromPoint, UpdateWindow, BLACK_BRUSH, HBRUSH,
    MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    PostMessageW, RegisterClassW, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
    TranslateMessage, UnregisterClassW, MSG, SW_SHOW, SWP_SHOWWINDOW,
    WDA_EXCLUDEFROMCAPTURE, WM_CLOSE, WM_DESTROY, WM_MOUSEACTIVATE, WM_SETCURSOR, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, SWP_NOACTIVATE};

/// 隐私屏生命周期句柄；创建时显示黑屏置顶窗口，`Drop` 时关闭并等待窗口线程退出。
pub struct WindowsPrivacyScreen {
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for WindowsPrivacyScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowsPrivacyScreen")
            .field("hwnd", &self.hwnd)
            .finish()
    }
}

impl WindowsPrivacyScreen {
    /// 在主显示器上创建隐私屏并等待其就绪。
    pub fn start() -> Result<Self> {
        let rect = match resolve_monitor(&MonitorSelector::Primary) {
            Ok(monitor) => Some(monitor.rect()),
            Err(err) => {
                tracing::warn!(
                    error = %format!("{err:#}"),
                    "解析主显示器失败，回退系统默认主屏矩形"
                );
                None
            }
        };
        Self::start_with_rect(rect)
    }

    /// 在指定显示器矩形 `(left, top, width, height)` 上创建隐私屏（多显示器选择时使用）。
    pub fn start_on_rect(left: i32, top: i32, width: i32, height: i32) -> Result<Self> {
        if width <= 0 || height <= 0 {
            bail!("隐私屏矩形尺寸异常: {width}x{height}");
        }
        Self::start_with_rect(Some((left, top, width, height)))
    }

    fn start_with_rect(rect: Option<(i32, i32, i32, i32)>) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Result<isize, String>>();
        let thread = thread::Builder::new()
            .name("mz-privacy-screen".to_string())
            .spawn(move || {
                let result = run_privacy_window(tx, rect);
                if let Err(err) = result {
                    tracing::warn!(error = %err, "隐私屏窗口线程异常退出");
                }
            })
            .context("创建隐私屏窗口线程失败")?;
        let hwnd = match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(hwnd)) => hwnd,
            Ok(Err(err)) => bail!("{err}"),
            Err(_) => bail!("等待隐私屏窗口创建超时"),
        };
        Ok(Self {
            hwnd,
            thread: Some(thread),
        })
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    pub fn is_active(&self) -> bool {
        self.thread.is_some()
    }
}

impl Drop for WindowsPrivacyScreen {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let hwnd = self.hwnd as HWND;
            // SAFETY: `hwnd` 是本实例窗口线程创建的窗口；WM_CLOSE 会触发 DestroyWindow + PostQuitMessage。
            unsafe {
                let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            let _ = thread.join();
            tracing::info!("隐私屏已关闭");
        }
    }
}

fn run_privacy_window(
    tx: mpsc::Sender<Result<isize, String>>,
    rect: Option<(i32, i32, i32, i32)>,
) -> Result<()> {
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    if module.is_null() {
        let err = format!(
            "GetModuleHandleW 失败: {}",
            std::io::Error::last_os_error()
        );
        let _ = tx.send(Err(err.clone()));
        bail!(err);
    }
    let hinstance = module as _;
    let class_name: Vec<u16> = format!(
        "CatClawPrivacyScreen-{}-{}",
        std::process::id(),
        NEXT_CLASS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
    .encode_utf16()
    .chain(std::iter::once(0))
    .collect();
    let window_title: Vec<u16> = "猫爪远程隐私屏"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // 目标显示器矩形：优先使用调用方指定的选中显示器；否则回退系统主显示器/屏幕尺寸。
    let (left, top, width, height) = rect.unwrap_or_else(|| {
        let monitor = unsafe {
            MonitorFromPoint(
                windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
                MONITOR_DEFAULTTOPRIMARY,
            )
        };
        let mut monitor_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !monitor.is_null()
            && unsafe { GetMonitorInfoW(monitor, &mut monitor_info) } != 0
        {
            (
                monitor_info.rcMonitor.left,
                monitor_info.rcMonitor.top,
                monitor_info.rcMonitor.right - monitor_info.rcMonitor.left,
                monitor_info.rcMonitor.bottom - monitor_info.rcMonitor.top,
            )
        } else {
            (
                0,
                0,
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(0) },
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(1) },
            )
        }
    });

    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hbrBackground: unsafe { GetStockObject(BLACK_BRUSH) } as HBRUSH,
    };
    let atom = unsafe { RegisterClassW(&wc) };
    if atom == 0 {
        let err = format!(
            "RegisterClassW 失败: {}",
            std::io::Error::last_os_error()
        );
        let _ = tx.send(Err(err.clone()));
        bail!(err);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            window_title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            left,
            top,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        let err = format!(
            "CreateWindowExW 失败: {}",
            std::io::Error::last_os_error()
        );
        unsafe {
            UnregisterClassW(class_name.as_ptr(), hinstance);
        }
        let _ = tx.send(Err(err.clone()));
        bail!(err);
    }

    // 从抓屏/录屏中排除该窗口（Windows 10 2004+）；失败时只告警。
    let excluded = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } != 0;
    if !excluded {
        tracing::warn!(
            error = %std::io::Error::last_os_error(),
            "隐私屏 SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE) 失败，远端画面可能看到黑屏"
        );
    }
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetWindowPos(
            hwnd,
            windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOPMOST,
            left,
            top,
            width,
            height,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
        UpdateWindow(hwnd);
    }
    tracing::info!(
        width,
        height,
        excluded_from_capture = excluded,
        "隐私屏已开启（本地显示器遮盖）"
    );
    let _ = tx.send(Ok(hwnd as isize));

    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` 为有效栈内存；GetMessageW 阻塞直到收到消息。
        let result = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // SAFETY: 窗口已销毁，注销本线程注册的窗口类。
    unsafe {
        UnregisterClassW(class_name.as_ptr(), hinstance);
    }
    Ok(())
}

static NEXT_CLASS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR => {
            // 隐藏本地鼠标指针，避免在隐私屏上显示位置。
            windows_sys::Win32::UI::WindowsAndMessaging::SetCursor(std::ptr::null_mut());
            1
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, GetWindowRect, IsWindow, IsWindowVisible,
    };

    #[test]
    fn starts_excluded_overlay_on_requested_rect() {
        let screen = match WindowsPrivacyScreen::start_on_rect(10, 20, 640, 480) {
            Ok(screen) => screen,
            Err(err) => {
                eprintln!("跳过隐私屏指定矩形测试（无法创建窗口）: {err:#}");
                return;
            }
        };
        let hwnd = screen.hwnd() as HWND;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let ok = unsafe { GetWindowRect(hwnd, &mut rect) };
        assert_ne!(ok, 0, "GetWindowRect 失败");
        assert_eq!(
            (
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top
            ),
            (10, 20, 640, 480),
            "隐私屏应精确覆盖所选显示器矩形"
        );
        drop(screen);
        std::thread::sleep(Duration::from_millis(80));
        unsafe {
            assert_eq!(IsWindow(hwnd), 0, "Drop 后隐私屏窗口应已销毁");
        }
    }

    #[test]
    fn starts_and_stops_excluded_fullscreen_overlay() {
        let screen = match WindowsPrivacyScreen::start() {
            Ok(screen) => screen,
            Err(err) => {
                // 无交互窗口站（服务会话）时无法创建窗口：记录并跳过，测试环境限制。
                eprintln!("跳过隐私屏窗口测试（无法创建窗口）: {err:#}");
                return;
            }
        };
        let hwnd = screen.hwnd() as HWND;
        assert!(screen.is_active());
        unsafe {
            assert_ne!(IsWindow(hwnd), 0);
            assert_ne!(IsWindowVisible(hwnd), 0);
            let mut affinity = 0u32;
            let ok = GetWindowDisplayAffinity(hwnd, &mut affinity);
            if ok != 0 {
                assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE);
            }
        }
        drop(screen);
        std::thread::sleep(Duration::from_millis(80));
        unsafe {
            assert_eq!(IsWindow(hwnd), 0, "Drop 后隐私屏窗口应已销毁");
        }
    }
}
