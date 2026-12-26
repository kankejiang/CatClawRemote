//! 被控端远程终端。
//!
//! 优先使用 Windows ConPTY（伪终端：VT/ANSI、行编辑、resize）；创建伪终端或子进程失败时
//! 自动回退到 PowerShell stdin/stdout 管道。现有主控端 UI 只显示纯文本，因此
//! [`TerminalManager`] 在缓存输出前会过滤 ANSI/OSC 控制序列；后续若增加真正的终端 UI，
//! 可以在协议能力位中改为接收原始字节。

use anyhow::{bail, Context, Result};
use std::collections::VecDeque;
use std::os::windows::io::FromRawHandle;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::Mutex as AsyncMutex;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, STILL_ACTIVE};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Console::{
    ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
    InitializeProcThreadAttributeList, TerminateProcess, UpdateProcThreadAttribute,
    EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
};

/// 终端读取线程产生的事件。
#[derive(Debug)]
pub enum TerminalEvent {
    Output(Vec<u8>),
    Eof,
}

/// 一个终端会话：优先 ConPTY，失败时回退管道。
pub struct TerminalSession {
    backend: TerminalBackend,
}

enum TerminalBackend {
    ConPty(ConPtySession),
    Pipe(PipeSession),
}

impl TerminalSession {
    /// 启动 PowerShell。默认使用 ConPTY；ConPTY 不可用时回退到管道。
    pub async fn spawn(cols: u16, rows: u16) -> Result<(Self, UnboundedReceiver<TerminalEvent>)> {
        let (tx, rx) = mpsc::unbounded_channel();
        match ConPtySession::spawn(cols, rows, tx.clone()).await {
            Ok(session) => {
                tracing::info!(backend = "conpty", cols, rows, "远程终端已启动");
                Ok((
                    Self {
                        backend: TerminalBackend::ConPty(session),
                    },
                    rx,
                ))
            }
            Err(error) => {
                tracing::warn!(%error, "ConPTY 终端启动失败，回退 PowerShell 管道终端");
                let session = PipeSession::spawn(cols, rows, tx).await?;
                tracing::info!(backend = "pipe", cols, rows, "远程终端已启动");
                Ok((
                    Self {
                        backend: TerminalBackend::Pipe(session),
                    },
                    rx,
                ))
            }
        }
    }

    pub fn backend_name(&self) -> &'static str {
        match &self.backend {
            TerminalBackend::ConPty(_) => "conpty",
            TerminalBackend::Pipe(_) => "pipe",
        }
    }

    pub fn size(&self) -> (u16, u16) {
        match &self.backend {
            TerminalBackend::ConPty(session) => session.size(),
            TerminalBackend::Pipe(session) => session.size(),
        }
    }

    /// 向终端写数据（命令或按键字节）。
    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        match &mut self.backend {
            TerminalBackend::ConPty(session) => session.write(data).await,
            TerminalBackend::Pipe(session) => session.write(data).await,
        }
    }

    /// 调整伪终端尺寸；管道终端只记录尺寸（无法真正 resize）。
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        match &mut self.backend {
            TerminalBackend::ConPty(session) => session.resize(cols, rows),
            TerminalBackend::Pipe(session) => {
                session.resize(cols, rows);
                Ok(())
            }
        }
    }

    /// 不等待地检查子进程是否退出，返回退出码。
    pub fn try_wait(&mut self) -> Result<Option<i32>> {
        match &mut self.backend {
            TerminalBackend::ConPty(session) => session.try_wait(),
            TerminalBackend::Pipe(session) => session.try_wait(),
        }
    }

    /// 终止终端进程。
    pub fn close(&mut self) {
        match &mut self.backend {
            TerminalBackend::ConPty(session) => session.close(),
            TerminalBackend::Pipe(session) => session.close(),
        }
    }
}

/// 管道终端：PowerShell 子进程 + stdin/stdout/stderr 管道（ConPTY 失败时的回退）。
struct PipeSession {
    child: Child,
    stdin: ChildStdin,
    cols: u16,
    rows: u16,
}

impl PipeSession {
    async fn spawn(cols: u16, rows: u16, tx: UnboundedSender<TerminalEvent>) -> Result<Self> {
        let mut command = Command::new(powershell_executable());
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
            .write(b"[Console]::InputEncoding=[Text.Encoding]::UTF8; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'\r\n")
            .await?;
        Ok(session)
    }

    fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.stdin.write_all(data).await.context("写入终端失败")?;
        self.stdin.flush().await.context("刷新终端输入失败")?;
        Ok(())
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.cols = cols;
        self.rows = rows;
    }

    fn try_wait(&mut self) -> Result<Option<i32>> {
        Ok(self
            .child
            .try_wait()
            .context("查询终端进程状态失败")?
            .and_then(|status| status.code()))
    }

    fn close(&mut self) {
        let _ = self.child.start_kill();
    }
}

impl Drop for PipeSession {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// ConPTY 终端：Windows 伪控制台 + 一个 PowerShell 子进程。
struct ConPtySession {
    /// 伪控制台句柄；关闭后置 `None`，避免 Drop 重复释放。
    hpc: Option<HPCON>,
    /// 子进程句柄；进程退出后置 `None`。
    process: Option<SendHandle>,
    stdin: tokio::fs::File,
    cols: u16,
    rows: u16,
}

impl ConPtySession {
    async fn spawn(cols: u16, rows: u16, tx: UnboundedSender<TerminalEvent>) -> Result<Self> {
        let mut session = Self::start(cols, rows, tx)?;
        // 设置 UTF-8 输出并关闭 PowerShell 进度条；ConPTY 前端会按 VT 规则渲染/转发。
        session
            .write(b"[Console]::InputEncoding=[Text.Encoding]::UTF8; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'\r\n")
            .await?;
        Ok(session)
    }

    /// 同步创建管道、伪控制台和子进程；返回后不再持有非 `Send` 的裸句柄。
    fn start(cols: u16, rows: u16, tx: UnboundedSender<TerminalEvent>) -> Result<Self> {
        let cols = cols.clamp(1, 500);
        let rows = rows.clamp(1, 300);
        let size = COORD {
            X: cols as i16,
            Y: rows as i16,
        };

        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: windows::core::BOOL(0),
        };
        let mut input_read = HANDLE::default();
        let mut input_write = HANDLE::default();
        unsafe { CreatePipe(&mut input_read, &mut input_write, Some(&attributes), 0) }
            .context("创建 ConPTY 输入管道失败")?;
        let mut output_read = HANDLE::default();
        let mut output_write = HANDLE::default();
        if let Err(error) =
            unsafe { CreatePipe(&mut output_read, &mut output_write, Some(&attributes), 0) }
        {
            close_handle(input_read);
            close_handle(input_write);
            close_handle(output_read);
            close_handle(output_write);
            return Err(error).context("创建 ConPTY 输出管道失败");
        }

        // 不设置 PSEUDOCONSOLE_INHERIT_CURSOR：该标志要求宿主回复 ESC[6n 光标查询，
        // 现有纯文本主控端不处理，会导致伪终端等待查询而看不到输出。
        const PSEUDOCONSOLE_FLAGS: u32 = 0;
        let hpc = match unsafe {
            CreatePseudoConsole(size, input_read, output_write, PSEUDOCONSOLE_FLAGS)
        } {
            Ok(hpc) => hpc,
            Err(error) => {
                close_handle(input_read);
                close_handle(input_write);
                close_handle(output_read);
                close_handle(output_write);
                return Err(error).context("CreatePseudoConsole 失败");
            }
        };
        let process = match spawn_powershell(&hpc) {
            Ok(process) => process,
            Err(error) => {
                close_handle(input_read);
                close_handle(output_write);
                close_handle(input_write);
                close_handle(output_read);
                unsafe { ClosePseudoConsole(hpc) };
                return Err(error);
            }
        };
        // 伪控制台已在 CreateProcess 时接管输入读端/输出写端；关闭本进程内的副本，
        // 这样子进程退出、伪控制台关闭输出句柄时，读取端能正确收到 EOF。
        close_handle(input_read);
        close_handle(output_write);

        // SAFETY: `input_write` / `output_read` 是刚创建且未被其他对象接管的管道句柄。
        let stdin = unsafe { std::fs::File::from_raw_handle(input_write.0) };
        let stdout = unsafe { std::fs::File::from_raw_handle(output_read.0) };
        spawn_blocking_reader(stdout, tx);

        Ok(Self {
            hpc: Some(hpc),
            process: Some(SendHandle(process)),
            stdin: tokio::fs::File::from_std(stdin),
            cols,
            rows,
        })
    }

    fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.stdin.write_all(data).await.context("写入终端失败")?;
        self.stdin.flush().await.context("刷新终端输入失败")?;
        Ok(())
    }

    fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        let Some(hpc) = self.hpc else {
            bail!("ConPTY 已关闭");
        };
        let cols = cols.clamp(1, 500);
        let rows = rows.clamp(1, 300);
        unsafe {
            ResizePseudoConsole(
                hpc,
                COORD {
                    X: cols as i16,
                    Y: rows as i16,
                },
            )
        }
        .context("调整 ConPTY 尺寸失败")?;
        self.cols = cols;
        self.rows = rows;
        Ok(())
    }

    fn try_wait(&mut self) -> Result<Option<i32>> {
        let Some(process) = self.process.as_ref() else {
            return Ok(None);
        };
        let process = process.0;
        let mut code = 0u32;
        unsafe { GetExitCodeProcess(process, &mut code) }.context("查询终端进程状态失败")?;
        if code == STILL_ACTIVE.0 as u32 {
            return Ok(None);
        }
        close_handle(process);
        self.process = None;
        Ok(Some(code as i32))
    }

    fn close(&mut self) {
        if let Some(process) = self.process.take() {
            let _ = unsafe { TerminateProcess(process.0, 1) };
            close_handle(process.0);
        }
        if let Some(hpc) = self.hpc.take() {
            unsafe { ClosePseudoConsole(hpc) };
        }
    }
}

impl Drop for ConPtySession {
    fn drop(&mut self) {
        self.close();
    }
}

/// 把进程句柄标记为可在 Tokio 任务间传递（HANDLE 本身只是内核对象索引）。
struct SendHandle(HANDLE);

// SAFETY: 句柄可在任意线程使用；`TerminalManager` 用异步互斥锁串行访问会话。
unsafe impl Send for SendHandle {}

fn close_handle(handle: HANDLE) {
    if !handle.is_invalid() {
        let _ = unsafe { CloseHandle(handle) };
    }
}

/// 用 `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` 启动 `powershell.exe`。
fn spawn_powershell(hpc: &HPCON) -> Result<HANDLE> {
    let mut attribute_size = 0usize;
    // 第一次调用只取所需缓冲区大小，失败并设置 ERROR_INSUFFICIENT_BUFFER 是预期行为。
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut attribute_size) };
    if attribute_size == 0 {
        bail!(
            "InitializeProcThreadAttributeList 未返回缓冲区大小: {}",
            std::io::Error::last_os_error()
        );
    }
    let mut attribute_buffer = vec![0u8; attribute_size];
    let attribute_list = LPPROC_THREAD_ATTRIBUTE_LIST(attribute_buffer.as_mut_ptr().cast());

    let result = (|| -> Result<HANDLE> {
        unsafe {
            InitializeProcThreadAttributeList(Some(attribute_list), 1, None, &mut attribute_size)
        }
        .context("初始化进程属性列表失败")?;

        unsafe {
            UpdateProcThreadAttribute(
                attribute_list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                // `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` 的 lpValue 直接传 HPCON 句柄值，
                // 不是传指向 HPCON 的指针（与 Microsoft 示例/portable-pty 一致）。
                Some(hpc.0 as usize as *const core::ffi::c_void),
                std::mem::size_of::<HPCON>(),
                None,
                None,
            )
        }
        .context("绑定 ConPTY 到子进程失败")?;

        let mut startup_info = STARTUPINFOEXW::default();
        startup_info.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        // 父进程的标准句柄可能被重定向（服务、IDE、终端器、CI）。若不显式告诉子进程忽略
        // 继承的句柄，PowerShell 会把输出写到父进程继承的 stdout，而不是 ConPTY 管道，
        // 表现为伪终端一直读不到数据。见 Microsoft Creating a Pseudoconsole session 的已知陷阱。
        startup_info.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
        startup_info.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup_info.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup_info.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup_info.lpAttributeList = attribute_list;

        let program = powershell_executable();
        let program_text = program.to_string_lossy();
        let mut command_line: Vec<u16> = format!("\"{program_text}\" -NoLogo -NoProfile")
            .encode_utf16()
            .collect();
        command_line.push(0);
        let mut application_name: Vec<u16> = program_text.encode_utf16().collect();
        application_name.push(0);
        let mut process_info = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR(application_name.as_ptr()),
                Some(PWSTR(command_line.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT,
                None,
                PCWSTR::null(),
                (&startup_info as *const STARTUPINFOEXW).cast::<STARTUPINFOW>(),
                &mut process_info,
            )
        }
        .context("CreateProcessW(powershell.exe) 失败")?;

        close_handle(process_info.hThread);
        Ok(process_info.hProcess)
    })();

    unsafe { DeleteProcThreadAttributeList(attribute_list) };
    result
}

/// 定位 powershell.exe。直接 `CreateProcessW` 不依赖父进程 PATH 的系统目录搜索规则，
/// 因此显式给出 System32 下的绝对路径，避免某些服务/测试进程里出现 ERROR_FILE_NOT_FOUND。
fn powershell_executable() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("C:\\Windows"));
    let candidate = root
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    if candidate.is_file() {
        candidate
    } else {
        std::path::PathBuf::from("powershell.exe")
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
    sanitizer: Mutex<TerminalSanitizer>,
    backend: Mutex<Option<&'static str>>,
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
                sanitizer: Mutex::new(TerminalSanitizer::default()),
                backend: Mutex::new(None),
                running: AtomicBool::new(false),
            }),
        }
    }

    pub fn is_running(&self) -> bool {
        self.inner.running.load(Ordering::Acquire)
    }

    /// 当前终端的后端：`conpty` / `pipe`；未运行或已退出时为 `None`。
    pub fn backend_name(&self) -> Option<&'static str> {
        *self
            .inner
            .backend
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 复用仍在运行的终端；否则启动新的终端。返回是否复用了现有终端。
    pub async fn open(&self, cols: u16, rows: u16) -> Result<bool> {
        let mut guard = self.inner.session.lock().await;
        let alive = match guard.as_mut() {
            Some(session) => session.try_wait().ok().flatten().is_none(),
            None => false,
        };
        if alive && self.is_running() {
            if let Some(session) = guard.as_mut() {
                // 重新打开时按当前 UI 尺寸调整；管道终端只记录尺寸。
                let _ = session.resize(cols.max(1), rows.max(1));
            }
            return Ok(true);
        }
        if let Some(mut old) = guard.take() {
            old.close();
        }
        *self
            .inner
            .backend
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.inner.running.store(false, Ordering::Release);
        self.inner
            .output
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.inner
            .sanitizer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .reset();
        let (session, mut events) = TerminalSession::spawn(cols.max(1), rows.max(1)).await?;
        let backend = session.backend_name();
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                if let TerminalEvent::Output(data) = event {
                    let mut filtered = Vec::with_capacity(data.len());
                    inner
                        .sanitizer
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push(&data, &mut filtered);
                    let mut output = inner
                        .output
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    output.extend(filtered);
                    while output.len() > MAX_OUTPUT_BYTES {
                        output.pop_front();
                    }
                }
            }
        });
        *guard = Some(session);
        *self
            .inner
            .backend
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(backend);
        self.inner.running.store(true, Ordering::Release);
        Ok(false)
    }

    pub async fn write(&self, data: &[u8]) -> Result<()> {
        let mut guard = self.inner.session.lock().await;
        let session = guard.as_mut().context("终端未运行")?;
        session.write(data).await
    }

    /// 调整终端尺寸（ConPTY 真正 resize；管道终端只记录）。
    pub async fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let mut guard = self.inner.session.lock().await;
        let session = guard.as_mut().context("终端未运行")?;
        session.resize(cols.max(1), rows.max(1))
    }

    /// 取走尚未发送给主控端的输出（断线期间产生的也会保留，最多 [MAX_OUTPUT_BYTES]）。
    pub fn drain_output(&self) -> Vec<u8> {
        self.drain_output_chunk(usize::MAX)
    }

    /// 最多取走 `max_bytes` 字节；剩余输出留待下一轮，避免一次性占满控制通道。
    pub fn drain_output_chunk(&self, max_bytes: usize) -> Vec<u8> {
        let mut output = self
            .inner
            .output
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let take = utf8_chunk_len(output.make_contiguous(), max_bytes);
        output.drain(..take).collect()
    }

    /// 尚有未发送的终端输出。
    pub fn has_pending_output(&self) -> bool {
        !self
            .inner
            .output
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty()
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
            *self
                .inner
                .backend
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
            self.inner.running.store(false, Ordering::Release);
        }
        Ok(status)
    }

    pub async fn close(&self) {
        let mut guard = self.inner.session.lock().await;
        if let Some(mut session) = guard.take() {
            session.close();
        }
        *self
            .inner
            .backend
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.inner.running.store(false, Ordering::Release);
    }
}

/// 选择不超过 `max_bytes` 的 UTF-8 字符边界，避免把中文/emoji 从中间切开。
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
    // 非法/不完整 UTF-8：至少前进 max_bytes，避免一直卡在 0。
    if take == 0 && max_bytes > 0 {
        max_bytes.min(output.len())
    } else {
        take
    }
}

const MAX_OUTPUT_BYTES: usize = 512 * 1024;

/// 把终端原始输出过滤成纯文本：去掉 CSI/OSC 等 ANSI 序列、回车和除 LF/TAB 外的控制字符。
///
/// 现有 Android/桌面终端面板是纯文本视图；真正的 ANSI 终端 UI 可按协议能力位切换为原始字节。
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
    fn reset(&mut self) {
        self.state = SanitizerState::Normal;
    }

    fn push(&mut self, input: &[u8], out: &mut Vec<u8>) {
        for &byte in input {
            match self.state {
                SanitizerState::Normal => {
                    if byte == 0x1b {
                        self.state = SanitizerState::Escape;
                    } else if byte == b'\r' {
                        // CRLF 统一成 LF；单独的 CR 用于进度覆盖，纯文本视图直接丢弃。
                    } else if byte == b'\n' || byte == b'\t' {
                        out.push(byte);
                    } else if byte < 0x20 || byte == 0x7f {
                        // 其他控制字符不显示。
                    } else {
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

/// 用专用阻塞线程读取 ConPTY 输出，避免 Tokio 阻塞线程池在同步管道上排队。
fn spawn_blocking_reader(mut reader: std::fs::File, tx: UnboundedSender<TerminalEvent>) {
    std::thread::Builder::new()
        .name("mz-conpty-reader".to_string())
        .spawn(move || {
            use std::io::Read;
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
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
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::timeout;

    async fn read_until(
        rx: &mut UnboundedReceiver<TerminalEvent>,
        needle: &str,
        attempts: usize,
    ) -> String {
        let mut output = Vec::new();
        for _ in 0..attempts {
            match timeout(Duration::from_millis(500), rx.recv()).await {
                Ok(Some(TerminalEvent::Output(data))) => {
                    output.extend_from_slice(&data);
                    if String::from_utf8_lossy(&output).contains(needle) {
                        break;
                    }
                }
                Ok(Some(TerminalEvent::Eof)) | Ok(None) => break,
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&output).into_owned()
    }

    #[tokio::test]
    async fn conpty_backend_starts() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut session = ConPtySession::spawn(80, 24, tx)
            .await
            .unwrap_or_else(|error| panic!("ConPTY 启动失败: {error:#}"));
        assert_eq!(session.size(), (80, 24));
        session.close();
    }

    #[tokio::test]
    async fn terminal_uses_conpty_and_echoes_command() {
        let (mut terminal, mut rx) = TerminalSession::spawn(80, 24).await.expect("spawn");
        assert_eq!(terminal.backend_name(), "conpty");
        // 等 PowerShell 完成首次初始化；真实用户输入通常远慢于此。
        tokio::time::sleep(Duration::from_millis(600)).await;
        terminal.resize(100, 30).expect("resize");
        terminal
            .write(b"echo mz-terminal-ok\r\n")
            .await
            .expect("write");
        let output = read_until(&mut rx, "mz-terminal-ok", 16).await;
        assert!(
            output.contains("mz-terminal-ok"),
            "未收到 ConPTY 输出: {output:?}"
        );
    }

    #[tokio::test]
    async fn pipe_terminal_fallback_echoes_command() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut terminal = PipeSession::spawn(80, 24, tx).await.expect("spawn");
        tokio::time::sleep(Duration::from_millis(500)).await;
        terminal.write(b"echo mz-pipe-ok\r\n").await.expect("write");
        let output = read_until(&mut rx, "mz-pipe-ok", 16).await;
        assert!(
            output.contains("mz-pipe-ok"),
            "未收到管道终端输出: {output:?}"
        );
    }

    #[test]
    fn conpty_pipe_roundtrip() {
        use std::io::{Read, Write};
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: windows::core::BOOL(0),
        };
        let mut read = HANDLE::default();
        let mut write = HANDLE::default();
        unsafe { CreatePipe(&mut read, &mut write, Some(&attributes), 0) }.expect("pipe");
        let mut read = unsafe { std::fs::File::from_raw_handle(read.0) };
        let mut write = unsafe { std::fs::File::from_raw_handle(write.0) };
        write.write_all(b"mz-pipe").expect("write");
        let mut buffer = [0u8; 16];
        let n = read.read(&mut buffer).expect("read");
        assert_eq!(&buffer[..n], b"mz-pipe");
    }

    #[test]
    fn sanitizer_removes_ansi_and_control_sequences() {
        let mut sanitizer = TerminalSanitizer::default();
        let mut out = Vec::new();
        sanitizer.push(
            b"\x1b[?25l\x1b]0;title\x07PS C:\\> \x1b[32mok\x1b[0m\r\n",
            &mut out,
        );
        assert_eq!(String::from_utf8(out).unwrap(), "PS C:\\> ok\n");
    }

    #[test]
    fn sanitizer_handles_split_escape_sequences() {
        let mut sanitizer = TerminalSanitizer::default();
        let mut out = Vec::new();
        sanitizer.push(b"before\x1b[3", &mut out);
        sanitizer.push(b"1mred\x1b[0m", &mut out);
        sanitizer.push(b"after", &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), "beforeredafter");
    }

    #[tokio::test]
    async fn manager_keeps_output_plain_text_and_resizes() {
        let manager = TerminalManager::new();
        assert!(!manager.open(80, 24).await.expect("open"));
        assert_eq!(manager.backend_name(), Some("conpty"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        manager.resize(100, 30).await.expect("resize");
        manager
            .write(b"echo mz-manager-ok\r\n")
            .await
            .expect("write");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        let mut output = Vec::new();
        while tokio::time::Instant::now() < deadline {
            output.extend(manager.drain_output());
            if String::from_utf8_lossy(&output).contains("mz-manager-ok") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let text = String::from_utf8_lossy(&output);
        assert!(text.contains("mz-manager-ok"), "未收到输出: {text:?}");
        assert!(
            !text.as_bytes().contains(&0x1b),
            "TerminalManager 输出应已过滤 ANSI: {text:?}"
        );
        manager.close().await;
        assert_eq!(manager.backend_name(), None);
    }

    #[test]
    fn manager_drains_output_in_bounded_chunks() {
        let manager = TerminalManager::new();
        {
            let mut output = manager
                .inner
                .output
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            output.extend(0u8..100);
        }
        assert!(manager.has_pending_output());
        assert_eq!(
            manager.drain_output_chunk(30),
            (0u8..30).collect::<Vec<_>>()
        );
        assert!(manager.has_pending_output());
        assert_eq!(
            manager.drain_output_chunk(usize::MAX),
            (30u8..100).collect::<Vec<_>>()
        );
        assert!(!manager.has_pending_output());
    }

    #[tokio::test]
    async fn manager_roundtrips_utf8_terminal_text() {
        let manager = TerminalManager::new();
        assert!(!manager.open(100, 30).await.expect("open"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        manager
            .write("echo 猫爪-中文-ok\r\n".as_bytes())
            .await
            .expect("write");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        let mut output = Vec::new();
        while tokio::time::Instant::now() < deadline {
            output.extend(manager.drain_output());
            if String::from_utf8_lossy(&output).contains("猫爪-中文-ok") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let text = String::from_utf8_lossy(&output);
        assert!(text.contains("猫爪-中文-ok"), "未收到 UTF-8 输出: {text:?}");
        assert!(
            !text.as_bytes().contains(&0x1b),
            "TerminalManager 输出应已过滤 ANSI: {text:?}"
        );
        manager.close().await;
    }

    #[test]
    fn output_chunks_preserve_utf8_character_boundaries() {
        let text = "A中B".as_bytes();
        assert_eq!(utf8_chunk_len(text, 1), 1);
        assert_eq!(utf8_chunk_len(text, 2), 1, "不能切开三字节中文");
        assert_eq!(utf8_chunk_len(text, 3), 1);
        assert_eq!(utf8_chunk_len(text, 4), 4);
        assert_eq!(utf8_chunk_len(text, 5), 5);
    }
}
