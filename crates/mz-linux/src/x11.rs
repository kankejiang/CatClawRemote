//! Linux X11 被控端能力：截取根窗口画面、通过 XTEST 注入鼠标/键盘事件。
//!
//! 仅支持 X11/Xorg 会话；Wayland 会话后续通过 xdg-desktop-portal + PipeWire 实现。

use crate::image::RgbImage;
use crate::protocol::InputEvent;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, Window};
use x11rb::protocol::xtest;
use x11rb::rust_connection::RustConnection;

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
        if per > 0 {
            for (i, chunk) in mapping.keysyms.chunks(per).enumerate() {
                let keycode = min as usize + i;
                if keycode > u8::MAX as usize {
                    break;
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
        })
    }

    pub fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// 截取整个根窗口并转换为 RGB。
    pub fn capture(&self) -> Result<RgbImage> {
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
        let pixels = self.width as usize * self.height as usize;
        let data = &reply.data;
        if pixels == 0 || data.len() < pixels * 3 {
            bail!(
                "屏幕截图数据长度异常: {} 字节（{}x{}）",
                data.len(),
                self.width,
                self.height
            );
        }
        let bpp = data.len() / pixels;
        let mut rgb = Vec::with_capacity(pixels * 3);
        match (bpp, self.lsb_first) {
            (4, true) => {
                // 小端 32 位像素：B G R X
                let (pixels4, _) = data.as_chunks::<4>();
                for px in pixels4 {
                    rgb.extend_from_slice(&[px[2], px[1], px[0]]);
                }
            }
            (4, false) => {
                // 大端 32 位像素：X R G B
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
        RgbImage::new(self.width, self.height, rgb)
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
                if button == 0 {
                    return Ok(());
                }
                let kind = if down {
                    XTEST_BUTTON_PRESS
                } else {
                    XTEST_BUTTON_RELEASE
                };
                self.fake_input(kind, button, 0, 0)?;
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
                let Some(&keycode) = self.keymap.get(&keysym) else {
                    tracing::debug!(
                        keysym = format!("0x{keysym:x}"),
                        "无对应 X11 keycode，忽略按键"
                    );
                    return Ok(());
                };
                let kind = if down {
                    XTEST_KEY_PRESS
                } else {
                    XTEST_KEY_RELEASE
                };
                self.fake_input(kind, keycode, 0, 0)?;
            }
        }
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
