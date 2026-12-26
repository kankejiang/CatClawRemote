//! Linux X11 被控端能力：截取根窗口画面、通过 XTEST 注入鼠标/键盘事件。
//!
//! 仅支持 X11/Xorg 会话；Wayland 会话后续通过 xdg-desktop-portal + PipeWire 实现。

use crate::image::RgbImage;
use crate::protocol::InputEvent;
use anyhow::{bail, Context, Result};
#[cfg(unix)]
use libc::{mmap, munmap, MAP_FAILED, MAP_SHARED, PROT_READ, PROT_WRITE};
use std::collections::HashMap;
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
#[cfg(unix)]
use std::ptr::null_mut;
use std::sync::Mutex;
use x11rb::connection::{Connection, RequestConnection};
#[cfg(unix)]
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, Window};
use x11rb::protocol::xtest;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const XTEST_KEY_PRESS: u8 = 2;
const XTEST_KEY_RELEASE: u8 = 3;
const XTEST_BUTTON_PRESS: u8 = 4;
const XTEST_BUTTON_RELEASE: u8 = 5;
const XTEST_MOTION_NOTIFY: u8 = 6;

/// 已连接的 X11 屏幕 + 键盘映射。
pub struct X11Screen {
    conn: RustConnection,
    root: Window,
    screen_num: usize,
    width: u16,
    height: u16,
    lsb_first: bool,
    keymap: HashMap<u32, u8>,
    keysyms_per_keycode: u8,
    /// 用于临时映射 X11 Unicode/未映射 keysym 的空闲 keycode（全列 keysym 为 0）。
    spare_keycode: Mutex<Option<u8>>,
    /// 空闲 keycode 当前保留的 keysym（xev 等客户端按事件 keycode 解析 keysym，映射需保持到下次更新）。
    spare_mapped_keysym: Mutex<Option<u32>>,
    #[cfg(unix)]
    shm: Option<ShmCapture>,
}

#[cfg(unix)]
struct ShmCapture {
    seg: shm::Seg,
    addr: *mut u8,
    size: usize,
}

// X11Screen 只在单一异步任务中顺序访问；共享内存指针由该任务独占。
#[cfg(unix)]
unsafe impl Send for ShmCapture {}
#[cfg(unix)]
unsafe impl Sync for ShmCapture {}

/// 解析 X11 Unicode keysym（`0x01000000 + 码点`）；非 Unicode keysym 或非法码点返回 `None`。
pub fn unicode_codepoint(keysym: u32) -> Option<u32> {
    if !(0x0100_0000..=0x0110_FFFF).contains(&keysym) {
        return None;
    }
    let codepoint = keysym - 0x0100_0000;
    if !(0x20..=0x10FFFF).contains(&codepoint) {
        return None;
    }
    char::from_u32(codepoint)?;
    Some(codepoint)
}

#[cfg(unix)]
fn create_shm(conn: &RustConnection, width: u16, height: u16) -> Result<Option<ShmCapture>> {
    if conn
        .extension_information(shm::X11_EXTENSION_NAME)
        .context("查询 MIT-SHM 扩展失败")?
        .is_none()
    {
        return Ok(None);
    }
    let size = u32::from(width) * u32::from(height) * 4;
    if size == 0 {
        return Ok(None);
    }
    let seg = conn.generate_id().context("生成 SHM 段 ID 失败")?;
    let reply = conn
        .shm_create_segment(seg, size, false)
        .context("创建 X11 SHM 段失败")?
        .reply()
        .context("读取 X11 SHM 段失败")?;
    let addr = unsafe {
        mmap(
            null_mut(),
            size as usize,
            PROT_READ | PROT_WRITE,
            MAP_SHARED,
            reply.shm_fd.as_raw_fd(),
            0,
        )
    };
    if addr == MAP_FAILED {
        let _ = conn.shm_detach(seg);
        return Ok(None);
    }
    Ok(Some(ShmCapture {
        seg,
        addr: addr as *mut u8,
        size: size as usize,
    }))
}

fn rgb_from_pixels(data: &[u8], width: u16, height: u16, lsb_first: bool) -> Result<RgbImage> {
    let pixels = width as usize * height as usize;
    if pixels == 0 || data.len() < pixels * 3 {
        bail!(
            "屏幕截图数据长度异常: {} 字节（{}x{}）",
            data.len(),
            width,
            height
        );
    }
    let bpp = data.len() / pixels;
    let mut rgb = Vec::with_capacity(pixels * 3);
    match (bpp, lsb_first) {
        (4, true) => {
            let (pixels4, _) = data.as_chunks::<4>();
            for px in pixels4 {
                rgb.extend_from_slice(&[px[2], px[1], px[0]]);
            }
        }
        (4, false) => {
            let (pixels4, _) = data.as_chunks::<4>();
            for px in pixels4 {
                rgb.extend_from_slice(&[px[1], px[2], px[3]]);
            }
        }
        (3, true) => {
            let (pixels3, _) = data.as_chunks::<3>();
            for px in pixels3 {
                rgb.extend_from_slice(&[px[2], px[1], px[0]]);
            }
        }
        (3, false) => rgb.extend_from_slice(&data[..pixels * 3]),
        _ => bail!("不支持的屏幕像素格式: 每像素 {bpp} 字节"),
    }
    RgbImage::new(width, height, rgb)
}

impl X11Screen {
    /// 连接 `$DISPLAY` 指定的 X 服务器，并确认 XTEST 扩展可用。
    pub fn connect() -> Result<Self> {
        let (conn, screen_num) =
            x11rb::connect(None).context("连接 X11 显示失败（请检查 DISPLAY 与 X 服务器）")?;
        if conn
            .extension_information(xtest::X11_EXTENSION_NAME)
            .context("查询 XTEST 扩展失败")?
            .is_none()
        {
            bail!("当前 X 服务器未启用 XTEST 扩展，无法注入输入事件");
        }
        let setup = conn.setup();

        let screen = &setup.roots[screen_num];
        let root = screen.root;
        let width = screen.width_in_pixels;
        let height = screen.height_in_pixels;
        let lsb_first = setup.image_byte_order == ImageOrder::LSB_FIRST;
        #[cfg(unix)]
        let shm = match create_shm(&conn, width, height) {
            Ok(shm) => shm,
            Err(err) => {
                tracing::debug!(%err, "X11 SHM 初始化失败，使用普通 XGetImage");
                None
            }
        };

        // 建立 keysym → keycode 映射（每个 keycode 的所有列都登记，后出现的 Shift 变体不覆盖基础键位）。
        let min = setup.min_keycode;
        let max = setup.max_keycode;
        let mapping = conn
            .get_keyboard_mapping(min, max - min + 1)
            .context("请求键盘映射失败")?
            .reply()
            .context("读取键盘映射失败")?;
        let per = mapping.keysyms_per_keycode as usize;
        let mut keymap = HashMap::new();
        let mut spare_keycode = None;
        if per > 0 {
            for (i, chunk) in mapping.keysyms.chunks(per).enumerate() {
                let keycode = min as usize + i;
                if keycode > u8::MAX as usize {
                    break;
                }
                if chunk.iter().all(|&keysym| keysym == 0) {
                    // 记录最高位的空闲 keycode，用于按需临时映射 Unicode keysym。
                    spare_keycode = Some(keycode as u8);
                }
                for &keysym in chunk {
                    if keysym != 0 {
                        keymap.entry(keysym).or_insert(keycode as u8);
                    }
                }
            }
        }

        Ok(Self {
            conn,
            root,
            screen_num,
            width,
            height,
            lsb_first,
            keymap,
            keysyms_per_keycode: per.min(u8::MAX as usize) as u8,
            spare_keycode: Mutex::new(spare_keycode),
            spare_mapped_keysym: Mutex::new(None),
            #[cfg(unix)]
            shm,
        })
    }

    pub fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// 截取整个根窗口并转换为 RGB。
    pub fn capture(&self) -> Result<RgbImage> {
        #[cfg(unix)]
        if let Some(shm) = &self.shm {
            self.conn
                .shm_get_image(
                    self.root,
                    0,
                    0,
                    self.width,
                    self.height,
                    u32::MAX,
                    u8::from(ImageFormat::Z_PIXMAP),
                    shm.seg,
                    0,
                )
                .context("请求 SHM 屏幕截图失败")?
                .reply()
                .context("读取 SHM 屏幕截图失败")?;
            let data = unsafe { std::slice::from_raw_parts(shm.addr, shm.size) };
            return rgb_from_pixels(data, self.width, self.height, self.lsb_first);
        }
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                self.width,
                self.height,
                u32::MAX,
            )
            .context("请求屏幕截图失败")?
            .reply()
            .context("读取屏幕截图失败")?;
        rgb_from_pixels(&reply.data, self.width, self.height, self.lsb_first)
    }

    /// 应用一条来自主控端的输入事件（坐标已归一化到 0..=1）。
    pub fn apply_input(&self, event: &InputEvent) -> Result<()> {
        match *event {
            InputEvent::MouseMove { x, y } => {
                let px = (x.clamp(0.0, 1.0) * (self.width.saturating_sub(1) as f64)).round() as i16;
                let py =
                    (y.clamp(0.0, 1.0) * (self.height.saturating_sub(1) as f64)).round() as i16;
                self.fake_input(
                    XTEST_MOTION_NOTIFY,
                    self.screen_num.min(u8::MAX as usize) as u8,
                    px,
                    py,
                )?;
            }
            InputEvent::MouseButton { button, down } => {
                let native_button = match button {
                    1..=3 => button,
                    4 => 8, // 后退 → X11 button 8
                    5 => 9, // 前进 → X11 button 9
                    _ => return Ok(()),
                };
                let kind = if down {
                    XTEST_BUTTON_PRESS
                } else {
                    XTEST_BUTTON_RELEASE
                };
                self.fake_input(kind, native_button, 0, 0)?;
            }
            InputEvent::Wheel { dx, dy } => {
                let (vertical_button, vertical_count) = if dy > 0.0 {
                    (4u8, dy.abs().ceil().min(20.0) as usize)
                } else if dy < 0.0 {
                    (5u8, dy.abs().ceil().min(20.0) as usize)
                } else {
                    (0u8, 0)
                };
                let (horizontal_button, horizontal_count) = if dx > 0.0 {
                    (7u8, dx.abs().ceil().min(20.0) as usize)
                } else if dx < 0.0 {
                    (6u8, dx.abs().ceil().min(20.0) as usize)
                } else {
                    (0u8, 0)
                };
                for _ in 0..vertical_count {
                    self.fake_input(XTEST_BUTTON_PRESS, vertical_button, 0, 0)?;
                    self.fake_input(XTEST_BUTTON_RELEASE, vertical_button, 0, 0)?;
                }
                for _ in 0..horizontal_count {
                    self.fake_input(XTEST_BUTTON_PRESS, horizontal_button, 0, 0)?;
                    self.fake_input(XTEST_BUTTON_RELEASE, horizontal_button, 0, 0)?;
                }
            }
            InputEvent::Key { keysym, down } => {
                let mapped_keycode = if unicode_codepoint(keysym).is_some() {
                    None
                } else {
                    self.keymap.get(&keysym).copied()
                };
                let Some(keycode) = mapped_keycode else {
                    // Unicode keysym 或当前键盘映射未覆盖的 keysym（如 F13–F24）：按下时临时映射空闲 keycode。
                    if down {
                        self.inject_keysym_via_spare(keysym)?;
                    }
                    return Ok(());
                };
                let kind = if down {
                    XTEST_KEY_PRESS
                } else {
                    XTEST_KEY_RELEASE
                };
                self.fake_input(kind, keycode, 0, 0)?;
            }
            InputEvent::Touch { .. } => {
                // 触屏模式目前仅接通 Windows 被控端（InjectTouchInput）；Linux X11 暂不支持。
                tracing::debug!("Linux X11 被控端暂不支持触摸注入，已忽略 touch 输入事件");
            }
        }
        Ok(())
    }

    /// 通过空闲 keycode 临时映射 keysym 并经 XTEST 注入一次按下/释放。
    ///
    /// 映射保留至下一次不同 keysym 或 `X11Screen` 释放（客户端按事件 keycode 解析 keysym，
    /// 若立即恢复会看到 NoSymbol）。
    fn inject_keysym_via_spare(&self, keysym: u32) -> Result<()> {
        let keycode = *self
            .spare_keycode
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(keycode) = keycode else {
            tracing::debug!(
                keysym = format!("0x{keysym:x}"),
                "无空闲 X11 keycode，无法注入按键"
            );
            return Ok(());
        };
        let per = self.keysyms_per_keycode.max(1);
        {
            let mut mapped = self
                .spare_mapped_keysym
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if *mapped != Some(keysym) {
                let keysyms = vec![keysym; per as usize];
                self.conn
                    .change_keyboard_mapping(1, keycode, per, &keysyms)
                    .context("临时映射 keysym 失败")?;
                self.conn.sync().context("同步 X11 键盘映射失败")?;
                *mapped = Some(keysym);
            }
        }
        self.fake_input(XTEST_KEY_PRESS, keycode, 0, 0)?;
        self.fake_input(XTEST_KEY_RELEASE, keycode, 0, 0)?;
        Ok(())
    }

    fn fake_input(&self, event_type: u8, detail: u8, root_x: i16, root_y: i16) -> Result<()> {
        xtest::fake_input(
            &self.conn, event_type, detail, 0, self.root, root_x, root_y, 0,
        )
        .context("发送 XTEST 输入事件失败")?;
        self.conn.flush().context("刷新 X11 连接失败")?;
        Ok(())
    }

    /// 查询当前指针位置（测试与诊断用）。
    pub fn pointer_position(&self) -> Result<(i16, i16)> {
        let reply = self
            .conn
            .query_pointer(self.root)
            .context("查询指针位置失败")?
            .reply()
            .context("读取指针位置失败")?;
        Ok((reply.root_x, reply.root_y))
    }
}

impl Drop for X11Screen {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(shm) = self.shm.take() {
            unsafe {
                munmap(shm.addr as *mut core::ffi::c_void, shm.size);
            }
            let _ = self.conn.shm_detach(shm.seg);
        }
        let keycode = match self.spare_keycode.get_mut() {
            Ok(option) => *option,
            Err(error) => *error.into_inner(),
        };
        let Some(keycode) = keycode else {
            return;
        };
        let per = self.keysyms_per_keycode.max(1);
        let cleared = vec![0u32; per as usize];
        let _ = self.conn.change_keyboard_mapping(1, keycode, per, &cleared);
        let _ = self.conn.sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unicode_keysyms() {
        assert_eq!(unicode_codepoint(0x0061), None);
        assert_eq!(unicode_codepoint(0x0100_0000 + 0x4F60), Some(0x4F60));
        assert_eq!(unicode_codepoint(0x0100_0000 + 0x1F600), Some(0x1F600));
        assert_eq!(unicode_codepoint(0x0100_0000 + 0x0a), None);
        assert_eq!(unicode_codepoint(0x0110_0000), Some(0x100000));
        assert_eq!(unicode_codepoint(0x0111_0000), None);
    }

    /// 在可用 X11 显示（Xvfb）上验证 Unicode keysym 经临时键位映射注入到焦点窗口。
    #[test]
    fn injects_unicode_keysym_when_display_available() {
        if std::env::var_os("DISPLAY").is_none() {
            return;
        }
        let Ok(screen) = X11Screen::connect() else {
            return;
        };
        let (conn, screen_num) = x11rb::connect(None).expect("连接 X11 失败");
        let root = conn.setup().roots[screen_num].root;
        let win = conn.generate_id().expect("生成窗口 ID 失败");
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            1,
            1,
            0,
            x11rb::protocol::xproto::WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &x11rb::protocol::xproto::CreateWindowAux::new()
                .event_mask(x11rb::protocol::xproto::EventMask::KEY_PRESS)
                .override_redirect(1),
        )
        .expect("创建测试窗口失败");
        conn.map_window(win).expect("映射测试窗口失败");
        conn.set_input_focus(
            x11rb::protocol::xproto::InputFocus::PARENT,
            win,
            x11rb::CURRENT_TIME,
        )
        .expect("设置输入焦点失败");
        conn.sync().expect("同步 X11 失败");

        screen
            .apply_input(&InputEvent::Key {
                keysym: 0x0100_0000 + '你' as u32,
                down: true,
            })
            .expect("注入 Unicode keysym 失败");

        let mut received = false;
        for _ in 0..50 {
            while let Some(event) = conn.poll_for_event().expect("读取 X11 事件失败") {
                if let x11rb::protocol::Event::KeyPress(press) = event {
                    if press.event == win {
                        received = true;
                    }
                }
            }
            if received {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(received, "焦点窗口应收到 Unicode keysym 注入的 KeyPress");
    }
}
