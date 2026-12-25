//! 被控端远程终端（MVP）：PowerShell 子进程 + stdin/stdout/stderr 管道。
//!
//! 这不是完整的 ConPTY 终端：没有伪终端、行编辑和光标控制，但足以提供低带宽的
//! “执行命令 / 看输出”能力。后续可在不改变上层消息的情况下换成 ConPTY。

use anyhow::{Context, Result};
use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::Mutex as AsyncMutex;

/// 终端读取线程产生的事件。
#[derive(Debug)]
pub enum TerminalEvent {
    Output(Vec<u8>),
    Eof,
}

/// 一个 PowerShell 终端进程。
pub struct TerminalSession {
    child: Child,
    stdin: ChildStdin,
    cols: u16,
    rows: u16,
}

impl TerminalSession {
    /// 启动 PowerShell，并返回会话和输出来源。`cols/rows` 先保留给后续 ConPTY resize。
    pub async fn spawn(cols: u16, rows: u16) -> Result<(Self, UnboundedReceiver<TerminalEvent>)> {
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoLogo", "-NoProfile", "-Command", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().context("启动 PowerShell 失败")?;
        let stdin = child.stdin.take().context("读取 PowerShell stdin 失败")?;
        let stdout = child.stdout.take().context("读取 PowerShell stdout 失败")?;
        let stderr = child.stderr.take().context("读取 PowerShell stderr 失败")?;
        let (tx, rx) = mpsc::unbounded_channel();
        spawn_reader(stdout, tx.clone());
        spawn_reader(stderr, tx);
        let mut session = Self {
            child,
            stdin,
            cols,
            rows,
        };
        // 统一输出编码；顺便关闭进度条，避免交互命令刷大量控制字符。
        session
            .write(b"[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'\r\n")
            .await?;
        Ok((session, rx))
    }

    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    /// 向 PowerShell 标准输入写数据（命令或按键字节）。
    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.stdin.write_all(data).await.context("写入终端失败")?;
        self.stdin.flush().await.context("刷新终端输入失败")?;
        Ok(())
    }

    /// 不等待地检查子进程是否退出，返回退出码。
    pub fn try_wait(&mut self) -> Result<Option<i32>> {
        Ok(self
            .child
            .try_wait()
            .context("查询终端进程状态失败")?
            .and_then(|status| status.code()))
    }

    /// 终止终端进程。Pipe 终端的 resize 暂不支持，保留参数给未来 ConPTY。
    pub fn close(&mut self) {
        let _ = self.child.start_kill();
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// 跨主控会话保留的终端：会话断开后 PowerShell 继续运行，输出暂存在有上限的缓冲区。
#[derive(Clone)]
pub struct TerminalManager {
    inner: Arc<TerminalInner>,
}

struct TerminalInner {
    session: AsyncMutex<Option<TerminalSession>>,
    output: Mutex<VecDeque<u8>>,
    running: AtomicBool,
}

impl Default for TerminalManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(TerminalInner {
                session: AsyncMutex::new(None),
                output: Mutex::new(VecDeque::new()),
                running: AtomicBool::new(false),
            }),
        }
    }

    pub fn is_running(&self) -> bool {
        self.inner.running.load(Ordering::Acquire)
    }

    /// 复用仍在运行的终端；否则启动新的 PowerShell。返回是否复用了现有终端。
    pub async fn open(&self, cols: u16, rows: u16) -> Result<bool> {
        let mut guard = self.inner.session.lock().await;
        let alive = match guard.as_mut() {
            Some(session) => session.try_wait().ok().flatten().is_none(),
            None => false,
        };
        if alive && self.is_running() {
            return Ok(true);
        }
        if let Some(mut old) = guard.take() {
            old.close();
        }
        self.inner.running.store(false, Ordering::Release);
        self.inner
            .output
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        let (session, mut events) = TerminalSession::spawn(cols, rows).await?;
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                if let TerminalEvent::Output(data) = event {
                    let mut output = inner
                        .output
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    output.extend(data);
                    while output.len() > MAX_OUTPUT_BYTES {
                        output.pop_front();
                    }
                }
            }
        });
        *guard = Some(session);
        self.inner.running.store(true, Ordering::Release);
        Ok(false)
    }

    pub async fn write(&self, data: &[u8]) -> Result<()> {
        let mut guard = self.inner.session.lock().await;
        let session = guard.as_mut().context("终端未运行")?;
        session.write(data).await
    }

    /// 取走尚未发送给主控端的输出（断线期间产生的也会保留，最多 [MAX_OUTPUT_BYTES]）。
    pub fn drain_output(&self) -> Vec<u8> {
        let mut output = self
            .inner
            .output
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        output.drain(..).collect()
    }

    /// 检查并消费进程退出码；没有退出时返回 `None`。
    pub async fn poll_exit(&self) -> Result<Option<i32>> {
        let mut guard = self.inner.session.lock().await;
        let status = if let Some(session) = guard.as_mut() {
            session.try_wait()?
        } else {
            None
        };
        if status.is_some() {
            *guard = None;
            self.inner.running.store(false, Ordering::Release);
        }
        Ok(status)
    }

    pub async fn close(&self) {
        let mut guard = self.inner.session.lock().await;
        if let Some(mut session) = guard.take() {
            session.close();
        }
        self.inner.running.store(false, Ordering::Release);
    }
}

const MAX_OUTPUT_BYTES: usize = 512 * 1024;

fn spawn_reader<R>(mut reader: R, tx: UnboundedSender<TerminalEvent>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    if tx
                        .send(TerminalEvent::Output(buffer[..read].to_vec()))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = tx.send(TerminalEvent::Eof);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::timeout;

    #[tokio::test]
    async fn powershell_echoes_through_pipe_terminal() {
        let (mut terminal, mut rx) = TerminalSession::spawn(80, 24).await.expect("spawn");
        // 等 PowerShell 完成首次初始化；真实用户输入通常远慢于此。
        tokio::time::sleep(Duration::from_millis(150)).await;
        terminal
            .write(b"echo mz-terminal-ok\r\n")
            .await
            .expect("write");
        let mut output = Vec::new();
        for _ in 0..12 {
            match timeout(Duration::from_millis(400), rx.recv()).await {
                Ok(Some(TerminalEvent::Output(data))) => {
                    output.extend_from_slice(&data);
                    if String::from_utf8_lossy(&output).contains("mz-terminal-ok") {
                        break;
                    }
                }
                Ok(Some(TerminalEvent::Eof)) | Ok(None) => break,
                Err(_) => break,
            }
        }
        assert!(
            String::from_utf8_lossy(&output).contains("mz-terminal-ok"),
            "未收到 PowerShell 输出: {:?}",
            String::from_utf8_lossy(&output)
        );
    }
}
