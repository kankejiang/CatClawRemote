//! Windows 显示器管理（T3.4）：枚举物理显示器、选择捕获目标、读取 DPI 缩放，
//! 并在进程启动早期启用 Per-Monitor V2 DPI 感知，保证捕获与输入坐标均使用物理像素。

use anyhow::{bail, Result};
use std::sync::Once;
use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW, HDC, HMONITOR,
    MONITORINFOEXW,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, IsIconic, IsWindowVisible,
    SetProcessDPIAware, MONITORINFOF_PRIMARY,
};

static DPI_AWARENESS: Once = Once::new();

/// 启用进程级 Per-Monitor V2 DPI 感知（Win10 1703+），失败时回退旧的系统级 DPI 感知。
///
/// 必须在创建任何窗口或读取显示器几何之前调用；重复调用无副作用。
pub fn ensure_process_dpi_awareness() {
    DPI_AWARENESS.call_once(|| unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            let _ = SetProcessDPIAware();
        }
    });
}

/// 物理显示器信息（几何坐标均为物理像素）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    /// 0 起始的枚举序号（排序后：主显示器优先，其次按虚拟桌面位置 / 设备名排序）。
    pub index: usize,
    /// 显示设备名，如 `\\.\DISPLAY1`。
    pub device_name: String,
    /// 显示器/适配器友好名称（来自 `EnumDisplayDevicesW`，获取失败时为“显示器”）。
    pub friendly_name: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
    pub dpi_x: u32,
    pub dpi_y: u32,
}

impl MonitorInfo {
    /// 显示器在虚拟桌面中的物理像素矩形 `(left, top, width, height)`。
    pub fn rect(&self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.width, self.height)
    }

    /// 显示器中心点（虚拟桌面坐标），用于 `MonitorFromPoint` 反查显示器句柄。
    pub fn center(&self) -> (i32, i32) {
        (self.left + self.width / 2, self.top + self.height / 2)
    }

    /// 相对 96 DPI 的缩放百分比（四舍五入，如 96→100、144→150）。
    pub fn scale_percent(&self) -> u32 {
        scale_percent_for_dpi(self.dpi_x)
    }

    /// 单行摘要：`#1 显示器 (\\.\DISPLAY1) 1920x1080 @ (0,0) [主显示器] DPI 96 (100%)`。
    pub fn summary(&self) -> String {
        let mut tag = String::new();
        if self.primary {
            tag.push_str(" [主显示器]");
        }
        format!(
            "#{} {} ({}) {}x{} @ ({},{}){} DPI {} ({}%)",
            self.index + 1,
            self.friendly_name,
            self.device_name,
            self.width,
            self.height,
            self.left,
            self.top,
            tag,
            self.dpi_x,
            self.scale_percent()
        )
    }
}

fn scale_percent_for_dpi(dpi: u32) -> u32 {
    ((dpi as f64) * 100.0 / 96.0).round() as u32
}

/// 显示器选择方式：主显示器或 0 起始序号（命令行使用 1 起始编号）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MonitorSelector {
    #[default]
    Primary,
    Index(usize),
}

impl MonitorSelector {
    /// 解析 `--monitor` 取值：`primary`（不区分大小写）或从 1 开始的显示器编号（可带 `#`）。
    pub fn parse(value: &str) -> Result<Self> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            bail!("显示器选择不能为空（使用 primary 或编号，例如 2）");
        }
        if trimmed.eq_ignore_ascii_case("primary") {
            return Ok(Self::Primary);
        }
        let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
        let number: usize = digits.parse().map_err(|_| {
            anyhow::anyhow!("无效的显示器选择 `{value}`（使用 primary 或编号，例如 2）")
        })?;
        if number == 0 {
            bail!("显示器编号从 1 开始（使用 --list-monitors 查看）");
        }
        Ok(Self::Index(number - 1))
    }
}

impl std::fmt::Display for MonitorSelector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Primary => f.write_str("primary"),
            Self::Index(index) => write!(f, "#{}", index.saturating_add(1)),
        }
    }
}

/// 枚举当前所有显示器（物理像素 + DPI），主显示器排在最前。
pub fn enumerate_monitors() -> Result<Vec<MonitorInfo>> {
    ensure_process_dpi_awareness();
    let mut handles: Vec<HMONITOR> = Vec::new();
    let ok = unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null::<RECT>(),
            Some(enum_monitor_proc),
            (&mut handles as *mut Vec<HMONITOR>) as LPARAM,
        )
    };
    if ok == 0 {
        bail!(
            "EnumDisplayMonitors 失败: {}",
            std::io::Error::last_os_error()
        );
    }
    let mut monitors = Vec::with_capacity(handles.len());
    for handle in handles {
        match query_monitor(handle) {
            Some(monitor) => monitors.push(monitor),
            None => tracing::debug!("读取显示器信息失败，跳过该显示器"),
        }
    }
    if monitors.is_empty() {
        bail!("未发现可用显示器（可能缺少交互式桌面会话）");
    }
    // 主显示器优先，其余按虚拟桌面坐标与设备名稳定排序。
    monitors.sort_by(|a, b| {
        (!a.primary, a.left, a.top, &a.device_name).cmp(&(
            !b.primary,
            b.left,
            b.top,
            &b.device_name,
        ))
    });
    for (index, monitor) in monitors.iter_mut().enumerate() {
        monitor.index = index;
    }
    Ok(monitors)
}

/// 按选择器挑出目标显示器；编号越界时列出当前可用显示器。
pub fn select_monitor(monitors: &[MonitorInfo], selector: &MonitorSelector) -> Result<MonitorInfo> {
    if monitors.is_empty() {
        bail!("未发现可用显示器");
    }
    match selector {
        MonitorSelector::Primary => Ok(monitors
            .iter()
            .find(|monitor| monitor.primary)
            .unwrap_or(&monitors[0])
            .clone()),
        MonitorSelector::Index(index) => monitors.get(*index).cloned().ok_or_else(|| {
            anyhow::anyhow!(
                "显示器编号 #{} 不存在（当前可用: {}）",
                index.saturating_add(1),
                format_monitor_list(monitors)
            )
        }),
    }
}

/// 可远程捕获的顶层窗口摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub index: u8,
    pub title: String,
    pub width: u16,
    pub height: u16,
    pub hwnd: isize,
}

/// 枚举可见、非最小化、有标题的顶层窗口（最多 32 个，用于远程应用）。
pub fn enumerate_windows() -> Vec<WindowInfo> {
    ensure_process_dpi_awareness();
    let mut found: Vec<(isize, String, i32, i32)> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_window_proc),
            &mut found as *mut Vec<(isize, String, i32, i32)> as LPARAM,
        );
    }
    found.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    found
        .into_iter()
        .take(32)
        .enumerate()
        .filter_map(|(index, (hwnd, title, width, height))| {
            Some(WindowInfo {
                index: u8::try_from(index).ok()?,
                title,
                width: u16::try_from(width).ok()?,
                height: u16::try_from(height).ok()?,
                hwnd,
            })
        })
        .collect()
}

unsafe extern "system" fn enum_window_proc(hwnd: *mut core::ffi::c_void, lparam: LPARAM) -> i32 {
    if unsafe { IsWindowVisible(hwnd) } == 0 || unsafe { IsIconic(hwnd) } != 0 {
        return 1;
    }
    let mut buffer = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    if len <= 0 {
        return 1;
    }
    let title = String::from_utf16_lossy(&buffer[..len as usize])
        .trim()
        .to_string();
    if title.is_empty() {
        return 1;
    }
    let mut class_buffer = [0u16; 128];
    let class_len =
        unsafe { GetClassNameW(hwnd, class_buffer.as_mut_ptr(), class_buffer.len() as i32) };
    let class = String::from_utf16_lossy(&class_buffer[..class_len.max(0) as usize]);
    if matches!(
        class.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "ApplicationFrameWindow"
    ) {
        return 1;
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return 1;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width < 80 || height < 60 {
        return 1;
    }
    let list = unsafe { &mut *(lparam as *mut Vec<(isize, String, i32, i32)>) };
    list.push((hwnd as isize, title, width, height));
    1
}

/// 枚举并选择目标显示器（内部已确保 DPI 感知）。
pub fn resolve_monitor(selector: &MonitorSelector) -> Result<MonitorInfo> {
    let monitors = enumerate_monitors()?;
    select_monitor(&monitors, selector)
}

/// 把显示器列表格式化为单行说明（用于错误消息与日志）。
pub fn format_monitor_list(monitors: &[MonitorInfo]) -> String {
    monitors
        .iter()
        .map(MonitorInfo::summary)
        .collect::<Vec<_>>()
        .join("; ")
}

unsafe extern "system" fn enum_monitor_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> windows_sys::core::BOOL {
    // SAFETY: lparam 指向 `enumerate_monitors` 栈上的 Vec，回调在该调用返回前同步执行。
    let handles = &mut *(lparam as *mut Vec<HMONITOR>);
    handles.push(hmonitor);
    1
}

fn query_monitor(handle: HMONITOR) -> Option<MonitorInfo> {
    let mut info = MONITORINFOEXW {
        monitorInfo: windows_sys::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let ok = unsafe {
        GetMonitorInfoW(
            handle,
            (&mut info as *mut MONITORINFOEXW)
                .cast::<windows_sys::Win32::Graphics::Gdi::MONITORINFO>(),
        )
    };
    if ok == 0 {
        return None;
    }
    let rect = info.monitorInfo.rcMonitor;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return None;
    }
    let device_name = wide_to_string(&info.szDevice);
    let friendly_name = query_friendly_name(&device_name).unwrap_or_else(|| "显示器".to_string());
    let (dpi_x, dpi_y) = query_monitor_dpi(handle);
    Some(MonitorInfo {
        index: 0,
        device_name,
        friendly_name,
        left: rect.left,
        top: rect.top,
        width,
        height,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        dpi_x,
        dpi_y,
    })
}

fn query_monitor_dpi(handle: HMONITOR) -> (u32, u32) {
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let hr = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    if hr != 0 || dpi_x == 0 || dpi_y == 0 {
        tracing::debug!(hr, "GetDpiForMonitor 失败，按 96 DPI 处理");
        return (96, 96);
    }
    (dpi_x, dpi_y)
}

fn query_friendly_name(device_name: &str) -> Option<String> {
    let wide = to_wide(device_name);
    let mut dd = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplayDevicesW(wide.as_ptr(), 0, &mut dd, 0) };
    if ok == 0 {
        return None;
    }
    let name = wide_to_string(&dd.DeviceString);
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_to_string(buffer: &[u16]) -> String {
    let len = buffer
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_monitor(
        index: usize,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        primary: bool,
        dpi: u32,
    ) -> MonitorInfo {
        MonitorInfo {
            index,
            device_name: format!("\\\\.\\DISPLAY{}", index + 1),
            friendly_name: format!("Monitor {}", index + 1),
            left,
            top,
            width,
            height,
            primary,
            dpi_x: dpi,
            dpi_y: dpi,
        }
    }

    #[test]
    fn parses_monitor_selector() {
        assert_eq!(
            MonitorSelector::parse("primary").unwrap(),
            MonitorSelector::Primary
        );
        assert_eq!(
            MonitorSelector::parse(" PRIMARY ").unwrap(),
            MonitorSelector::Primary
        );
        assert_eq!(
            MonitorSelector::parse("2").unwrap(),
            MonitorSelector::Index(1)
        );
        assert_eq!(
            MonitorSelector::parse("#3").unwrap(),
            MonitorSelector::Index(2)
        );
        assert!(MonitorSelector::parse("0").is_err());
        assert!(MonitorSelector::parse("").is_err());
        assert!(MonitorSelector::parse("screen-b").is_err());
        assert_eq!(MonitorSelector::Primary.to_string(), "primary");
        assert_eq!(MonitorSelector::Index(1).to_string(), "#2");
    }

    #[test]
    fn selects_primary_and_indexed_monitors() {
        let monitors = vec![
            synthetic_monitor(0, 0, 0, 1920, 1080, true, 96),
            synthetic_monitor(1, 1920, 0, 2560, 1440, false, 144),
        ];
        let primary = select_monitor(&monitors, &MonitorSelector::Primary).unwrap();
        assert_eq!(primary.device_name, "\\\\.\\DISPLAY1");
        assert!(primary.primary);
        let secondary = select_monitor(&monitors, &MonitorSelector::Index(1)).unwrap();
        assert_eq!(secondary.device_name, "\\\\.\\DISPLAY2");
        assert_eq!(secondary.scale_percent(), 150);
        let err = select_monitor(&monitors, &MonitorSelector::Index(2)).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("#3 不存在"), "unexpected error: {text}");
        assert!(text.contains("\\\\.\\DISPLAY1"));
    }

    #[test]
    fn computes_scale_percentage_from_dpi() {
        assert_eq!(scale_percent_for_dpi(96), 100);
        assert_eq!(scale_percent_for_dpi(120), 125);
        assert_eq!(scale_percent_for_dpi(144), 150);
        assert_eq!(scale_percent_for_dpi(168), 175);
        assert_eq!(scale_percent_for_dpi(192), 200);
    }

    #[test]
    fn enumerates_monitors_with_valid_geometry() {
        let monitors = enumerate_monitors().expect("枚举显示器失败");
        assert!(!monitors.is_empty(), "至少应枚举到一个显示器");
        assert!(
            monitors.iter().any(|m| m.primary),
            "应存在主显示器: {monitors:?}"
        );
        assert!(monitors[0].primary, "排序后主显示器应位于 #1");
        for (index, monitor) in monitors.iter().enumerate() {
            assert_eq!(monitor.index, index);
            assert!(monitor.width > 0 && monitor.height > 0, "{monitor:?}");
            assert!(!monitor.device_name.is_empty(), "{monitor:?}");
            assert!(monitor.dpi_x >= 48 && monitor.dpi_x <= 960, "{monitor:?}");
            assert!(monitor.dpi_y >= 48 && monitor.dpi_y <= 960, "{monitor:?}");
            assert!(monitor.summary().contains(&format!("#{}", index + 1)));
        }
    }
}
