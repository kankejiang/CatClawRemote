//! Linux/macOS 伪终端后端：`posix_openpt` + shell 子进程 + 主端读写。
//!
//! 终端输出按 UTF-8 字符边界分片，避免中文/emoji 在 DataChannel 分片处被截断。

#[cfg(unix)]
mod imp {
    use anyhow::{bail, Context, Result};
    use std::collections::VecDeque;
    use std::ffi::CStr;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};

    struct Inner {
        master: Mutex<Option<File>>,
        child: Mutex<Option<Child>>,
        output: Mutex<VecDeque<u8>>,
    }

    /// Unix PTY 终端管理器（同一会话只应创建一个实例）。
    #[derive(Clone)]
    pub struct UnixTerminalManager {
        inner: Arc<Inner>,
    }

    impl UnixTerminalManager {
        pub fn new() -> Self {
            Self {
                inner: Arc::new(Inner {
                    master: Mutex::new(None),
                    child: Mutex::new(None),
                    output: Mutex::new(VecDeque::new()),
                }),
            }
        }

        pub fn backend_name(&self) -> &'static str {
            "pty"
        }

        /// 启动一个交互式 shell；重复调用会先关闭旧实例。
        pub fn open(&self, cols: u16, rows: u16) -> Result<()> {
            self.close();
            let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
            if master_fd < 0 {
                bail!("posix_openpt 失败: {}", std::io::Error::last_os_error());
            }
            let setup = (|| -> Result<()> {
                if unsafe { libc::grantpt(master_fd) } != 0 {
                    bail!("grantpt 失败: {}", std::io::Error::last_os_error());
                }
                if unsafe { libc::unlockpt(master_fd) } != 0 {
                    bail!("unlockpt 失败: {}", std::io::Error::last_os_error());
                }
                Ok(())
            })();
            if let Err(error) = setup {
                unsafe { libc::close(master_fd) };
                return Err(error);
            }

            let mut name = [0 as libc::c_char; 256];
            if unsafe { libc::ptsname_r(master_fd, name.as_mut_ptr(), name.len()) } != 0 {
                unsafe { libc::close(master_fd) };
                bail!("ptsname_r 失败: {}", std::io::Error::last_os_error());
            }
            let slave_path = unsafe { CStr::from_ptr(name.as_ptr()) }
                .to_string_lossy()
                .to_string();
            let slave_fd =
                unsafe { libc::open(slave_path.as_ptr().cast(), libc::O_RDWR | libc::O_NOCTTY) };
            if slave_fd < 0 {
                unsafe { libc::close(master_fd) };
                bail!("打开 pty 从端失败: {}", std::io::Error::last_os_error());
            }

            let slave = unsafe { File::from_raw_fd(slave_fd) };
            let stdin = slave.try_clone().context("复制 pty stdin 失败")?;
            let stdout = slave.try_clone().context("复制 pty stdout 失败")?;
            let stderr = slave.try_clone().context("复制 pty stderr 失败")?;
            let master = unsafe { File::from_raw_fd(master_fd) };
            let reader = master.try_clone().context("复制 pty 主端失败")?;

            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
            let mut command = Command::new(shell);
            command
                .arg("-i")
                .env("TERM", "xterm-256color")
                .env("COLORTERM", "truecolor")
                .stdin(Stdio::from(stdin))
                .stdout(Stdio::from(stdout))
                .stderr(Stdio::from(stderr));
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let child = command.spawn().context("启动 pty shell 失败")?;
            drop(slave);

            *self.inner.master.lock().unwrap() = Some(master);
            *self.inner.child.lock().unwrap() = Some(child);
            self.resize(cols.max(1), rows.max(1))?;
            self.inner.output.lock().unwrap().clear();
            let inner = Arc::clone(&self.inner);
            std::thread::Builder::new()
                .name("mz-pty-reader".to_string())
                .spawn(move || read_loop(reader, inner))
                .context("启动 pty 读取线程失败")?;
            Ok(())
        }

        pub fn write(&self, data: &[u8]) -> Result<()> {
            let mut guard = self.inner.master.lock().unwrap();
            let master = guard
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("终端未运行"))?;
            master.write_all(data).context("写入 pty 失败")
        }

        pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
            let guard = self.inner.master.lock().unwrap();
            let master = guard
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("终端未运行"))?;
            let size = libc::winsize {
                ws_row: rows.max(1),
                ws_col: cols.max(1),
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            let rc = unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size) };
            if rc != 0 {
                bail!("设置 pty 尺寸失败: {}", std::io::Error::last_os_error());
            }
            Ok(())
        }

        pub fn drain_output_chunk(&self, max_bytes: usize) -> Vec<u8> {
            let mut output = self.inner.output.lock().unwrap();
            let take = utf8_chunk_len(output.make_contiguous(), max_bytes);
            output.drain(..take).collect()
        }

        pub fn has_pending_output(&self) -> bool {
            !self.inner.output.lock().unwrap().is_empty()
        }

        pub fn poll_exit(&self) -> Result<Option<i32>> {
            let mut guard = self.inner.child.lock().unwrap();
            let Some(child) = guard.as_mut() else {
                return Ok(None);
            };
            let status = child.try_wait()?;
            if status.is_some() {
                *guard = None;
            }
            Ok(status.and_then(|status| status.code()))
        }

        pub fn close(&self) {
            let child = self.inner.child.lock().unwrap().take();
            if let Some(mut child) = child {
                unsafe { libc::kill(-(child.id() as i32), libc::SIGHUP) };
                let _ = child.kill();
                let _ = child.wait();
            }
            *self.inner.master.lock().unwrap() = None;
            self.inner.output.lock().unwrap().clear();
        }
    }

    impl Default for UnixTerminalManager {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Drop for Inner {
        fn drop(&mut self) {
            if let Some(mut child) = self.child.lock().unwrap().take() {
                unsafe { libc::kill(-(child.id() as i32), libc::SIGHUP) };
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    /// 终端纯文本过滤：去掉 CSI/OSC 等 ANSI 序列与控制字符，保留 LF/TAB。
    #[derive(Debug, Default)]
    struct TerminalSanitizer {
        state: SanitizerState,
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    enum SanitizerState {
        #[default]
        Normal,
        Escape,
        Csi,
        Osc,
        OscEscape,
        EscapeIntermediate,
    }

    impl TerminalSanitizer {
        fn push(&mut self, input: &[u8], out: &mut Vec<u8>) {
            for &byte in input {
                match self.state {
                    SanitizerState::Normal => {
                        if byte == 0x1b {
                            self.state = SanitizerState::Escape;
                        } else if byte == b'\r' {
                        } else if byte == b'\n' || byte == b'\t' {
                            out.push(byte);
                        } else if byte >= 0x20 && byte != 0x7f {
                            out.push(byte);
                        }
                    }
                    SanitizerState::Escape => {
                        self.state = match byte {
                            b'[' => SanitizerState::Csi,
                            b']' => SanitizerState::Osc,
                            0x20..=0x2f => SanitizerState::EscapeIntermediate,
                            _ => SanitizerState::Normal,
                        };
                    }
                    SanitizerState::EscapeIntermediate => {
                        if (0x30..=0x7e).contains(&byte) {
                            self.state = SanitizerState::Normal;
                        }
                    }
                    SanitizerState::Csi => {
                        if (0x40..=0x7e).contains(&byte) {
                            self.state = SanitizerState::Normal;
                        }
                    }
                    SanitizerState::Osc => {
                        if byte == 0x07 {
                            self.state = SanitizerState::Normal;
                        } else if byte == 0x1b {
                            self.state = SanitizerState::OscEscape;
                        }
                    }
                    SanitizerState::OscEscape => {
                        self.state = if byte == b'\\' {
                            SanitizerState::Normal
                        } else {
                            SanitizerState::Osc
                        };
                    }
                }
            }
        }
    }

    fn read_loop(mut reader: File, inner: Arc<Inner>) {
        let mut buffer = [0u8; 8192];
        let mut sanitizer = TerminalSanitizer::default();
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let mut clean = Vec::with_capacity(read);
                    sanitizer.push(&buffer[..read], &mut clean);
                    if clean.is_empty() {
                        continue;
                    }
                    let mut output = inner.output.lock().unwrap();
                    output.extend(clean);
                    while output.len() > 2 * 1024 * 1024 {
                        output.pop_front();
                    }
                }
            }
        }
    }

    fn utf8_chunk_len(output: &[u8], max_bytes: usize) -> usize {
        if max_bytes >= output.len() {
            return output.len();
        }
        let mut take = max_bytes;
        while take > 0 {
            match std::str::from_utf8(&output[..take]) {
                Ok(_) => break,
                Err(error) => {
                    let valid = error.valid_up_to();
                    if valid == 0 {
                        break;
                    }
                    take = valid;
                }
            }
        }
        if take == 0 && max_bytes > 0 {
            max_bytes.min(output.len())
        } else {
            take
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::{Duration, Instant};

        #[test]
        fn pty_runs_command_and_resizes() {
            let manager = UnixTerminalManager::new();
            manager.open(80, 24).expect("打开 pty 失败");
            std::thread::sleep(Duration::from_millis(300));
            manager
                .write(b"printf 'MZ_PTY_OK\\n'\r")
                .expect("写入 pty 失败");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut output = Vec::new();
            while Instant::now() < deadline {
                output.extend(manager.drain_output_chunk(8192));
                if String::from_utf8_lossy(&output).contains("MZ_PTY_OK") {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(
                String::from_utf8_lossy(&output).contains("MZ_PTY_OK"),
                "未收到 pty 输出: {:?}",
                String::from_utf8_lossy(&output)
            );
            manager.resize(100, 30).expect("resize 失败");
            manager.close();
        }

        #[test]
        fn strips_ansi_sequences_from_pty_output() {
            let mut sanitizer = TerminalSanitizer::default();
            let mut output = Vec::new();
            sanitizer.push(b"\x1b[31mred\x1b[0m\r\n\t\x07", &mut output);
            assert_eq!(output, b"red\n\t");
        }
    }
}

#[cfg(unix)]
pub use imp::UnixTerminalManager;

/// 非 Unix 构建（工作区 Windows clippy/test）的占位实现；实际 Linux host 使用 `imp`。
#[cfg(not(unix))]
#[derive(Clone, Default)]
pub struct UnixTerminalManager;

#[cfg(not(unix))]
impl UnixTerminalManager {
    pub fn new() -> Self {
        Self
    }

    pub fn backend_name(&self) -> &'static str {
        "pty"
    }

    pub fn open(&self, _cols: u16, _rows: u16) -> anyhow::Result<()> {
        anyhow::bail!("Unix pty 仅在 Unix 被控端可用")
    }

    pub fn write(&self, _data: &[u8]) -> anyhow::Result<()> {
        anyhow::bail!("Unix pty 仅在 Unix 被控端可用")
    }

    pub fn resize(&self, _cols: u16, _rows: u16) -> anyhow::Result<()> {
        anyhow::bail!("Unix pty 仅在 Unix 被控端可用")
    }

    pub fn drain_output_chunk(&self, _max_bytes: usize) -> Vec<u8> {
        Vec::new()
    }

    pub fn has_pending_output(&self) -> bool {
        false
    }

    pub fn poll_exit(&self) -> anyhow::Result<Option<i32>> {
        Ok(None)
    }

    pub fn close(&self) {}
}
