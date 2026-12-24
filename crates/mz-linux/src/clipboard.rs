//! X11 剪贴板纯文本同步（T3.5/T4.4）。
//!
//! 每个被控端会话创建一个后台工作线程：持有自己的 X11 连接与隐藏窗口，作为 `CLIPBOARD`
//! 选区所有者响应外部应用的 `SelectionRequest`；同时用第二条只读连接轮询当前选区内容，
//! 检测本机其他应用复制的新文本并通过通道交给会话循环发送给主控端。
//!
//! 写入主控端文本时仅在 X 服务器内存中持有该文本（不落盘），读出本机剪贴板时只保留最近
//! 一次观测值用于去回声；日志不记录文本内容。

use anyhow::{anyhow, Context, Result};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, SelectionNotifyEvent,
    Window, WindowClass, SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const READ_TIMEOUT: Duration = Duration::from_millis(200);

enum ClipboardCommand {
    Set(String),
    Shutdown,
}

/// X11 剪贴板同步句柄：Drop 时停止后台线程并恢复（销毁）隐藏窗口。
pub struct X11Clipboard {
    set_tx: Sender<ClipboardCommand>,
    thread: Option<JoinHandle<()>>,
}

impl X11Clipboard {
    /// 启动剪贴板工作线程，返回写入句柄与本机剪贴板文本变化接收端。
    pub fn start() -> Result<(Self, tokio_mpsc::UnboundedReceiver<String>)> {
        let (set_tx, set_rx) = mpsc::channel();
        let (local_tx, local_rx) = tokio_mpsc::unbounded_channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
        let thread = std::thread::Builder::new()
            .name("mz-x11-clipboard".to_string())
            .spawn(move || match ClipboardWorker::new() {
                Ok(mut worker) => {
                    let _ = ready_tx.send(Ok(()));
                    worker.run(set_rx, local_tx);
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                }
            })
            .context("创建剪贴板线程失败")?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok((
                Self {
                    set_tx,
                    thread: Some(thread),
                },
                local_rx,
            )),
            Ok(Err(err)) => Err(err),
            Err(err) => Err(anyhow!("剪贴板线程启动失败: {err}")),
        }
    }

    /// 将文本设为 X11 `CLIPBOARD` 选区内容（由工作线程异步生效）。
    pub fn set_text(&self, text: String) {
        let _ = self.set_tx.send(ClipboardCommand::Set(text));
    }
}

impl Drop for X11Clipboard {
    fn drop(&mut self) {
        let _ = self.set_tx.send(ClipboardCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct ClipboardWorker {
    conn: RustConnection,
    win: Window,
    reader_conn: RustConnection,
    reader_win: Window,
    clipboard: Atom,
    utf8: Atom,
    text: Atom,
    string: Atom,
    targets: Atom,
    incr: Atom,
    read_prop: Atom,
}

impl ClipboardWorker {
    fn new() -> Result<Self> {
        let (conn, screen_num) =
            x11rb::connect(None).context("连接 X11 显示失败（剪贴板）")?;
        let (reader_conn, reader_screen_num) =
            x11rb::connect(None).context("连接 X11 显示失败（剪贴板读取）")?;
        let win = Self::create_hidden_window(&conn, screen_num)?;
        let reader_win = Self::create_hidden_window(&reader_conn, reader_screen_num)?;
        let intern = |conn: &RustConnection, name: &[u8]| -> Result<Atom> {
            Ok(conn
                .intern_atom(false, name)
                .context("请求 X11 原子失败")?
                .reply()
                .context("读取 X11 原子回复失败")?
                .atom)
        };
        let clipboard = intern(&conn, b"CLIPBOARD")?;
        let utf8 = intern(&conn, b"UTF8_STRING")?;
        let text = intern(&conn, b"TEXT")?;
        let string = intern(&conn, b"STRING")?;
        let targets = intern(&conn, b"TARGETS")?;
        let incr = intern(&conn, b"INCR")?;
        let read_prop = intern(&reader_conn, b"MZ_CLIPBOARD_DATA")?;
        conn.flush().context("刷新 X11 连接失败")?;
        reader_conn.flush().context("刷新 X11 读取连接失败")?;
        Ok(Self {
            conn,
            win,
            reader_conn,
            reader_win,
            clipboard,
            utf8,
            text,
            string,
            targets,
            incr,
            read_prop,
        })
    }

    fn create_hidden_window(conn: &RustConnection, screen_num: usize) -> Result<Window> {
        let screen = &conn.setup().roots[screen_num];
        let win = conn.generate_id().context("生成 X11 窗口 ID 失败")?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            win,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .context("创建剪贴板隐藏窗口失败")?;
        Ok(win)
    }

    fn run(
        &mut self,
        set_rx: Receiver<ClipboardCommand>,
        local_tx: tokio_mpsc::UnboundedSender<String>,
    ) {
        let mut owned: Option<String> = None;
        let mut last_observed: Option<String> = None;
        let mut next_poll = Instant::now() + Duration::from_millis(100);
        loop {
            loop {
                match set_rx.try_recv() {
                    Ok(ClipboardCommand::Set(text)) => {
                        match self.set_selection_owner(&text) {
                            Ok(()) => {
                                last_observed = Some(text.clone());
                                owned = Some(text);
                            }
                            Err(err) => tracing::warn!(%err, "设置 X11 剪贴板选区失败"),
                        }
                    }
                    Ok(ClipboardCommand::Shutdown) => {
                        self.cleanup();
                        return;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.cleanup();
                        return;
                    }
                }
            }

            while let Ok(Some(event)) = self.conn.poll_for_event() {
                match event {
                    Event::SelectionRequest(request) => {
                        self.serve_selection_request(&request, owned.as_deref());
                    }
                    Event::SelectionClear(_) => {
                        owned = None;
                    }
                    _ => {}
                }
            }
            let _ = self.conn.flush();

            if Instant::now() >= next_poll {
                next_poll = Instant::now() + POLL_INTERVAL;
                let owner = self
                    .conn
                    .get_selection_owner(self.clipboard)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .map(|reply| reply.owner);
                if let Some(owner) = owner {
                    if owner != NONE && owner != self.win {
                        if let Some(text) = self.read_external_text() {
                            if !text.is_empty() && last_observed.as_deref() != Some(text.as_str())
                            {
                                last_observed = Some(text.clone());
                                let _ = local_tx.send(text);
                            }
                        }
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn cleanup(&mut self) {
        let _ = self.conn.set_selection_owner(NONE, self.clipboard, CURRENT_TIME);
        let _ = self.conn.destroy_window(self.win);
        let _ = self.conn.flush();
        let _ = self.reader_conn.destroy_window(self.reader_win);
        let _ = self.reader_conn.flush();
    }

    fn set_selection_owner(&self, _text: &str) -> Result<()> {
        self.conn
            .set_selection_owner(self.win, self.clipboard, CURRENT_TIME)
            .context("设置 X11 CLIPBOARD 所有者失败")?;
        self.conn.flush().context("刷新 X11 连接失败")?;
        Ok(())
    }

    fn serve_selection_request(
        &self,
        request: &x11rb::protocol::xproto::SelectionRequestEvent,
        owned: Option<&str>,
    ) {
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let served = if request.target == self.targets {
            let targets: [u32; 4] = [self.targets, self.utf8, self.text, self.string];
            self.conn
                .change_property32(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    AtomEnum::ATOM,
                    &targets,
                )
                .is_ok()
        } else if request.target == self.utf8
            || request.target == self.text
            || request.target == self.string
        {
            match owned {
                Some(text) => self
                    .conn
                    .change_property8(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        request.target,
                        text.as_bytes(),
                    )
                    .is_ok(),
                None => false,
            }
        } else {
            false
        };
        let property = if served { property } else { NONE };
        let _ = self.conn.send_event(
            false,
            request.requestor,
            EventMask::NO_EVENT,
            SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: request.time,
                requestor: request.requestor,
                selection: request.selection,
                target: request.target,
                property,
            },
        );
        let _ = self.conn.flush();
    }

    fn read_external_text(&mut self) -> Option<String> {
        while let Ok(Some(_)) = self.reader_conn.poll_for_event() {}
        self.reader_conn
            .convert_selection(
                self.reader_win,
                self.clipboard,
                self.utf8,
                self.read_prop,
                CURRENT_TIME,
            )
            .ok()?;
        self.reader_conn.flush().ok()?;
        let deadline = Instant::now() + READ_TIMEOUT;
        let mut notified = false;
        while Instant::now() < deadline {
            match self.reader_conn.poll_for_event() {
                Ok(Some(Event::SelectionNotify(notify)))
                    if notify.requestor == self.reader_win
                        && notify.selection == self.clipboard =>
                {
                    if notify.property == NONE {
                        return None;
                    }
                    notified = true;
                    break;
                }
                Ok(Some(_)) => {}
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => return None,
            }
        }
        if !notified {
            return None;
        }
        let reply = self
            .reader_conn
            .get_property(
                true,
                self.reader_win,
                self.read_prop,
                AtomEnum::ANY,
                0,
                65536,
            )
            .ok()?
            .reply()
            .ok()?;
        if reply.type_ == self.incr || reply.format != 8 || reply.value.is_empty() {
            return None;
        }
        Some(
            String::from_utf8_lossy(&reply.value)
                .trim_end_matches('\0')
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn has_display() -> bool {
        std::env::var("DISPLAY")
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false)
    }

    fn has_xclip() -> bool {
        Command::new("xclip")
            .arg("-o")
            .arg("-selection")
            .arg("clipboard")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    fn set_with_xclip(text: &str) -> bool {
        let mut child = match Command::new("xclip")
            .args(["-selection", "clipboard"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => return false,
        };
        use std::io::Write;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        // xclip 会 fork 到后台继续持有选区；父进程立即返回。
        let _ = child.wait();
        true
    }

    fn read_with_xclip() -> Option<String> {
        let output = Command::new("xclip")
            .args(["-o", "-selection", "clipboard"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).to_string())
    }

    #[test]
    fn writes_and_reads_x11_clipboard_when_display_available() {
        if !has_display() {
            eprintln!("跳过 X11 剪贴板测试：未设置 DISPLAY");
            return;
        }
        if !has_xclip() {
            eprintln!("跳过 X11 剪贴板测试：未找到 xclip");
            return;
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("创建测试运行时失败");
        rt.block_on(async {
            let (clipboard, mut local_rx) = X11Clipboard::start().expect("启动剪贴板同步失败");

            // 外部应用写入剪贴板 → 工作线程检测到变化并发出本地文本。
            assert!(set_with_xclip("外部剪贴板文本-你好"), "xclip 写入失败");
            let observed = tokio::time::timeout(Duration::from_secs(3), local_rx.recv())
                .await
                .expect("等待外部剪贴板变化超时")
                .expect("本地剪贴板通道关闭");
            assert_eq!(observed, "外部剪贴板文本-你好");

            // 主控端写入文本 → 工作线程成为选区所有者并可被 xclip 读回。
            clipboard.set_text("主控写入的剪贴板文本".to_string());
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut matched = false;
            while Instant::now() < deadline {
                if read_with_xclip().as_deref() == Some("主控写入的剪贴板文本") {
                    matched = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(matched, "xclip 未能读回主控写入的剪贴板文本");
            drop(clipboard);
        });
    }
}
