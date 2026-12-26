//! Windows 屏幕捕获：优先 `Windows.Graphics.Capture`（WGC + D3D11 纹理帧池），
//! 初始化失败时自动回退 GDI BitBlt + GetDIBits；支持选择任意已枚举显示器（T3.4）。

use crate::display::{ensure_process_dpi_awareness, resolve_monitor, MonitorInfo, MonitorSelector};
use anyhow::{anyhow, bail, Context, Result};
use mz_core::image::RgbImage;
use std::ptr::null_mut;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{factory, IInspectable, Interface};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::System::Threading::AttachThreadInput;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, DrawIconEx, GetClientRect, GetCursorInfo, GetForegroundWindow, GetIconInfo,
    GetWindowRect, GetWindowThreadProcessId, IsWindow, SetForegroundWindow, SetWindowPos,
    ShowWindow, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, HWND_TOP, ICONINFO, PW_RENDERFULLCONTENT,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE,
};
/// 已初始化的屏幕捕获上下文（默认主显示器，可通过 [`WindowsScreen::new_for_monitor`] 选择）。
///
/// 优先使用 Windows.Graphics.Capture（WGC + D3D11，独立捕获线程），初始化失败时回退 GDI。
/// 按顺序调用即可（异步任务内独占使用）。
pub struct WindowsScreen {
    width: u16,
    height: u16,
    monitor: MonitorInfo,
    backend: CaptureBackend,
    window_hwnd: Option<isize>,
    window_uses_client_rect: bool,
}

// GDI 句柄不标记 Send；这里保证只由持有它的单一异步任务按序访问。
unsafe impl Send for WindowsScreen {}

enum CaptureBackend {
    Wgc(WgcCapture),
    Gdi(GdiCapture),
    Window(WindowGdiCapture),
}

impl WindowsScreen {
    /// 捕获主显示器（等价于 `new_for_monitor(&MonitorSelector::Primary)`）。
    pub fn new() -> Result<Self> {
        Self::new_for_monitor(&MonitorSelector::Primary)
    }

    /// 捕获指定显示器（按 [`MonitorSelector`] 解析并启用 Per-Monitor V2 DPI 感知）。
    pub fn new_for_monitor(selector: &MonitorSelector) -> Result<Self> {
        ensure_process_dpi_awareness();
        let monitor = resolve_monitor(selector).context("选择捕获显示器失败")?;
        match WgcCapture::new(&monitor) {
            Ok(wgc) => {
                let (width, height) = wgc.size();
                tracing::info!(
                    monitor = %monitor.summary(),
                    width,
                    height,
                    "屏幕捕获后端: Windows.Graphics.Capture"
                );
                Ok(Self {
                    width,
                    height,
                    monitor,
                    backend: CaptureBackend::Wgc(wgc),
                    window_hwnd: None,
                    window_uses_client_rect: false,
                })
            }
            Err(err) => {
                tracing::warn!(
                    error = %format!("{err:#}"),
                    monitor = %monitor.summary(),
                    "Windows.Graphics.Capture 初始化失败，回退 GDI 截屏"
                );
                let gdi = GdiCapture::new(&monitor)?;
                let (width, height) = gdi.size();
                tracing::info!(
                    monitor = %monitor.summary(),
                    width,
                    height,
                    "屏幕捕获后端: GDI BitBlt"
                );
                Ok(Self {
                    width,
                    height,
                    monitor,
                    backend: CaptureBackend::Gdi(gdi),
                    window_hwnd: None,
                    window_uses_client_rect: false,
                })
            }
        }
    }

    /// 当前捕获的显示器信息（布局、DPI 等）。
    pub fn monitor(&self) -> &MonitorInfo {
        &self.monitor
    }

    pub fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// 当前生效的捕获后端名称：`"wgc"` 或 `"gdi"`。
    pub fn backend(&self) -> &'static str {
        match self.backend {
            CaptureBackend::Wgc(_) => "wgc",
            CaptureBackend::Gdi(_) => "gdi",
            CaptureBackend::Window(_) => "window",
        }
    }

    /// 热切换到另一块显示器：重建捕获后端并更新尺寸/显示器信息。
    pub fn switch_monitor(&mut self, selector: &MonitorSelector) -> Result<()> {
        let replacement = Self::new_for_monitor(selector)?;
        *self = replacement;
        Ok(())
    }

    /// 捕获指定顶层窗口（PrintWindow，窗口需可见）。
    pub fn new_for_window(hwnd: isize) -> Result<Self> {
        ensure_process_dpi_awareness();
        unsafe {
            let window = hwnd as *mut core::ffi::c_void;
            ShowWindow(window, SW_RESTORE);
            SetWindowPos(
                window,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            BringWindowToTop(window);
            force_foreground(window);
        }
        let monitor =
            resolve_monitor(&MonitorSelector::Primary).context("解析窗口所在显示器失败")?;
        if let Ok(wgc) = WgcCapture::new_for_window(&monitor, hwnd) {
            let (width, height) = wgc.size();
            tracing::info!(hwnd, width, height, "屏幕捕获后端: Window WGC");
            return Ok(Self {
                width,
                height,
                monitor,
                backend: CaptureBackend::Wgc(wgc),
                window_hwnd: Some(hwnd),
                window_uses_client_rect: true,
            });
        }
        let capture = WindowGdiCapture::new(hwnd)?;
        let (width, height) = capture.size();
        tracing::info!(hwnd, width, height, "屏幕捕获后端: Window PrintWindow");
        Ok(Self {
            width,
            height,
            monitor,
            backend: CaptureBackend::Window(capture),
            window_hwnd: Some(hwnd),
            window_uses_client_rect: false,
        })
    }

    pub fn switch_window(&mut self, hwnd: isize) -> Result<()> {
        let replacement = Self::new_for_window(hwnd)?;
        *self = replacement;
        Ok(())
    }

    pub fn window_hwnd(&self) -> Option<isize> {
        self.window_hwnd
    }

    pub fn window_alive(&self) -> bool {
        self.window_hwnd.map_or(
            true,
            |hwnd| unsafe { IsWindow(hwnd as *mut core::ffi::c_void) } != 0,
        )
    }

    /// 窗口当前屏幕矩形（仅窗口捕获模式）；用于跟踪窗口移动后的输入映射。
    pub fn window_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let hwnd = self.window_hwnd?;
        let mut rect = windows_sys::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRect(hwnd as *mut core::ffi::c_void, &mut rect) } == 0 {
            return None;
        }
        Some((
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ))
    }

    /// 输入映射应使用的窗口矩形：WGC 捕获客户区，PrintWindow 捕获完整窗口。
    pub fn window_input_rect(&self) -> Option<(i32, i32, i32, i32)> {
        if !self.window_uses_client_rect {
            return self.window_rect();
        }
        let hwnd = self.window_hwnd?;
        window_client_rect(hwnd)
    }

    /// 本地光标模式下关闭视频帧内的光标合成（控制端会自己绘制）。
    pub fn set_cursor_composited(&mut self, enabled: bool) {
        match &mut self.backend {
            CaptureBackend::Wgc(wgc) => wgc.set_cursor_capture(enabled),
            CaptureBackend::Gdi(gdi) => gdi.draw_cursor = enabled,
            CaptureBackend::Window(_) => {}
        }
    }

    /// 抓取主屏幕并转换为 RGB24。
    pub fn capture(&mut self) -> Result<RgbImage> {
        match &mut self.backend {
            CaptureBackend::Wgc(wgc) => wgc.capture(),
            CaptureBackend::Gdi(gdi) => gdi.capture(),
            CaptureBackend::Window(window) => window.capture(),
        }
    }
}

type FrameReply = mpsc::SyncSender<Result<RgbImage>>;

fn window_client_rect(hwnd: isize) -> Option<(i32, i32, i32, i32)> {
    let window = hwnd as *mut core::ffi::c_void;
    let mut rect = windows_sys::Win32::Foundation::RECT::default();
    if unsafe { GetClientRect(window, &mut rect) } == 0 {
        return None;
    }
    let mut origin = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    if unsafe { ClientToScreen(window, &mut origin) } == 0 {
        return None;
    }
    Some((
        origin.x,
        origin.y,
        rect.right - rect.left,
        rect.bottom - rect.top,
    ))
}

unsafe fn force_foreground(window: *mut core::ffi::c_void) {
    let foreground = unsafe { GetForegroundWindow() };
    let foreground_thread = if foreground.is_null() {
        0
    } else {
        unsafe { GetWindowThreadProcessId(foreground, std::ptr::null_mut()) }
    };
    let target_thread = unsafe { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
    let attached =
        if foreground_thread != 0 && target_thread != 0 && foreground_thread != target_thread {
            (unsafe { AttachThreadInput(foreground_thread, target_thread, 1) }) != 0
        } else {
            false
        };
    unsafe {
        let _ = SetForegroundWindow(window);
    }
    if attached {
        unsafe {
            AttachThreadInput(foreground_thread, target_thread, 0);
        }
    }
}

enum WgcRequest {
    Capture(FrameReply),
    SetCursorCapture(bool),
}

/// Windows.Graphics.Capture 捕获控制器：所有 WinRT/D3D11 对象都留在专属线程内创建与释放，
/// 保证 COM 单元与驱动资源在退出时按序清理。
struct WgcCapture {
    width: u16,
    height: u16,
    requests: Option<mpsc::SyncSender<WgcRequest>>,
    join: Option<JoinHandle<()>>,
}

impl WgcCapture {
    fn new(monitor: &MonitorInfo) -> Result<Self> {
        Self::spawn(monitor, None)
    }

    fn new_for_window(monitor: &MonitorInfo, hwnd: isize) -> Result<Self> {
        Self::spawn(monitor, Some(hwnd))
    }

    fn spawn(monitor: &MonitorInfo, window: Option<isize>) -> Result<Self> {
        let (request_tx, request_rx) = mpsc::sync_channel::<WgcRequest>(1);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(u16, u16), String>>(1);
        let monitor = monitor.clone();
        let join = std::thread::Builder::new()
            .name("mz-win-wgc".to_string())
            .spawn(move || wgc_worker(&monitor, window, request_rx, ready_tx))
            .context("启动 WGC 捕获线程失败")?;
        match ready_rx.recv() {
            Ok(Ok((width, height))) => Ok(Self {
                width,
                height,
                requests: Some(request_tx),
                join: Some(join),
            }),
            Ok(Err(message)) => {
                let _ = join.join();
                Err(anyhow!(message))
            }
            Err(_) => {
                let _ = join.join();
                Err(anyhow!("WGC 捕获线程初始化中断"))
            }
        }
    }

    fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn capture(&mut self) -> Result<RgbImage> {
        let requests = self.requests.as_ref().context("WGC 捕获线程已关闭")?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        requests
            .send(WgcRequest::Capture(reply_tx))
            .context("发送 WGC 捕获请求失败")?;
        reply_rx.recv().context("WGC 捕获线程已退出")?
    }

    fn set_cursor_capture(&self, enabled: bool) {
        if let Some(requests) = &self.requests {
            let _ = requests.send(WgcRequest::SetCursorCapture(enabled));
        }
    }
}

impl Drop for WgcCapture {
    fn drop(&mut self) {
        // 关闭请求通道并等待捕获线程完成 WGC/D3D11 清理（含 CoUninitialize）。
        self.requests.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn wgc_worker(
    monitor: &MonitorInfo,
    window: Option<isize>,
    requests: mpsc::Receiver<WgcRequest>,
    ready: mpsc::SyncSender<Result<(u16, u16), String>>,
) {
    let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let mut worker = match WgcWorker::new_with_target(monitor, window) {
        Ok(worker) => worker,
        Err(err) => {
            let _ = ready.send(Err(format!("{err:#}")));
            if com_initialized {
                unsafe { CoUninitialize() };
            }
            return;
        }
    };
    if ready.send(Ok(worker.size())).is_err() {
        drop(worker);
        if com_initialized {
            unsafe { CoUninitialize() };
        }
        return;
    }
    while let Ok(request) = requests.recv() {
        match request {
            WgcRequest::Capture(reply) => {
                let result = worker.capture();
                if reply.send(result).is_err() {
                    tracing::debug!("WGC 捕获结果无人接收");
                }
            }
            WgcRequest::SetCursorCapture(enabled) => {
                worker.set_cursor_capture(enabled);
            }
        }
    }
    drop(worker);
    if com_initialized {
        unsafe { CoUninitialize() };
    }
}

struct FrameSlot {
    frame: Option<Direct3D11CaptureFrame>,
}

struct FrameShared {
    slot: Mutex<FrameSlot>,
    condvar: Condvar,
}

/// Windows.Graphics.Capture 显示器捕获（D3D11 帧池 + 暂存纹理回读）。
struct WgcWorker {
    context: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    frame_token: i64,
    shared: Arc<FrameShared>,
    staging: ID3D11Texture2D,
    width: u16,
    height: u16,
    /// 最近一帧的 RGB 结果；桌面静止、没有新帧时复用。
    last_rgb: Option<RgbImage>,
}

impl WgcWorker {
    fn new_with_target(monitor_info: &MonitorInfo, window: Option<isize>) -> Result<Self> {
        let (device, context) = create_d3d11_device()?;
        let winrt_device: IDirect3DDevice = {
            let dxgi_device: IDXGIDevice = device.cast().context("获取 IDXGIDevice 失败")?;
            let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
                .context("创建 WinRT Direct3D11 设备失败")?;
            inspectable.cast().context("转换为 IDirect3DDevice 失败")?
        };
        let interop: IGraphicsCaptureItemInterop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .context("激活 GraphicsCaptureItem 工厂失败")?;
        let item: GraphicsCaptureItem = if let Some(hwnd) = window {
            unsafe { interop.CreateForWindow(HWND(hwnd as *mut core::ffi::c_void)) }
                .with_context(|| format!("创建窗口捕获项失败: hwnd={hwnd}"))?
        } else {
            let (center_x, center_y) = monitor_info.center();
            let monitor = unsafe {
                MonitorFromPoint(
                    POINT {
                        x: center_x,
                        y: center_y,
                    },
                    MONITOR_DEFAULTTONEAREST,
                )
            };
            if monitor.0.is_null() {
                bail!("获取显示器句柄失败: {}", monitor_info.summary());
            }
            unsafe { interop.CreateForMonitor(monitor) }.with_context(|| {
                format!(
                    "创建显示器捕获项失败（{}；可能缺少交互式桌面）",
                    monitor_info.summary()
                )
            })?
        };
        let size = item.Size().context("读取捕获项尺寸失败")?;
        if size.Width <= 0 || size.Height <= 0 {
            bail!("捕获项尺寸异常: {}x{}", size.Width, size.Height);
        }
        let width = u16::try_from(size.Width).context("屏幕宽度超出协议 u16 范围")?;
        let height = u16::try_from(size.Height).context("屏幕高度超出协议 u16 范围")?;

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .context("创建 Direct3D11CaptureFramePool 失败")?;
        let shared = Arc::new(FrameShared {
            slot: Mutex::new(FrameSlot { frame: None }),
            condvar: Condvar::new(),
        });
        let handler = TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new({
            let shared = Arc::clone(&shared);
            move |sender, _args| {
                let Ok(sender) = sender.ok() else {
                    return Ok(());
                };
                if let Ok(frame) = sender.TryGetNextFrame() {
                    let mut slot = shared.slot.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(old) = slot.frame.replace(frame) {
                        let _ = old.Close();
                    }
                    shared.condvar.notify_all();
                }
                Ok(())
            }
        });
        let frame_token = pool
            .FrameArrived(&handler)
            .context("注册 FrameArrived 失败")?;
        let session = pool
            .CreateCaptureSession(&item)
            .context("创建捕获会话失败")?;
        let _ = session.SetIsCursorCaptureEnabled(true);
        if let Err(err) = session.SetIsBorderRequired(false) {
            tracing::debug!(%err, "当前系统不支持关闭 WGC 捕获边框（忽略）");
        }
        session
            .StartCapture()
            .context("启动 Windows.Graphics.Capture 捕获失败")?;

        let staging = create_staging_texture(&device, width as u32, height as u32)
            .context("创建 D3D11 暂存纹理失败")?;
        keep_graphics_capture_module_loaded();
        Ok(Self {
            context,
            pool,
            session,
            frame_token,
            shared,
            staging,
            width,
            height,
            last_rgb: None,
        })
    }

    fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn take_frame(&self) -> Option<Direct3D11CaptureFrame> {
        let mut slot = self.shared.slot.lock().unwrap_or_else(|e| e.into_inner());
        slot.frame.take()
    }

    fn wait_first_frame(&self, timeout: Duration) -> Option<Direct3D11CaptureFrame> {
        let deadline = Instant::now() + timeout;
        let mut slot = self.shared.slot.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(frame) = slot.frame.take() {
                return Some(frame);
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let (guard, _) = self
                .shared
                .condvar
                .wait_timeout(slot, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            slot = guard;
        }
    }

    fn copy_frame(&self, frame: &Direct3D11CaptureFrame) -> Result<RgbImage> {
        let surface = frame.Surface().context("读取 WGC 帧表面失败")?;
        let access: IDirect3DDxgiInterfaceAccess = surface
            .cast()
            .context("获取 IDirect3DDxgiInterfaceAccess 失败")?;
        let texture: ID3D11Texture2D =
            unsafe { access.GetInterface() }.context("获取帧 ID3D11Texture2D 失败")?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        let width = self.width as usize;
        let height = self.height as usize;
        if desc.Width != width as u32 || desc.Height != height as u32 {
            bail!(
                "WGC 帧尺寸 {}x{} 与捕获尺寸 {width}x{height} 不一致",
                desc.Width,
                desc.Height
            );
        }
        unsafe { self.context.CopyResource(&self.staging, &texture) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .context("映射 D3D11 暂存纹理失败")?;
        let result = (|| -> Result<RgbImage> {
            if mapped.pData.is_null() {
                bail!("D3D11 暂存纹理映射返回空指针");
            }
            let row_pitch = mapped.RowPitch as usize;
            let row_bytes = width * 4;
            if row_pitch < row_bytes {
                bail!("D3D11 行跨度异常: pitch={row_pitch} < {row_bytes}");
            }
            let mut data = vec![0u8; width * height * 3];
            for y in 0..height {
                let src = unsafe {
                    std::slice::from_raw_parts(
                        (mapped.pData as *const u8).add(y * row_pitch),
                        row_bytes,
                    )
                };
                let dst_start = y * width * 3;
                let dst = &mut data[dst_start..dst_start + width * 3];
                for (px, out) in src
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst.as_chunks_mut::<3>().0.iter_mut())
                {
                    // B8G8R8A8_UNorm → RGB24。
                    out[0] = px[2];
                    out[1] = px[1];
                    out[2] = px[0];
                }
            }
            RgbImage::new(self.width, self.height, data)
        })();
        unsafe { self.context.Unmap(&self.staging, 0) };
        result
    }

    fn set_cursor_capture(&self, enabled: bool) {
        if let Err(err) = self.session.SetIsCursorCaptureEnabled(enabled) {
            tracing::debug!(%err, enabled, "切换 WGC 光标捕获失败");
        }
    }

    fn capture(&mut self) -> Result<RgbImage> {
        let mut frame = self.take_frame();
        if frame.is_none() && self.last_rgb.is_none() {
            frame = self.wait_first_frame(Duration::from_millis(1500));
        }
        if let Some(frame) = frame {
            let result = self.copy_frame(&frame);
            let _ = frame.Close();
            match result {
                Ok(image) => self.last_rgb = Some(image),
                Err(err) => {
                    if self.last_rgb.is_none() {
                        return Err(err);
                    }
                    tracing::warn!(error = %format!("{err:#}"), "WGC 帧转换失败，复用上一帧");
                }
            }
        }
        self.last_rgb
            .as_ref()
            .cloned()
            .context("Windows.Graphics.Capture 尚未产生任何画面")
    }
}

impl Drop for WgcWorker {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.frame_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let mut slot = self.shared.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(frame) = slot.frame.take() {
            let _ = frame.Close();
        }
    }
}

/// 让 `GraphicsCapture.dll` 常驻进程，直到进程退出才由系统卸载。
///
/// Windows 11 26100 上，若 WGC 对象全部释放后 `GraphicsCapture.dll` 被 FreeLibrary，而捕获
/// 会话遗留的系统线程/回调仍会执行该模块代码，进程退出阶段就会触发访问冲突。
fn keep_graphics_capture_module_loaded() {
    static MODULE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let _ = MODULE.get_or_init(|| unsafe {
        match LoadLibraryW(windows::core::w!("GraphicsCapture.dll")) {
            Ok(module) => module.0 as usize,
            Err(err) => {
                tracing::debug!(%err, "预加载 GraphicsCapture.dll 失败");
                0
            }
        }
    });
}

fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let feature_levels = [
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let result = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        match result {
            Ok(()) => {
                if let (Some(device), Some(context)) = (device, context) {
                    return Ok((device, context));
                }
            }
            Err(err) => {
                tracing::debug!(
                    driver = driver.0,
                    %err,
                    "D3D11CreateDevice 失败，尝试下一种驱动类型"
                );
            }
        }
    }
    bail!("创建 D3D11 设备失败（硬件与 WARP 均不可用）")
}

fn create_staging_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .context("CreateTexture2D(staging) 失败")?;
    texture.context("CreateTexture2D 未返回纹理")
}

/// GDI BitBlt + GetDIBits 捕获后端（WGC 不可用时的回退）。
struct GdiCapture {
    width: u16,
    height: u16,
    origin_x: i32,
    origin_y: i32,
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bgra: Vec<u8>,
    bmi: BITMAPINFO,
    draw_cursor: bool,
}

impl GdiCapture {
    fn new(monitor: &MonitorInfo) -> Result<Self> {
        let (origin_x, origin_y, width, height) = monitor.rect();
        if width <= 0 || height <= 0 {
            bail!("显示器尺寸异常: {width}x{height}（{}）", monitor.summary());
        }
        let width_u16 = u16::try_from(width).context("屏幕宽度超出协议 u16 范围")?;
        let height_u16 = u16::try_from(height).context("屏幕高度超出协议 u16 范围")?;

        let screen_dc = unsafe { GetDC(null_mut()) };
        if screen_dc.is_null() {
            bail!("获取屏幕设备上下文失败（可能没有可用的交互式桌面会话）");
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        if mem_dc.is_null() {
            unsafe { ReleaseDC(null_mut(), screen_dc) };
            bail!("创建内存设备上下文失败");
        }
        let bitmap = unsafe { CreateCompatibleBitmap(screen_dc, width, height) };
        if bitmap.is_null() {
            unsafe {
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
            }
            bail!("创建屏幕位图失败");
        }
        let old_obj = unsafe { SelectObject(mem_dc, bitmap) };

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // 负高度：自顶向下行序，便于直接转 RGB。
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };

        Ok(Self {
            width: width_u16,
            height: height_u16,
            origin_x,
            origin_y,
            screen_dc,
            mem_dc,
            bitmap,
            old_obj,
            bgra: vec![0u8; width as usize * height as usize * 4],
            bmi,
            draw_cursor: true,
        })
    }

    fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn capture(&mut self) -> Result<RgbImage> {
        let width = self.width as i32;
        let height = self.height as i32;
        unsafe {
            let ok = BitBlt(
                self.mem_dc,
                0,
                0,
                width,
                height,
                self.screen_dc,
                self.origin_x,
                self.origin_y,
                SRCCOPY,
            );
            if ok == 0 {
                bail!("BitBlt 截屏失败");
            }
            // BitBlt 不包含硬件光标；把 Windows 当前光标（真实箭头/形状）合成到捕获位图上。
            // WGC 路径已通过 SetIsCursorCaptureEnabled(true) 让系统捕获光标。
            if self.draw_cursor {
                draw_cursor_into_dc(self.mem_dc, self.origin_x, self.origin_y, width, height);
            }
            // GetDIBits 要求位图未选入设备上下文。
            SelectObject(self.mem_dc, self.old_obj);
            let lines = GetDIBits(
                self.mem_dc,
                self.bitmap,
                0,
                self.height as u32,
                self.bgra.as_mut_ptr() as *mut core::ffi::c_void,
                &mut self.bmi,
                DIB_RGB_COLORS,
            );
            // 重新选回位图以便下一帧继续 BitBlt。
            SelectObject(self.mem_dc, self.bitmap);
            if lines != height {
                bail!("GetDIBits 读取屏幕像素失败: 期望 {height} 行，实际 {lines}");
            }
        }
        let pixels = self.width as usize * self.height as usize;
        let mut rgb = Vec::with_capacity(pixels * 3);
        for px in self.bgra.as_chunks::<4>().0 {
            // GDI 32 位 DIB：B G R X。
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        RgbImage::new(self.width, self.height, rgb)
    }
}

/// 把当前 Windows 光标按热点位置绘制到 GDI 捕获位图对应的内存 DC 上。
///
/// BitBlt 不会包含硬件光标；不绘制时远端画面虽在移动鼠标却看不到箭头。
/// 只在光标位于本显示器范围内时绘制，并释放 GetIconInfo 返回的掩码/颜色位图。
fn draw_cursor_into_dc(mem_dc: HDC, origin_x: i32, origin_y: i32, width: i32, height: i32) {
    let mut cursor = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetCursorInfo(&mut cursor) } == 0
        || cursor.flags & CURSOR_SHOWING == 0
        || cursor.hCursor.is_null()
    {
        return;
    }
    let x = cursor.ptScreenPos.x - origin_x;
    let y = cursor.ptScreenPos.y - origin_y;
    if x < 0 || y < 0 || x >= width || y >= height {
        return;
    }
    let mut info = ICONINFO::default();
    if unsafe { GetIconInfo(cursor.hCursor, &mut info) } == 0 {
        return;
    }
    unsafe {
        DrawIconEx(
            mem_dc,
            x - info.xHotspot as i32,
            y - info.yHotspot as i32,
            cursor.hCursor,
            0,
            0,
            0,
            null_mut(),
            DI_NORMAL,
        );
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
    }
}

/// 顶层窗口捕获：PrintWindow 将窗口内容绘制到内存 DC，再转 RGB。
struct WindowGdiCapture {
    hwnd: isize,
    width: u16,
    height: u16,
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bgra: Vec<u8>,
    bmi: BITMAPINFO,
}

impl WindowGdiCapture {
    fn new(hwnd: isize) -> Result<Self> {
        let window = hwnd as *mut core::ffi::c_void;
        let mut rect = windows_sys::Win32::Foundation::RECT::default();
        unsafe {
            ShowWindow(window, SW_RESTORE);
            SetForegroundWindow(window);
            if GetWindowRect(window, &mut rect) == 0 {
                bail!("读取目标窗口位置失败");
            }
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width < 80 || height < 60 {
            bail!("目标窗口尺寸异常: {width}x{height}");
        }
        let width_u16 = u16::try_from(width).context("窗口宽度超出协议 u16 范围")?;
        let height_u16 = u16::try_from(height).context("窗口高度超出协议 u16 范围")?;
        let screen_dc = unsafe { GetDC(std::ptr::null_mut()) };
        if screen_dc.is_null() {
            bail!("获取窗口捕获设备上下文失败");
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        if mem_dc.is_null() {
            unsafe { ReleaseDC(std::ptr::null_mut(), screen_dc) };
            bail!("创建窗口捕获内存 DC 失败");
        }
        let bitmap = unsafe { CreateCompatibleBitmap(screen_dc, width, height) };
        if bitmap.is_null() {
            unsafe {
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
            }
            bail!("创建窗口捕获位图失败");
        }
        let old_obj = unsafe { SelectObject(mem_dc, bitmap) };
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        Ok(Self {
            hwnd,
            width: width_u16,
            height: height_u16,
            screen_dc,
            mem_dc,
            bitmap,
            old_obj,
            bgra: vec![0u8; width as usize * height as usize * 4],
            bmi,
        })
    }

    fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn capture(&mut self) -> Result<RgbImage> {
        let height = self.height as i32;
        unsafe {
            if PrintWindow(
                self.hwnd as *mut core::ffi::c_void,
                self.mem_dc,
                PW_RENDERFULLCONTENT,
            ) == 0
            {
                bail!("PrintWindow 捕获窗口失败");
            }
            SelectObject(self.mem_dc, self.old_obj);
            let lines = GetDIBits(
                self.mem_dc,
                self.bitmap,
                0,
                self.height as u32,
                self.bgra.as_mut_ptr() as *mut core::ffi::c_void,
                &mut self.bmi,
                DIB_RGB_COLORS,
            );
            SelectObject(self.mem_dc, self.bitmap);
            if lines != height {
                bail!("GetDIBits 读取窗口像素失败: 期望 {height} 行，实际 {lines}");
            }
        }
        let mut rgb = Vec::with_capacity(self.width as usize * self.height as usize * 3);
        for px in self.bgra.as_chunks::<4>().0 {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        RgbImage::new(self.width, self.height, rgb)
    }
}

impl Drop for WindowGdiCapture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            DeleteObject(self.bitmap);
            DeleteDC(self.mem_dc);
            ReleaseDC(std::ptr::null_mut(), self.screen_dc);
        }
    }
}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            DeleteObject(self.bitmap);
            DeleteDC(self.mem_dc);
            ReleaseDC(null_mut(), self.screen_dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mz_core::image::encode_jpeg;

    #[test]
    fn captures_screen_with_preferred_backend() {
        let mut screen = WindowsScreen::new().expect("初始化屏幕捕获失败");
        let (w, h) = screen.size();
        assert!(w >= 320 && h >= 240, "异常屏幕尺寸: {w}x{h}");
        let frame = screen.capture().expect("截屏失败");
        assert_eq!((frame.width, frame.height), (w, h));
        assert_eq!(frame.data.len(), w as usize * h as usize * 3);
        let step = (frame.data.len() / 3 / 20_000).max(1);
        let distinct: std::collections::HashSet<[u8; 3]> = frame
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .step_by(step)
            .map(|px| [px[0], px[1], px[2]])
            .collect();
        assert!(
            distinct.len() >= 8,
            "捕获画面颜色过于单一（可能是空帧）: {} 种，后端 {}",
            distinct.len(),
            screen.backend()
        );
        assert_eq!(
            screen.backend(),
            "wgc",
            "应优先使用 Windows.Graphics.Capture"
        );
    }

    #[test]
    fn captures_screen_and_encodes_jpeg() {
        let mut screen = WindowsScreen::new().expect("初始化屏幕捕获失败");
        let (w, h) = screen.size();
        assert!(w >= 320 && h >= 240, "异常屏幕尺寸: {w}x{h}");
        let frame = screen.capture().expect("截屏失败");
        assert_eq!((frame.width, frame.height), (w, h));
        assert_eq!(frame.data.len(), w as usize * h as usize * 3);
        let jpeg = encode_jpeg(&frame, 65).expect("JPEG 编码失败");
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
    }

    #[test]
    fn gdi_fallback_backend_still_captures() {
        let monitor = resolve_monitor(&MonitorSelector::Primary).expect("解析主显示器失败");
        let mut gdi = GdiCapture::new(&monitor).expect("初始化 GDI 捕获失败");
        let frame = gdi.capture().expect("GDI 截屏失败");
        let (w, h) = gdi.size();
        assert_eq!((frame.width, frame.height), (w, h));
        assert_eq!(frame.data.len(), w as usize * h as usize * 3);
    }

    #[test]
    fn invalid_monitor_selector_reports_available_monitors() {
        let err = match WindowsScreen::new_for_monitor(&MonitorSelector::Index(usize::MAX)) {
            Ok(_) => panic!("越界显示器编号应报错"),
            Err(err) => err,
        };
        let text = format!("{err:#}");
        assert!(text.contains("不存在"), "unexpected error: {text}");
        let monitors = crate::display::enumerate_monitors().expect("枚举显示器失败");
        assert!(
            text.contains(&monitors[0].device_name),
            "错误信息应列出可用显示器: {text}"
        );
    }
}
