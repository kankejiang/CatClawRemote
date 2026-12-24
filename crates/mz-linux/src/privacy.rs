//! Linux 隐私屏（L9）：会话期间在 X11 屏幕创建全屏黑色覆盖窗口，使本地显示器黑屏，
//! 而 X11 根窗口截图捕获到该黑色画面，主控端不会看到真实桌面；会话结束 `Drop` 自动销毁恢复。
//!
//! 依赖 X11/Xorg 会话（Wayland 待后续）；默认关闭，需被控端启动参数 `--privacy-screen` 显式开启。

use anyhow::{Context, Result};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, Cursor, StackMode, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT};

/// 隐私屏生命周期句柄；创建时映射全屏黑色覆盖窗口，`Drop` 时销毁并同步 X11。
pub struct LinuxPrivacyScreen {
    conn: RustConnection,
    win: Window,
    active: bool,
}

impl std::fmt::Debug for LinuxPrivacyScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinuxPrivacyScreen")
            .field("win", &self.win)
            .field("active", &self.active)
            .finish()
    }
}

impl LinuxPrivacyScreen {
    /// 在当前 `$DISPLAY` 根窗口上创建并置顶全屏黑色覆盖窗口。
    pub fn start() -> Result<Self> {
        let (conn, screen_num) =
            x11rb::connect(None).context("连接 X11 显示失败（隐私屏，请检查 DISPLAY）")?;
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let width = screen.width_in_pixels;
        let height = screen.height_in_pixels;
        let black = screen.black_pixel;
        let win = conn.generate_id().context("生成隐私屏窗口 ID 失败")?;
        let blank_cursor = create_blank_cursor(&conn);
        let mut aux = CreateWindowAux::new()
            .override_redirect(1)
            .background_pixel(black);
        if let Some(cursor) = blank_cursor {
            aux = aux.cursor(cursor);
        }
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            COPY_FROM_PARENT,
            &aux,
        )
        .context("创建隐私屏窗口失败")?;
        conn.map_window(win).context("映射隐私屏窗口失败")?;
        conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))
            .context("置顶隐私屏窗口失败")?;
        conn.sync().context("同步 X11 隐私屏失败")?;
        tracing::info!(
            width,
            height,
            "隐私屏已开启（本地显示器黑屏，会话结束自动关闭）"
        );
        Ok(Self {
            conn,
            win,
            active: true,
        })
    }

    /// 隐私屏覆盖窗口的 X11 窗口 ID（诊断/测试用）。
    pub fn window_id(&self) -> Window {
        self.win
    }

    /// 是否处于生效状态。
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Drop for LinuxPrivacyScreen {
    fn drop(&mut self) {
        if self.active {
            let _ = self.conn.destroy_window(self.win);
            let _ = self.conn.sync();
            self.active = false;
            tracing::info!("隐私屏已关闭");
        }
    }
}

/// 尽量创建 1×1 空白光标隐藏本地指针；字体缺失或创建失败时返回 `None`（不隐藏指针）。
fn create_blank_cursor(conn: &RustConnection) -> Option<Cursor> {
    let font = conn.generate_id().ok()?;
    if conn.open_font(font, b"cursor").is_err() {
        return None;
    }
    let cursor = conn.generate_id().ok()?;
    let created = conn
        .create_glyph_cursor(
            cursor,
            font,
            font,
            b' ' as u16,
            b' ' as u16,
            0,
            0,
            0,
            0,
            0,
            0,
        )
        .is_ok();
    let _ = conn.close_font(font);
    created.then_some(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::x11::X11Screen;
    use x11rb::protocol::xproto::CreateWindowAux as TestWindowAux;

    #[test]
    fn privacy_screen_blanks_capture_and_restores_when_display_available() {
        if std::env::var_os("DISPLAY").is_none() {
            eprintln!("跳过 X11 隐私屏测试：未设置 DISPLAY");
            return;
        }
        let Ok(screen) = X11Screen::connect() else {
            eprintln!("跳过 X11 隐私屏测试：无法连接 X11 显示");
            return;
        };
        let (bg_conn, bg_screen) = x11rb::connect(None).expect("连接 X11 失败");
        let root_info = &bg_conn.setup().roots[bg_screen];
        let root = root_info.root;
        let width = root_info.width_in_pixels;
        let height = root_info.height_in_pixels;
        // 铺一个白色全屏测试窗口作为“桌面”，避免 Xvfb 默认黑色根窗口让黑屏断言无效。
        let bg_win = bg_conn.generate_id().expect("生成测试窗口 ID 失败");
        bg_conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                bg_win,
                root,
                0,
                0,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                COPY_FROM_PARENT,
                &TestWindowAux::new()
                    .override_redirect(1)
                    .background_pixel(0x00FF_FFFF),
            )
            .expect("创建白色测试窗口失败");
        bg_conn.map_window(bg_win).expect("映射白色测试窗口失败");
        bg_conn.sync().expect("同步测试窗口失败");

        let before = screen.capture().expect("捕获测试桌面失败");
        assert!(
            before.data.iter().any(|&value| value > 16),
            "隐私屏开启前测试桌面应为非黑色"
        );

        let privacy = LinuxPrivacyScreen::start().expect("创建隐私屏失败");
        assert!(privacy.is_active());
        let during = screen.capture().expect("捕获隐私屏期间画面失败");
        let (pixels, _) = during.data.as_chunks::<3>();
        assert!(
            pixels.iter().all(|px| *px == [0, 0, 0]),
            "隐私屏生效期间根窗口截图应为全黑"
        );

        let window_id = privacy.window_id();
        drop(privacy);
        assert_ne!(window_id, 0);
        let after = screen.capture().expect("捕获隐私屏关闭后画面失败");
        assert!(
            after.data.iter().any(|&value| value > 16),
            "隐私屏关闭后应恢复桌面画面"
        );

        let _ = bg_conn.destroy_window(bg_win);
        let _ = bg_conn.sync();
    }
}
