//! Windows 远端输入注入：`SendInput` 鼠标与键盘，X11 keysym → Windows VK 映射。
//! 鼠标归一化坐标映射到所选显示器（支持多显示器不同 DPI 缩放与虚拟桌面偏移，T3.4）。

use crate::display::{ensure_process_dpi_awareness, resolve_monitor, MonitorInfo, MonitorSelector};
use anyhow::{bail, Result};
use mz_core::stream::{InputEvent, TouchPhase};
use std::sync::{mpsc, OnceLock};
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, SetActiveWindow, SetFocus, VkKeyScanW, INPUT, INPUT_0,
    INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Input::Pointer::{
    InitializeTouchInjection, InjectTouchInput, POINTER_FLAG_CANCELED, POINTER_FLAG_DOWN,
    POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE,
    POINTER_TOUCH_INFO, TOUCH_FEEDBACK_NONE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics,
    GetWindowRect, GetWindowThreadProcessId, IsChild, PostMessageW, SetForegroundWindow,
    ShowWindow, GUITHREADINFO, PT_TOUCH, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SW_RESTORE, TOUCH_MASK_CONTACTAREA, TOUCH_MASK_ORIENTATION,
    TOUCH_MASK_PRESSURE, WHEEL_DELTA, WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

#[derive(Clone, Copy, Debug)]
pub enum WindowMouseEvent {
    Move,
    LeftDown,
    LeftUp,
    MiddleDown,
    MiddleUp,
    RightDown,
    RightUp,
    XButton1Down,
    XButton1Up,
    XButton2Down,
    XButton2Up,
}

/// 绕过 Windows 前台锁：临时附加当前线程、目标窗口与当前前台线程的输入队列，
/// 再置前/激活目标窗口。远程应用点击失败通常是因为窗口未真正成为前台窗口。
fn force_window_foreground(hwnd: *mut core::ffi::c_void) {
    unsafe {
        let foreground = GetForegroundWindow();
        let mut target_pid = 0u32;
        let target_thread = GetWindowThreadProcessId(hwnd, &mut target_pid);
        let mut foreground_pid = 0u32;
        let foreground_thread = GetWindowThreadProcessId(foreground, &mut foreground_pid);
        let current_thread = GetCurrentThreadId();
        let attach_foreground =
            foreground_thread != 0 && foreground_thread != current_thread && foreground != hwnd;
        let attach_target = target_thread != 0 && target_thread != current_thread;
        if attach_foreground {
            AttachThreadInput(current_thread, foreground_thread, 1);
        }
        if attach_target {
            AttachThreadInput(current_thread, target_thread, 1);
        }
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        SetActiveWindow(hwnd);
        SetFocus(hwnd);
        if attach_target {
            AttachThreadInput(current_thread, target_thread, 0);
        }
        if attach_foreground {
            AttachThreadInput(current_thread, foreground_thread, 0);
        }
    }
}

/// 直接把鼠标消息投递到目标窗口（绕过前台窗口与 z-order，用于远程应用窗口捕获）。
pub fn post_window_mouse(
    hwnd: isize,
    event: WindowMouseEvent,
    x: f64,
    y: f64,
    width: u16,
    height: u16,
) -> Result<()> {
    let px = (x.clamp(0.0, 1.0) * width.saturating_sub(1).max(1) as f64) as i32;
    let py = (y.clamp(0.0, 1.0) * height.saturating_sub(1).max(1) as f64) as i32;
    let (message, wparam) = match event {
        WindowMouseEvent::Move => (WM_MOUSEMOVE, 0usize),
        WindowMouseEvent::LeftDown => (WM_LBUTTONDOWN, 1usize),
        WindowMouseEvent::LeftUp => (WM_LBUTTONUP, 0usize),
        WindowMouseEvent::MiddleDown => (WM_MBUTTONDOWN, 0x10usize),
        WindowMouseEvent::MiddleUp => (WM_MBUTTONUP, 0usize),
        WindowMouseEvent::RightDown => (WM_RBUTTONDOWN, 2usize),
        WindowMouseEvent::RightUp => (WM_RBUTTONUP, 0usize),
        WindowMouseEvent::XButton1Down => (WM_XBUTTONDOWN, 1usize << 16),
        WindowMouseEvent::XButton1Up => (WM_XBUTTONUP, 1usize << 16),
        WindowMouseEvent::XButton2Down => (WM_XBUTTONDOWN, 2usize << 16),
        WindowMouseEvent::XButton2Up => (WM_XBUTTONUP, 2usize << 16),
    };
    if matches!(event, WindowMouseEvent::LeftDown) {
        unsafe {
            force_window_foreground(hwnd as *mut core::ffi::c_void);
            PostMessageW(hwnd as *mut core::ffi::c_void, WM_ACTIVATE, 1, 0);
            PostMessageW(hwnd as *mut core::ffi::c_void, WM_SETFOCUS, 0, 0);
        }
    }
    let lparam = ((py as isize & 0xffff) << 16) | (px as isize & 0xffff);
    let ok = unsafe { PostMessageW(hwnd as *mut core::ffi::c_void, message, wparam, lparam) };
    if ok == 0 {
        bail!("向远程应用窗口投递鼠标消息失败");
    }
    Ok(())
}

/// 把滚轮消息投递到目标窗口（`WM_MOUSEWHEEL` 的 lParam 使用屏幕坐标）。
pub fn post_window_wheel(
    hwnd: isize,
    dx: f64,
    dy: f64,
    x: f64,
    y: f64,
    width: u16,
    height: u16,
) -> Result<()> {
    let px = (x.clamp(0.0, 1.0) * width.saturating_sub(1).max(1) as f64) as i32;
    let py = (y.clamp(0.0, 1.0) * height.saturating_sub(1).max(1) as f64) as i32;
    let mut point = POINT { x: px, y: py };
    if unsafe { ClientToScreen(hwnd as *mut core::ffi::c_void, &mut point) } == 0 {
        bail!("远程应用窗口客户区坐标转换失败");
    }
    let lparam = (((point.y as i16 as u16) as isize) << 16) | ((point.x as i16 as u16) as isize);
    let mut posted = false;
    let vertical = wheel_delta(dy);
    if vertical != 0 {
        let wparam = ((vertical as i16 as u16) as usize) << 16;
        let ok = unsafe {
            PostMessageW(
                hwnd as *mut core::ffi::c_void,
                WM_MOUSEWHEEL,
                wparam,
                lparam,
            )
        };
        if ok == 0 {
            bail!("向远程应用窗口投递纵向滚轮失败");
        }
        posted = true;
    }
    let horizontal = wheel_delta(dx);
    if horizontal != 0 {
        let wparam = ((horizontal as i16 as u16) as usize) << 16;
        let ok = unsafe {
            PostMessageW(
                hwnd as *mut core::ffi::c_void,
                WM_MOUSEHWHEEL,
                wparam,
                lparam,
            )
        };
        if ok == 0 {
            bail!("向远程应用窗口投递横向滚轮失败");
        }
        posted = true;
    }
    if !posted {
        return Ok(());
    }
    Ok(())
}

fn wheel_delta(notches: f64) -> i32 {
    (notches.clamp(-10.0, 10.0) * WHEEL_DELTA as f64).round() as i32
}

/// 把键盘事件直接投递到目标窗口（或该窗口线程的焦点子窗口），不依赖前台焦点。
pub fn post_window_key(hwnd: isize, keysym: u32, down: bool) -> Result<()> {
    let target = focused_window(hwnd);
    if let Some(units) = unicode_units_from_keysym(keysym) {
        if down {
            for unit in units {
                post_key_message(target, WM_CHAR, unit as usize, 1)?;
            }
        }
        return Ok(());
    }
    let Some((vk, auto_shift)) = keysym_to_vk(keysym) else {
        return Ok(());
    };
    if auto_shift {
        post_key_message(
            target,
            WM_KEYDOWN,
            VK_SHIFT as usize,
            key_lparam(VK_SHIFT, true),
        )?;
    }
    post_key_message(
        target,
        if down { WM_KEYDOWN } else { WM_KEYUP },
        vk as usize,
        key_lparam(vk, down),
    )?;
    if auto_shift {
        post_key_message(
            target,
            WM_KEYUP,
            VK_SHIFT as usize,
            key_lparam(VK_SHIFT, false),
        )?;
    }
    if down {
        if let Some(ch) = char::from_u32(keysym).filter(|ch| !ch.is_control()) {
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units) {
                post_key_message(target, WM_CHAR, *unit as usize, 1)?;
            }
        }
    }
    Ok(())
}

/// 目标窗口当前是否为前台窗口（前台时沿用 SendInput，保留 IME/输入法行为）。
pub fn is_window_foreground(hwnd: isize) -> bool {
    unsafe { GetForegroundWindow() == hwnd as *mut core::ffi::c_void }
}

fn focused_window(hwnd: isize) -> isize {
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd as *mut core::ffi::c_void, std::ptr::null_mut());
        if thread == 0 {
            return hwnd;
        }
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(thread, &mut info) == 0 || info.hwndFocus.is_null() {
            return hwnd;
        }
        let focus = info.hwndFocus as isize;
        if focus == hwnd || IsChild(hwnd as *mut core::ffi::c_void, info.hwndFocus) != 0 {
            focus
        } else {
            hwnd
        }
    }
}

fn post_key_message(target: isize, message: u32, wparam: usize, lparam: isize) -> Result<()> {
    let ok = unsafe { PostMessageW(target as *mut core::ffi::c_void, message, wparam, lparam) };
    if ok == 0 {
        bail!(
            "向远程应用窗口投递键盘消息失败: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}

fn key_lparam(vk: u16, down: bool) -> isize {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } & 0xff;
    let mut lparam = 1isize | ((scan as isize) << 16);
    if !down {
        lparam |= (1isize << 30) | (1isize << 31);
    }
    lparam
}

/// 测试/调试用：可见的窗口键盘消息参数。
#[cfg(test)]
fn window_key_lparam(vk: u16, down: bool) -> isize {
    key_lparam(vk, down)
}

const VK_F1: u16 = 0x70;
const VK_F13: u16 = 0x7c;
const VK_PAUSE: u16 = 0x13;
const VK_CAPITAL: u16 = 0x14;
const VK_SNAPSHOT: u16 = 0x2c;
const VK_APPS: u16 = 0x5d;
const VK_NUMPAD0: u16 = 0x60;
const VK_MULTIPLY: u16 = 0x6a;
const VK_ADD: u16 = 0x6b;
const VK_SUBTRACT: u16 = 0x6d;
const VK_DECIMAL: u16 = 0x6e;
const VK_DIVIDE: u16 = 0x6f;
const VK_NUMLOCK: u16 = 0x90;
const VK_SCROLL: u16 = 0x91;
const KEYEVENTF_UNICODE: u32 = 0x0004;

/// Windows 输入注入器（归一化坐标映射到目标显示器的物理像素区域）。
pub struct WindowsInput {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    virtual_left: i32,
    virtual_top: i32,
    virtual_width: i32,
    virtual_height: i32,
    target_window: Option<isize>,
}

impl WindowsInput {
    /// 主显示器输入注入器。
    pub fn new() -> Result<Self> {
        let monitor = resolve_monitor(&MonitorSelector::Primary)?;
        Self::new_for_monitor(&monitor)
    }

    /// 目标显示器输入注入器：坐标按该显示器矩形映射到虚拟桌面（`MOUSEEVENTF_VIRTUALDESK`）。
    pub fn new_for_monitor(monitor: &MonitorInfo) -> Result<Self> {
        let (left, top, width, height) = monitor.rect();
        Self::new_for_rect(left, top, width, height)
    }

    /// 输入映射到屏幕上的任意矩形（远程应用窗口使用完整窗口 rect）。
    pub fn new_for_rect(left: i32, top: i32, width: i32, height: i32) -> Result<Self> {
        ensure_process_dpi_awareness();
        if width <= 0 || height <= 0 {
            bail!("目标显示器尺寸异常: {width}x{height}（{}）", "window");
        }
        let virtual_left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let virtual_top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let virtual_width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let virtual_height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        let (virtual_left, virtual_top, virtual_width, virtual_height) =
            if virtual_width > 0 && virtual_height > 0 {
                (virtual_left, virtual_top, virtual_width, virtual_height)
            } else {
                (left, top, width, height)
            };
        Ok(Self {
            left,
            top,
            width,
            height,
            virtual_left,
            virtual_top,
            virtual_width,
            virtual_height,
            target_window: None,
        })
    }

    /// 热切换输入坐标映射到另一块显示器。
    pub fn switch_monitor(&mut self, selector: &MonitorSelector) -> Result<()> {
        let monitor = resolve_monitor(selector)?;
        *self = Self::new_for_monitor(&monitor)?;
        Ok(())
    }

    /// 将输入坐标映射到指定顶层窗口（先恢复并置前，保证点击落在窗口上）。
    pub fn switch_to_window(&mut self, hwnd: isize) -> Result<()> {
        let hwnd = hwnd as *mut core::ffi::c_void;
        let mut rect = RECT::default();
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            force_window_foreground(hwnd);
            if GetWindowRect(hwnd, &mut rect) == 0 {
                bail!("读取目标窗口位置失败");
            }
        }
        *self = Self::new_for_rect(
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        )?;
        self.target_window = Some(hwnd as isize);
        Ok(())
    }

    pub fn switch_to_rect(&mut self, left: i32, top: i32, width: i32, height: i32) -> Result<()> {
        *self = Self::new_for_rect(left, top, width, height)?;
        Ok(())
    }

    /// 应用一条来自主控端的输入事件（坐标归一化到目标显示器 0..=1）。
    pub fn apply_input(&self, event: &InputEvent) -> Result<()> {
        if matches!(event, InputEvent::Key { .. }) {
            if let Some(hwnd) = self.target_window {
                force_window_foreground(hwnd as *mut core::ffi::c_void);
            }
        }
        match *event {
            InputEvent::MouseMove { x, y } => {
                let (nx, ny) = normalize_to_virtual(
                    x,
                    y,
                    self.left,
                    self.top,
                    self.width,
                    self.height,
                    self.virtual_left,
                    self.virtual_top,
                    self.virtual_width,
                    self.virtual_height,
                );
                send_input(&[mouse_input(
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    nx,
                    ny,
                    0,
                )])
            }
            InputEvent::MouseButton { button, down } => {
                let Some((flag, mouse_data)) = mouse_button_flags(button, down) else {
                    tracing::debug!(button, down, "未知鼠标按键编号，忽略");
                    return Ok(());
                };
                send_input(&[mouse_input(flag, 0, 0, mouse_data)])
            }
            InputEvent::Wheel { dx, dy } => {
                let mut inputs = Vec::new();
                if dy != 0.0 {
                    let delta = (dy.clamp(-20.0, 20.0) * 120.0).round() as i32;
                    inputs.push(mouse_input(MOUSEEVENTF_WHEEL, 0, 0, delta as u32));
                }
                if dx != 0.0 {
                    let delta = (dx.clamp(-20.0, 20.0) * 120.0).round() as i32;
                    inputs.push(mouse_input(MOUSEEVENTF_HWHEEL, 0, 0, delta as u32));
                }
                if inputs.is_empty() {
                    return Ok(());
                }
                send_input(&inputs)
            }
            InputEvent::Key { keysym, down } => {
                // X11 Unicode keysym：按下时以 SendInput Unicode 事件输入单个 Unicode 字符（含代理对），释放忽略。
                if let Some(units) = unicode_units_from_keysym(keysym) {
                    if !down {
                        return Ok(());
                    }
                    let mut inputs = Vec::with_capacity(units.len() * 2);
                    for unit in units {
                        inputs.push(unicode_input(unit, false));
                        inputs.push(unicode_input(unit, true));
                    }
                    return send_input(&inputs);
                }
                let Some((vk, auto_shift)) = keysym_to_vk(keysym) else {
                    tracing::debug!(
                        keysym = format!("0x{keysym:x}"),
                        "无对应 Windows 虚拟键，忽略按键"
                    );
                    return Ok(());
                };
                let mut inputs = Vec::with_capacity(4);
                if auto_shift {
                    inputs.push(key_input(VK_SHIFT, false));
                }
                inputs.push(key_input(vk, !down));
                if auto_shift {
                    inputs.push(key_input(VK_SHIFT, true));
                }
                send_input(&inputs)
            }
            InputEvent::Touch { id, phase, x, y } => self.inject_touch(id, phase, x, y),
        }
    }

    /// 用 Windows `InjectTouchInput` 注入单点触摸（触屏模式）。
    ///
    /// `InitializeTouchInjection` 和所有 `InjectTouchInput` 都在同一个专用线程上调用：
    /// 触摸注入状态与线程绑定，host 的 Tokio 任务在不同 worker 线程间迁移时跨线程调用
    /// 会让后续 Move/Up 返回 ERROR_INVALID_PARAMETER(87)。初始化失败时本次事件返回错误，
    /// 后续触摸事件会重试，其他鼠标/键盘输入不受影响。
    fn inject_touch(&self, id: u8, phase: TouchPhase, x: f64, y: f64) -> Result<()> {
        if u32::from(id) >= TOUCH_MAX_CONTACTS {
            bail!("触摸触点编号越界：{id}（允许 0–9）");
        }
        if !x.is_finite() || !y.is_finite() {
            bail!("触摸坐标无效");
        }
        let (px, py) = self.pixel_from_normalized(x, y);
        let sender = touch_injection_worker().map_err(anyhow::Error::msg)?;
        let (reply, response) = mpsc::sync_channel(1);
        sender
            .send(TouchRequest {
                id,
                phase,
                px,
                py,
                reply,
            })
            .map_err(|_| anyhow::anyhow!("触摸注入线程已退出"))?;
        match response.recv() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(message)) => bail!("{message}"),
            Err(_) => bail!("触摸注入线程无响应"),
        }
    }

    /// 把目标显示器上的归一化坐标映射为该显示器内的物理像素坐标（触摸注入用）。
    fn pixel_from_normalized(&self, x: f64, y: f64) -> (i32, i32) {
        let px = self.left as f64 + x.clamp(0.0, 1.0) * (self.width - 1).max(1) as f64;
        let py = self.top as f64 + y.clamp(0.0, 1.0) * (self.height - 1).max(1) as f64;
        (px.round() as i32, py.round() as i32)
    }

    /// 当前鼠标位置（测试与诊断用）。
    pub fn cursor_position() -> Result<(i32, i32)> {
        let mut point = POINT { x: 0, y: 0 };
        let ok = unsafe { GetCursorPos(&mut point) };
        if ok == 0 {
            bail!("GetCursorPos 失败");
        }
        Ok((point.x, point.y))
    }

    /// 当前系统光标在目标显示器内的归一化位置；光标不在本显示器范围时返回 None。
    pub fn normalized_cursor_position(&self) -> Option<(f64, f64)> {
        let (x, y) = Self::cursor_position().ok()?;
        self.normalized_screen_point(x, y)
    }

    /// 把屏幕物理像素坐标映射为目标显示器内的归一化位置。
    pub fn normalized_screen_point(&self, x: i32, y: i32) -> Option<(f64, f64)> {
        if x < self.left
            || y < self.top
            || x >= self.left + self.width
            || y >= self.top + self.height
        {
            return None;
        }
        Some((
            (x - self.left) as f64 / (self.width - 1).max(1) as f64,
            (y - self.top) as f64 / (self.height - 1).max(1) as f64,
        ))
    }

    #[allow(dead_code)]
    pub fn screen_size(&self) -> (i32, i32) {
        (self.width, self.height)
    }
}

const TOUCH_MAX_CONTACTS: u32 = 10;

struct TouchRequest {
    id: u8,
    phase: TouchPhase,
    px: i32,
    py: i32,
    reply: mpsc::SyncSender<Result<(), String>>,
}

/// 专用触摸注入线程：`InitializeTouchInjection` 和后续 `InjectTouchInput` 必须同线程。
fn touch_injection_worker() -> Result<&'static mpsc::Sender<TouchRequest>, String> {
    static WORKER: OnceLock<Result<mpsc::Sender<TouchRequest>, String>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<TouchRequest>();
            let spawned = std::thread::Builder::new()
                .name("mz-touch-inject".to_string())
                .spawn(move || {
                    let initialized = unsafe {
                        InitializeTouchInjection(TOUCH_MAX_CONTACTS, TOUCH_FEEDBACK_NONE)
                    };
                    if initialized == 0 {
                        let error = std::io::Error::last_os_error();
                        while let Ok(request) = receiver.recv() {
                            let _ = request
                                .reply
                                .send(Err(format!("InitializeTouchInjection 失败：{error}")));
                        }
                        return;
                    }
                    while let Ok(request) = receiver.recv() {
                        let _ = request.reply.send(touch_injection_contact(&request));
                    }
                });
            match spawned {
                Ok(_) => Ok(sender),
                Err(error) => Err(format!("启动触摸注入线程失败：{error}")),
            }
        })
        .as_ref()
        .map_err(|error| (*error).clone())
}

fn touch_injection_contact(request: &TouchRequest) -> Result<(), String> {
    let (px, py) = (request.px, request.py);
    let contact = RECT {
        left: px - 2,
        top: py - 2,
        right: px + 2,
        bottom: py + 2,
    };
    let mut info = POINTER_TOUCH_INFO::default();
    info.pointerInfo.pointerType = PT_TOUCH;
    info.pointerInfo.pointerId = u32::from(request.id);
    info.pointerInfo.pointerFlags = touch_pointer_flags(request.phase);
    info.pointerInfo.ptPixelLocation = POINT { x: px, y: py };
    // 与 Microsoft InjectTouchPointerInput 示例一致：同时填写接触范围、方向和压力，
    // 仅设置 CONTACTAREA 时在 Windows 11 上 InjectTouchInput 会返回 ERROR_INVALID_PARAMETER。
    info.touchMask = TOUCH_MASK_CONTACTAREA | TOUCH_MASK_ORIENTATION | TOUCH_MASK_PRESSURE;
    info.rcContact = contact;
    info.rcContactRaw = contact;
    info.orientation = 90;
    info.pressure = 32000;
    let ok = unsafe { InjectTouchInput(1, &info) };
    if ok == 0 {
        return Err(format!(
            "InjectTouchInput 失败（{:?} id={} px={} py={}）：{}",
            request.phase,
            request.id,
            px,
            py,
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn touch_pointer_flags(phase: TouchPhase) -> u32 {
    match phase {
        TouchPhase::Down => POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
        TouchPhase::Move => POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
        TouchPhase::Up => POINTER_FLAG_UP,
        TouchPhase::Cancel => POINTER_FLAG_UP | POINTER_FLAG_CANCELED,
    }
}

/// 把目标显示器上的归一化坐标 `(0..=1)` 映射为虚拟桌面 `SendInput` 绝对坐标 `(0..=65535)`。
#[allow(clippy::too_many_arguments)]
fn normalize_to_virtual(
    x: f64,
    y: f64,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    virtual_left: i32,
    virtual_top: i32,
    virtual_width: i32,
    virtual_height: i32,
) -> (i32, i32) {
    let x = x.clamp(0.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    let pixel_x = left as f64 + x * (width - 1).max(1) as f64;
    let pixel_y = top as f64 + y * (height - 1).max(1) as f64;
    let virtual_w = (virtual_width - 1).max(1) as f64;
    let virtual_h = (virtual_height - 1).max(1) as f64;
    let nx = ((pixel_x - virtual_left as f64) * 65535.0 / virtual_w)
        .round()
        .clamp(0.0, 65535.0) as i32;
    let ny = ((pixel_y - virtual_top as f64) * 65535.0 / virtual_h)
        .round()
        .clamp(0.0, 65535.0) as i32;
    (nx, ny)
}

const XBUTTON_BACK: u32 = 0x0001;
const XBUTTON_FORWARD: u32 = 0x0002;

/// 把协议鼠标按键编号映射为 `(SendInput 标志, mouseData)`。
///
/// 编号：1 左键、2 中键、3 右键、4 后退（XBUTTON1）、5 前进（XBUTTON2）。
fn mouse_button_flags(button: u8, down: bool) -> Option<(u32, u32)> {
    let pair = match (button, down) {
        (1, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (1, false) => (MOUSEEVENTF_LEFTUP, 0),
        (2, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (2, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (3, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (3, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (4, true) => (MOUSEEVENTF_XDOWN, XBUTTON_BACK),
        (4, false) => (MOUSEEVENTF_XUP, XBUTTON_BACK),
        (5, true) => (MOUSEEVENTF_XDOWN, XBUTTON_FORWARD),
        (5, false) => (MOUSEEVENTF_XUP, XBUTTON_FORWARD),
        _ => return None,
    };
    Some(pair)
}

/// 把 X11 Unicode keysym（0x01000000 + 码点）转换为 UTF-16 码元序列；非 Unicode keysym 返回 `None`。
pub fn unicode_units_from_keysym(keysym: u32) -> Option<Vec<u16>> {
    if !(0x0100_0000..=0x0110_FFFF).contains(&keysym) {
        return None;
    }
    let codepoint = keysym - 0x0100_0000;
    if codepoint < 0x20 {
        return None;
    }
    let ch = char::from_u32(codepoint)?;
    Some(ch.encode_utf16(&mut [0u16; 2]).to_vec())
}

/// 把 X11 keysym 映射为 `(Windows 虚拟键, 是否需要自动按下 Shift)`。
///
/// Unicode keysym 由 [`unicode_units_from_keysym`] 走 SendInput Unicode 路径，不在此映射。
pub fn keysym_to_vk(keysym: u32) -> Option<(u16, bool)> {
    // 修饰键与功能键（X11 标准 keysym 区间）。
    let special = match keysym {
        0xff08 => Some(VK_BACK),
        0xff09 => Some(VK_TAB),
        0xff0d => Some(VK_RETURN),
        0xff13 => Some(VK_PAUSE),
        0xff14 => Some(VK_SCROLL),
        0xff1b => Some(VK_ESCAPE),
        0xff50 => Some(VK_HOME),
        0xff51 => Some(VK_LEFT),
        0xff52 => Some(VK_UP),
        0xff53 => Some(VK_RIGHT),
        0xff54 => Some(VK_DOWN),
        0xff55 => Some(VK_PRIOR),
        0xff56 => Some(VK_NEXT),
        0xff57 => Some(VK_END),
        0xff61 => Some(VK_SNAPSHOT),
        0xff63 => Some(VK_INSERT),
        0xff67 => Some(VK_APPS),
        0xff7f => Some(VK_NUMLOCK),
        0xff8d => Some(VK_RETURN),
        0xffaa => Some(VK_MULTIPLY),
        0xffab => Some(VK_ADD),
        0xffad => Some(VK_SUBTRACT),
        0xffae => Some(VK_DECIMAL),
        0xffaf => Some(VK_DIVIDE),
        0xffb0..=0xffb9 => Some(VK_NUMPAD0 + (keysym - 0xffb0) as u16),
        0xffe1 | 0xffe2 => Some(VK_SHIFT),
        0xffe3 | 0xffe4 => Some(VK_CONTROL),
        0xffe5 => Some(VK_CAPITAL),
        0xffe7..=0xffea => Some(VK_MENU),
        0xffeb | 0xffec => Some(VK_LWIN),
        0xffff => Some(VK_DELETE),
        0xffbe..=0xffc9 => Some(VK_F1 + (keysym - 0xffbe) as u16),
        0xffca..=0xffd5 => Some(VK_F13 + (keysym - 0xffca) as u16),
        _ => None,
    };
    if let Some(vk) = special {
        return Some((vk, false));
    }

    // 可打印 ASCII：用当前键盘布局的 VkKeyScanW 换算。
    if (0x20..=0x7e).contains(&keysym) {
        let scan = unsafe { VkKeyScanW(keysym as u16) };
        if scan != -1 {
            let vk = (scan as u16) & 0xff;
            let shift_state = ((scan as u16) >> 8) & 0xff;
            return Some((vk, shift_state & 1 != 0));
        }
    }
    None
}

fn mouse_input(flags: u32, dx: i32, dy: i32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn key_input(vk: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode_input(unit: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_input(inputs: &[INPUT]) -> Result<()> {
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent != inputs.len() as u32 {
        bail!("SendInput 只发送了 {sent}/{} 个事件", inputs.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_mouse_to_selected_monitor_on_virtual_desktop() {
        // 单显示器：等价于全屏 0..65535。
        assert_eq!(
            normalize_to_virtual(0.0, 0.0, 0, 0, 1920, 1080, 0, 0, 1920, 1080),
            (0, 0)
        );
        assert_eq!(
            normalize_to_virtual(1.0, 1.0, 0, 0, 1920, 1080, 0, 0, 1920, 1080),
            (65535, 65535)
        );
        assert_eq!(
            normalize_to_virtual(0.5, 0.5, 0, 0, 1920, 1080, 0, 0, 1920, 1080),
            (32768, 32768)
        );
        // 双显示器（右侧 1920x1080 为第二屏）：坐标应落在虚拟桌面右半区。
        let (nx, ny) = normalize_to_virtual(0.0, 0.0, 1920, 0, 1920, 1080, 0, 0, 3840, 1080);
        assert_eq!(nx, 32776);
        assert_eq!(ny, 0);
        let (nx, ny) = normalize_to_virtual(1.0, 1.0, 1920, 0, 1920, 1080, 0, 0, 3840, 1080);
        assert_eq!(nx, 65535);
        assert_eq!(ny, 65535);
        let (nx, ny) = normalize_to_virtual(0.5, 0.5, 1920, 0, 1920, 1080, 0, 0, 3840, 1080);
        assert!((49000..49300).contains(&nx), "nx={nx}");
        assert!((32600..32900).contains(&ny), "ny={ny}");
        // 负坐标虚拟桌面（左侧副屏）：-1920..0 + 主屏 0..1920。
        let (nx, ny) = normalize_to_virtual(0.0, 0.5, -1920, 0, 1920, 1080, -1920, 0, 3840, 1080);
        assert_eq!(nx, 0);
        assert!((32600..32900).contains(&ny), "ny={ny}");
    }

    #[test]
    fn maps_ascii_and_special_keysyms() {
        assert_eq!(keysym_to_vk(0x0061), Some((0x41, false))); // a → VK_A
        assert_eq!(keysym_to_vk(0x0041), Some((0x41, true))); // A → Shift + VK_A
        assert_eq!(keysym_to_vk(0xff08), Some((VK_BACK, false)));
        assert_eq!(keysym_to_vk(0xff0d), Some((VK_RETURN, false)));
        assert_eq!(keysym_to_vk(0xffe3), Some((VK_CONTROL, false)));
        assert_eq!(keysym_to_vk(0xffeb), Some((VK_LWIN, false)));
        assert_eq!(keysym_to_vk(0xffff), Some((VK_DELETE, false)));
        assert_eq!(keysym_to_vk(0x2603), None);
    }

    #[test]
    fn maps_extended_keysyms_and_unicode_units() {
        assert_eq!(keysym_to_vk(0xffe5), Some((VK_CAPITAL, false)));
        assert_eq!(keysym_to_vk(0xff7f), Some((VK_NUMLOCK, false)));
        assert_eq!(keysym_to_vk(0xff14), Some((VK_SCROLL, false)));
        assert_eq!(keysym_to_vk(0xff61), Some((VK_SNAPSHOT, false)));
        assert_eq!(keysym_to_vk(0xff13), Some((VK_PAUSE, false)));
        assert_eq!(keysym_to_vk(0xff67), Some((VK_APPS, false)));
        assert_eq!(keysym_to_vk(0xffb0), Some((VK_NUMPAD0, false)));
        assert_eq!(keysym_to_vk(0xffb5), Some((VK_NUMPAD0 + 5, false)));
        assert_eq!(keysym_to_vk(0xffb9), Some((VK_NUMPAD0 + 9, false)));
        assert_eq!(keysym_to_vk(0xffae), Some((VK_DECIMAL, false)));
        assert_eq!(keysym_to_vk(0xffaf), Some((VK_DIVIDE, false)));
        assert_eq!(keysym_to_vk(0xffaa), Some((VK_MULTIPLY, false)));
        assert_eq!(keysym_to_vk(0xffad), Some((VK_SUBTRACT, false)));
        assert_eq!(keysym_to_vk(0xffab), Some((VK_ADD, false)));
        assert_eq!(keysym_to_vk(0xffca), Some((VK_F13, false)));
        assert_eq!(keysym_to_vk(0xffd5), Some((0x87, false)));
        assert_eq!(unicode_units_from_keysym(0x0061), None);
        assert_eq!(
            unicode_units_from_keysym(0x0100_0000 + '你' as u32),
            Some(vec![0x4F60])
        );
        assert_eq!(
            unicode_units_from_keysym(0x0100_0000 + 0x1F600),
            Some(vec![0xD83D, 0xDE00])
        );
        assert_eq!(unicode_units_from_keysym(0x0100_0000 + 0x0a), None);
        assert_eq!(
            unicode_units_from_keysym(0x0110_0000),
            Some(vec![0xDBC0, 0xDC00])
        );
        assert_eq!(unicode_units_from_keysym(0x0111_0000), None);
    }

    #[test]
    fn mouse_move_updates_cursor_position() {
        let input = WindowsInput::new().expect("初始化输入注入失败");
        let (w, h) = input.screen_size();
        let before = WindowsInput::cursor_position().expect("读取鼠标位置失败");
        input
            .apply_input(&InputEvent::MouseMove { x: 0.5, y: 0.5 })
            .expect("注入鼠标移动失败");
        let (x, y) = WindowsInput::cursor_position().expect("读取鼠标位置失败");
        assert!((x - w / 2).abs() <= 2, "x={x} 期望约 {}", w / 2);
        assert!((y - h / 2).abs() <= 2, "y={y} 期望约 {}", h / 2);
        // 恢复原位置，避免测试影响桌面。
        let rx = (before.0 as f64 / w as f64).clamp(0.0, 1.0);
        let ry = (before.1 as f64 / h as f64).clamp(0.0, 1.0);
        let _ = input.apply_input(&InputEvent::MouseMove { x: rx, y: ry });
    }

    #[test]
    #[ignore = "需要交互式桌面；手动运行以验证远程应用点击前台激活"]
    fn window_click_forces_foreground() {
        use std::process::Command;
        use std::time::Duration;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetForegroundWindow, PostMessageW, WM_CLOSE,
        };

        fn wide(value: &str) -> Vec<u16> {
            value.encode_utf16().chain(std::iter::once(0)).collect()
        }

        let mut target_child = Command::new("notepad.exe")
            .spawn()
            .expect("启动 Notepad 失败");
        std::thread::sleep(Duration::from_secs(2));
        let class = wide("Notepad");
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        assert!(!hwnd.is_null(), "找不到 Notepad 窗口");
        // 再启动一个记事本并让它成为前台窗口，验证点击能把目标窗口从后台拉回前台。
        let mut background_child = Command::new("notepad.exe")
            .spawn()
            .expect("启动第二个 Notepad 失败");
        std::thread::sleep(Duration::from_secs(2));
        let background = unsafe { GetForegroundWindow() };
        assert_ne!(background, hwnd, "第二个窗口没有成为前台");
        post_window_mouse(
            hwnd as isize,
            WindowMouseEvent::LeftDown,
            0.5,
            0.5,
            800,
            600,
        )
        .expect("投递窗口点击失败");
        post_window_mouse(hwnd as isize, WindowMouseEvent::LeftUp, 0.5, 0.5, 800, 600)
            .expect("投递窗口释放失败");
        std::thread::sleep(Duration::from_millis(300));
        let foreground = unsafe { GetForegroundWindow() };
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        let _ = target_child.kill();
        let _ = target_child.wait();
        let _ = background_child.kill();
        let _ = background_child.wait();
        assert_eq!(foreground, hwnd, "点击后 Notepad 未成为前台窗口");
    }

    #[test]
    fn maps_mouse_buttons_including_side_buttons() {
        assert_eq!(mouse_button_flags(1, true), Some((MOUSEEVENTF_LEFTDOWN, 0)));
        assert_eq!(
            mouse_button_flags(2, false),
            Some((MOUSEEVENTF_MIDDLEUP, 0))
        );
        assert_eq!(
            mouse_button_flags(3, true),
            Some((MOUSEEVENTF_RIGHTDOWN, 0))
        );
        assert_eq!(
            mouse_button_flags(4, true),
            Some((MOUSEEVENTF_XDOWN, XBUTTON_BACK))
        );
        assert_eq!(
            mouse_button_flags(4, false),
            Some((MOUSEEVENTF_XUP, XBUTTON_BACK))
        );
        assert_eq!(
            mouse_button_flags(5, true),
            Some((MOUSEEVENTF_XDOWN, XBUTTON_FORWARD))
        );
        assert_eq!(
            mouse_button_flags(5, false),
            Some((MOUSEEVENTF_XUP, XBUTTON_FORWARD))
        );
        assert_eq!(mouse_button_flags(0, true), None);
        assert_eq!(mouse_button_flags(9, false), None);
    }

    #[test]
    fn touch_input_maps_phases_and_monitor_pixels() {
        assert_eq!(
            touch_pointer_flags(TouchPhase::Down),
            POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
        );
        assert_eq!(
            touch_pointer_flags(TouchPhase::Move),
            POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
        );
        assert_eq!(touch_pointer_flags(TouchPhase::Up), POINTER_FLAG_UP);
        assert_eq!(
            touch_pointer_flags(TouchPhase::Cancel),
            POINTER_FLAG_UP | POINTER_FLAG_CANCELED
        );

        let input = WindowsInput::new().expect("初始化输入注入失败");
        assert_eq!(
            input.pixel_from_normalized(0.0, 0.0),
            (input.left, input.top)
        );
        assert_eq!(
            input.pixel_from_normalized(1.0, 1.0),
            (input.left + input.width - 1, input.top + input.height - 1)
        );
        let err = input
            .apply_input(&InputEvent::Touch {
                id: 10,
                phase: TouchPhase::Down,
                x: 0.5,
                y: 0.5,
            })
            .unwrap_err();
        assert!(err.to_string().contains("越界"), "{err}");
    }

    #[test]
    fn wheel_notches_map_to_windows_delta() {
        assert_eq!(wheel_delta(1.0), 120);
        assert_eq!(wheel_delta(-1.0), -120);
        assert_eq!(wheel_delta(0.0), 0);
        assert_eq!(wheel_delta(2.5), 300);
        assert_eq!(wheel_delta(100.0), 1200, "异常大增量应被钳制");
        assert_eq!(wheel_delta(-100.0), -1200);
    }

    #[test]
    fn window_key_lparam_marks_keyup_and_scan_code() {
        let down = window_key_lparam(0x41, true);
        let up = window_key_lparam(0x41, false);
        assert_eq!(down & 0xffff, 1);
        assert_eq!(up & 0xffff, 1);
        assert_eq!(up & (1 << 30), 1 << 30);
        assert_eq!(up & (1 << 31), 1 << 31);
        assert_ne!((down >> 16) & 0xff, 0, "应包含扫描码");
    }
}
