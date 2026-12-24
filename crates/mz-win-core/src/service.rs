//! Windows Service 与交互会话 Agent（T3.8）。
//!
//! - 服务以 `LocalSystem` 运行（SCM 自动启动），不直接抓屏/注入输入，而是监督当前活动会话的
//!   Agent 进程（`mz-host --agent`）。
//! - 有已登录用户活跃会话时，用 `WTSQueryUserToken` + `DuplicateTokenEx` +
//!   `CreateProcessAsUserW` 在该会话的 `winsta0\default` 桌面启动 Agent；无用户令牌的登录界面
//!   会话（活动控制台）回退为复制服务自身 `SYSTEM` 令牌、设置 `TokenSessionId` 并在
//!   `winsta0\Winlogon` 桌面启动 Agent。
//! - Agent 退出或会话身份变化时按指数退避重启；服务停止时终止全部 Agent 并清理进程句柄。
//! - 服务配置保存 Agent 普通参数与 DPAPI（机器作用域）加密的一次性密码；Agent 密码通过进程
//!   环境变量 `MZ_HOST_PASSWORD` 传入，不出现在命令行中。

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_ACCESS_DENIED, ERROR_FAILED_SERVICE_CONTROLLER_CONNECT,
    ERROR_NOT_ALL_ASSIGNED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_EXISTS, ERROR_SERVICE_NOT_ACTIVE, ERROR_SERVICE_SPECIFIC_ERROR, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN,
    CRYPT_INTEGER_BLOB,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, DuplicateTokenEx, LookupPrivilegeValueW, SecurityImpersonation,
    SetTokenInformation, TokenPrimary, TokenSessionId, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_ALL_ACCESS, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSActive, WTSConnected, WTSEnumerateSessionsW, WTSFreeMemory, WTSGetActiveConsoleSessionId,
    WTSQueryUserToken, WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW,
};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, RegisterServiceCtrlHandlerExW,
    SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW, SC_MANAGER_ALL_ACCESS,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
    SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOP,
    SERVICE_STOPPED, SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken,
    TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT,
    PROCESS_INFORMATION, STARTUPINFOW,
};

/// 默认 Windows 服务名。
pub const DEFAULT_SERVICE_NAME: &str = "CatClawRemoteHost";
/// 服务显示名。
pub const DEFAULT_SERVICE_DISPLAY_NAME: &str = "猫爪远程被控服务";
/// 服务描述（写入 SCM）。
pub const SERVICE_DESCRIPTION: &str =
    "猫爪远程 Windows 被控服务（LocalSystem）：监督每个活动登录会话的交互 Agent，提供远程画面/输入/文件/音频能力。";
/// 服务向 Agent 传递一次性密码的环境变量名。
pub const SERVICE_PASSWORD_ENV: &str = "MZ_HOST_PASSWORD";

/// 服务句柄删除权限（标准 DELETE = 0x00010000）。
const SERVICE_DELETE_ACCESS: u32 = 0x0001_0000;
const SERVICE_POLL_INTERVAL: Duration = Duration::from_millis(250);
const AGENT_MIN_BACKOFF: Duration = Duration::from_secs(2);
const AGENT_MAX_BACKOFF: Duration = Duration::from_secs(30);
const AGENT_STABLE_RUN: Duration = Duration::from_secs(30);
const SERVICE_STOP_TIMEOUT: Duration = Duration::from_secs(10);
const SERVICE_START_TIMEOUT: Duration = Duration::from_secs(15);
const SERVICE_DELETE_TIMEOUT: Duration = Duration::from_secs(5);

/// `%ProgramData%\CatClawRemote\service.json`（回退 `C:\ProgramData\...`）。
pub fn default_service_config_path() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("CatClawRemote")
        .join("service.json")
}

/// 服务监督器日志：`%ProgramData%\CatClawRemote\logs\service.log`。
pub fn default_service_log_path() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("CatClawRemote")
        .join("logs")
        .join("service.log")
}

/// Agent 日志：`%LOCALAPPDATA%\CatClawRemote\logs\agent.log`（回退临时目录）。
pub fn default_agent_log_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("CatClawRemote")
        .join("logs")
        .join("agent.log")
}

/// 服务配置：安装时由管理员写入，服务（LocalSystem）启动时读取并解密密码。
#[derive(Clone, Serialize, Deserialize)]
pub struct ServiceConfig {
    /// 传给 `mz-host --agent` 的普通参数（不含控制参数与密码）。
    pub agent_args: Vec<String>,
    /// DPAPI（`CRYPTPROTECT_LOCAL_MACHINE`）加密的一次性密码。
    pub password_dpapi: Vec<u8>,
}

impl std::fmt::Debug for ServiceConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceConfig")
            .field("agent_args", &self.agent_args)
            .field("password_dpapi", &"<redacted>")
            .finish()
    }
}

impl ServiceConfig {
    /// 校验 Agent 参数并加密密码生成配置。
    pub fn new(agent_args: Vec<String>, password: &str) -> Result<Self> {
        if password.is_empty() {
            bail!("服务配置密码不能为空");
        }
        if password.contains('\0') {
            bail!("服务配置密码不能包含 NUL 字符");
        }
        validate_agent_args(&agent_args)?;
        let password_dpapi = dpapi_protect_machine(password.as_bytes())?;
        Ok(Self {
            agent_args,
            password_dpapi,
        })
    }

    /// 解密返回一次性密码（仅服务进程内存使用）。
    pub fn password(&self) -> Result<String> {
        if self.password_dpapi.is_empty() {
            bail!("服务配置缺少加密密码");
        }
        let bytes = dpapi_unprotect_machine(&self.password_dpapi)?;
        String::from_utf8(bytes).context("服务配置密码不是有效 UTF-8")
    }

    /// 从 JSON 文件加载并校验配置。
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("读取服务配置失败: {}", path.display()))?;
        let config: Self = serde_json::from_str(&text)
            .with_context(|| format!("解析服务配置失败: {}", path.display()))?;
        validate_agent_args(&config.agent_args)?;
        if config.password_dpapi.is_empty() {
            bail!("服务配置缺少加密密码: {}", path.display());
        }
        Ok(config)
    }

    /// 写入配置（先写 `.tmp` 再原子替换）。
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("创建服务配置目录失败: {}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self).context("序列化服务配置失败")?;
        let mut tmp_os = path.as_os_str().to_os_string();
        tmp_os.push(".tmp");
        let tmp = PathBuf::from(tmp_os);
        std::fs::write(&tmp, json)
            .with_context(|| format!("写入服务配置临时文件失败: {}", tmp.display()))?;
        if let Err(err) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("替换服务配置失败: {}", path.display()));
        }
        Ok(())
    }
}

fn validate_agent_args(args: &[String]) -> Result<()> {
    for arg in args {
        if matches!(
            arg.as_str(),
            "--service"
                | "--agent"
                | "--install-service"
                | "--uninstall-service"
                | "--service-status"
                | "--service-name"
                | "--service-config"
                | "--password"
        ) || arg.starts_with("--password=")
        {
            bail!("服务 Agent 参数不能包含控制参数或密码参数: {arg}");
        }
    }
    Ok(())
}

fn validate_service_name(service_name: &str) -> Result<()> {
    if service_name.is_empty() || service_name.len() > 256 {
        bail!("服务名长度需在 1..=256 字节");
    }
    if service_name.contains(['/', '\\', '\0']) {
        bail!("服务名不能包含路径分隔符或 NUL: {service_name}");
    }
    Ok(())
}

/// 将服务配置 ACL 限制为 SYSTEM 与 Administrators 完全控制（移除继承）。
pub fn restrict_service_config_permissions(path: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("icacls")
        .arg(path)
        .args([
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:F",
            "*S-1-5-32-544:F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("执行 icacls 设置服务配置权限失败")?;
    if !output.status.success() {
        bail!(
            "icacls 设置服务配置权限失败（状态 {}）: {} {}",
            output.status,
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn dpapi_protect_machine(plain: &[u8]) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).context("服务密码过长")?,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` 指向本次调用期间有效的 `plain`；`output` 为 DPAPI 分配，成功后用 LocalFree 释放。
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE,
            &mut output,
        )
    };
    if ok == 0 {
        bail!(
            "CryptProtectData 失败（错误码 {}）",
            std::io::Error::last_os_error()
        );
    }
    let result = if output.pbData.is_null() {
        Vec::new()
    } else {
        // SAFETY: 成功返回时 pbData 指向 cbData 字节的有效缓冲区。
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec()
    };
    if !output.pbData.is_null() {
        // SAFETY: pbData 由 DPAPI 分配，必须用 LocalFree 释放。
        unsafe { LocalFree(output.pbData as _) };
    }
    Ok(result)
}

fn dpapi_unprotect_machine(blob: &[u8]) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(blob.len()).context("服务密码密文过长")?,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` 指向本次调用期间有效的 `blob`；`output` 为 DPAPI 分配，成功后用 LocalFree 释放。
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE,
            &mut output,
        )
    };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
            bail!("CryptUnprotectData 失败（权限不足或 DPAPI 机器密钥不匹配）: {err}");
        }
        bail!("CryptUnprotectData 失败（错误码 {err}）");
    }
    let result = if output.pbData.is_null() {
        Vec::new()
    } else {
        // SAFETY: 成功返回时 pbData 指向 cbData 字节的有效缓冲区。
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec()
    };
    if !output.pbData.is_null() {
        // SAFETY: pbData 由 DPAPI 分配，必须用 LocalFree 释放。
        unsafe { LocalFree(output.pbData as _) };
    }
    Ok(result)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_os(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// 按 Windows 命令行解析规则转义单个参数（必要时加双引号）。
pub fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|ch| matches!(ch, ' ' | '\t' | '"')) {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
                out.push('\\');
            }
            '"' => {
                for _ in 0..=backslashes {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            other => {
                backslashes = 0;
                out.push(other);
            }
        }
    }
    if backslashes > 0 {
        for _ in 0..backslashes {
            out.push('\\');
        }
    }
    out.push('"');
    out
}

fn build_agent_command_line(exe: &Path, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 2);
    parts.push(quote_windows_arg(&exe.as_os_str().to_string_lossy()));
    parts.push("--agent".to_string());
    for arg in args {
        parts.push(quote_windows_arg(arg));
    }
    parts.join(" ")
}

fn build_service_image_path(exe: &Path, service_name: &str, config_path: &Path) -> String {
    format!(
        "{} --service --service-name {} --service-config {}",
        quote_windows_arg(&exe.as_os_str().to_string_lossy()),
        quote_windows_arg(service_name),
        quote_windows_arg(&config_path.as_os_str().to_string_lossy())
    )
}

/// 读取环境块（Unicode 双 NUL 结尾）为 UTF-16 切片；限制最大 1M UTF-16 单元。
unsafe fn read_env_block(ptr: *const c_void) -> Vec<u16> {
    if ptr.is_null() {
        return vec![0, 0];
    }
    let mut length = 0usize;
    let mut previous_zero = false;
    let limit = 1 << 20;
    // SAFETY: 调用方保证 `ptr` 指向有效的 CreateEnvironmentBlock 返回块。
    unsafe {
        while length < limit {
            let value = *(ptr as *const u16).add(length);
            length += 1;
            if value == 0 {
                if previous_zero {
                    break;
                }
                previous_zero = true;
            } else {
                previous_zero = false;
            }
        }
        std::slice::from_raw_parts(ptr as *const u16, length).to_vec()
    }
}

fn parse_env_entries(block: &[u16]) -> Vec<String> {
    let mut entries = Vec::new();
    let mut start = 0usize;
    for (index, value) in block.iter().enumerate() {
        if *value == 0 {
            if index == start {
                break;
            }
            entries.push(String::from_utf16_lossy(&block[start..index]));
            start = index + 1;
        }
    }
    entries
}

fn env_entries_to_block(mut entries: Vec<String>) -> Vec<u16> {
    entries.sort_by_key(|entry| entry.to_ascii_uppercase());
    let mut block = Vec::new();
    for entry in entries {
        block.extend(entry.encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

fn inject_env_var_block(block: &[u16], key: &str, value: &str) -> Result<Vec<u16>> {
    if key.is_empty() || key.contains('=') || key.contains('\0') {
        bail!("环境变量名无效: {key:?}");
    }
    if value.contains('\0') {
        bail!("环境变量值不能包含 NUL 字符");
    }
    let mut entries = parse_env_entries(block);
    entries.retain(|entry| {
        entry
            .split_once('=')
            .map(|(name, _)| !name.eq_ignore_ascii_case(key))
            .unwrap_or(true)
    });
    entries.push(format!("{key}={value}"));
    Ok(env_entries_to_block(entries))
}

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(handle: HANDLE) -> Option<Self> {
        if handle.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 句柄由本结构独占，Drop 时关闭一次。
            unsafe { CloseHandle(self.0) };
        }
    }
}

struct OwnedScHandle(*mut c_void);

impl OwnedScHandle {
    fn new(handle: *mut c_void) -> Option<Self> {
        if handle.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for OwnedScHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: SCM/服务句柄由本结构独占，Drop 时关闭一次。
            unsafe { CloseServiceHandle(self.0) };
        }
    }
}

struct EnvBlock(*mut c_void);

impl Drop for EnvBlock {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 由 CreateEnvironmentBlock 分配，必须用 DestroyEnvironmentBlock 释放。
            unsafe { DestroyEnvironmentBlock(self.0 as *const c_void) };
        }
    }
}

fn open_scm(access: u32) -> Result<OwnedScHandle> {
    // SAFETY: 传空机器名/数据库名表示本机服务控制管理器。
    let handle = unsafe { OpenSCManagerW(null(), null(), access) };
    OwnedScHandle::new(handle).ok_or_else(|| {
        anyhow!(
            "打开 Windows 服务控制管理器失败（需要管理员权限）: {}",
            std::io::Error::last_os_error()
        )
    })
}

fn open_service(scm: *mut c_void, service_name: &str, access: u32) -> Result<OwnedScHandle> {
    validate_service_name(service_name)?;
    let name_w = wide(service_name);
    // SAFETY: `scm` 来自 open_scm，`name_w` 以 NUL 结尾且在调用期间有效。
    let handle = unsafe { OpenServiceW(scm, name_w.as_ptr(), access) };
    OwnedScHandle::new(handle).ok_or_else(|| {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
            anyhow!("Windows 服务 {service_name} 不存在")
        } else {
            anyhow!("打开 Windows 服务 {service_name} 失败: {err}")
        }
    })
}

fn query_status_handle(service: *mut c_void) -> Result<ServiceStatus> {
    let mut raw = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    let size = std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32;
    // SAFETY: `raw` 是有效可写缓冲区，大小与结构体一致。
    let ok = unsafe {
        QueryServiceStatusEx(
            service,
            SC_STATUS_PROCESS_INFO,
            &mut raw as *mut _ as *mut u8,
            size,
            &mut needed,
        )
    };
    if ok == 0 {
        bail!(
            "查询 Windows 服务状态失败: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(ServiceStatus {
        state: raw.dwCurrentState,
        exit_code: raw.dwWin32ExitCode,
        service_exit_code: raw.dwServiceSpecificExitCode,
        pid: raw.dwProcessId,
    })
}

/// 服务状态快照（供 CLI `--service-status` 与安装流程使用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceStatus {
    pub state: u32,
    pub exit_code: u32,
    pub service_exit_code: u32,
    pub pid: u32,
}

impl ServiceStatus {
    pub fn state_label(&self) -> &'static str {
        service_state_label(self.state)
    }
}

/// 服务状态常量转可读标签。
pub fn service_state_label(state: u32) -> &'static str {
    match state {
        SERVICE_STOPPED => "STOPPED",
        SERVICE_START_PENDING => "START_PENDING",
        SERVICE_STOP_PENDING => "STOP_PENDING",
        SERVICE_RUNNING => "RUNNING",
        5 => "CONTINUE_PENDING",
        6 => "PAUSE_PENDING",
        7 => "PAUSED",
        _ => "UNKNOWN",
    }
}

fn wait_for_state(
    service: *mut c_void,
    target: u32,
    timeout: Duration,
    fail_if_stopped: bool,
) -> Result<ServiceStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        let status = query_status_handle(service)?;
        if status.state == target {
            return Ok(status);
        }
        if fail_if_stopped && target == SERVICE_RUNNING && status.state == SERVICE_STOPPED {
            bail!(
                "服务启动失败（状态 STOPPED，退出码 0x{:08x} / 服务退出码 {}）",
                status.exit_code,
                status.service_exit_code
            );
        }
        if Instant::now() >= deadline {
            bail!(
                "等待服务状态 {} 超时（当前 {}，PID={}）",
                service_state_label(target),
                status.state_label(),
                status.pid
            );
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// 安装并向 SCM 注册自动启动的 Windows 服务（LocalSystem）。
pub fn install_service(service_name: &str, exe: &Path, config_path: &Path) -> Result<()> {
    validate_service_name(service_name)?;
    let scm = open_scm(SC_MANAGER_ALL_ACCESS)?;
    let image_path = build_service_image_path(exe, service_name, config_path);
    let name_w = wide(service_name);
    let display_w = wide(DEFAULT_SERVICE_DISPLAY_NAME);
    let image_w = wide(&image_path);
    // SAFETY: 所有字符串指针有效且以 NUL 结尾；NULL 表示本地系统账户、无依赖/加载组。
    let service = unsafe {
        CreateServiceW(
            scm.raw(),
            name_w.as_ptr(),
            display_w.as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            image_w.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        )
    };
    let service = match OwnedScHandle::new(service) {
        Some(handle) => handle,
        None => {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_SERVICE_EXISTS as i32) {
                bail!(
                    "Windows 服务 {service_name} 已存在，请先 --uninstall-service 或使用 --service-name 指定其他名称"
                );
            }
            bail!("创建 Windows 服务 {service_name} 失败（需要管理员权限）: {err}");
        }
    };
    let desc_w = wide(SERVICE_DESCRIPTION);
    let description = SERVICE_DESCRIPTIONW {
        lpDescription: desc_w.as_ptr() as *mut u16,
    };
    // SAFETY: `description` 与 `desc_w` 在调用期间有效。
    let ok = unsafe {
        ChangeServiceConfig2W(
            service.raw(),
            SERVICE_CONFIG_DESCRIPTION,
            &description as *const _ as *const c_void,
        )
    };
    if ok == 0 {
        tracing::debug!(
            service = service_name,
            error = %std::io::Error::last_os_error(),
            "设置服务描述失败（不影响服务安装）"
        );
    }
    tracing::info!(
        service = service_name,
        exe = %exe.display(),
        config = %config_path.display(),
        "Windows 服务已安装（自动启动，LocalSystem）"
    );
    Ok(())
}

/// 停止并删除 Windows 服务；不存在时返回明确错误。
pub fn uninstall_service(service_name: &str) -> Result<()> {
    validate_service_name(service_name)?;
    {
        let scm = open_scm(SC_MANAGER_CONNECT)?;
        let service = open_service(
            scm.raw(),
            service_name,
            SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_DELETE_ACCESS,
        )?;
        let mut raw_status = SERVICE_STATUS::default();
        // SAFETY: 服务句柄有效，状态缓冲区可写。
        let stop_ok =
            unsafe { ControlService(service.raw(), SERVICE_CONTROL_STOP, &mut raw_status) };
        if stop_ok != 0 {
            wait_for_state(service.raw(), SERVICE_STOPPED, SERVICE_STOP_TIMEOUT, false)?;
        } else {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_SERVICE_NOT_ACTIVE as i32) {
                tracing::debug!(service = service_name, %err, "发送服务停止控制失败（继续删除）");
            }
        }
        // SAFETY: `service` 已打开 DELETE 访问权限。
        let delete_ok = unsafe { DeleteService(service.raw()) };
        if delete_ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
                bail!("Windows 服务 {service_name} 不存在");
            }
            bail!("删除 Windows 服务 {service_name} 失败: {err}");
        }
    }
    // 等待服务标记删除完成（句柄关闭后进程退出，服务项消失）。
    let deadline = Instant::now() + SERVICE_DELETE_TIMEOUT;
    while Instant::now() < deadline {
        if service_status(service_name).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    tracing::info!(service = service_name, "Windows 服务已停止并删除");
    Ok(())
}

/// 启动已安装的 Windows 服务并等待进入 RUNNING（已运行视为成功）。
pub fn start_service(service_name: &str) -> Result<()> {
    validate_service_name(service_name)?;
    let scm = open_scm(SC_MANAGER_CONNECT)?;
    let service = open_service(
        scm.raw(),
        service_name,
        SERVICE_START | SERVICE_QUERY_STATUS,
    )?;
    // SAFETY: 服务句柄有效；无服务参数。
    let started = unsafe { StartServiceW(service.raw(), 0, null()) };
    if started == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_SERVICE_ALREADY_RUNNING as i32) {
            bail!("启动 Windows 服务 {service_name} 失败: {err}");
        }
    }
    let status = wait_for_state(service.raw(), SERVICE_RUNNING, SERVICE_START_TIMEOUT, true)?;
    tracing::info!(
        service = service_name,
        pid = status.pid,
        "Windows 服务已启动"
    );
    Ok(())
}

/// 查询 Windows 服务状态（要求服务已安装）。
pub fn service_status(service_name: &str) -> Result<ServiceStatus> {
    validate_service_name(service_name)?;
    let scm = open_scm(SC_MANAGER_CONNECT)?;
    let service = open_service(scm.raw(), service_name, SERVICE_QUERY_STATUS)?;
    query_status_handle(service.raw())
}

/// WTS 会话摘要（用于纯逻辑选择与测试）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WtsSessionInfo {
    pub session_id: u32,
    pub station_name: String,
    pub state: i32,
}

/// 枚举本机所有 WTS 会话。
pub fn enumerate_wts_sessions() -> Result<Vec<WtsSessionInfo>> {
    let mut pointer: *mut WTS_SESSION_INFOW = null_mut();
    let mut count = 0u32;
    // SAFETY: 输出指针由 WTS API 分配，成功后用 WTSFreeMemory 释放。
    let ok =
        unsafe { WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut pointer, &mut count) };
    if ok == 0 {
        bail!(
            "WTSEnumerateSessionsW 失败: {}",
            std::io::Error::last_os_error()
        );
    }
    if pointer.is_null() || count == 0 {
        if !pointer.is_null() {
            unsafe { WTSFreeMemory(pointer as *mut c_void) };
        }
        return Ok(Vec::new());
    }
    let mut sessions = Vec::with_capacity(count as usize);
    // SAFETY: 成功返回时 pointer 指向 count 个 WTS_SESSION_INFOW。
    let slice = unsafe { std::slice::from_raw_parts(pointer, count as usize) };
    for item in slice {
        let station_name = if item.pWinStationName.is_null() {
            String::new()
        } else {
            let mut length = 0usize;
            // SAFETY: pWinStationName 以 NUL 结尾；限制读取上限防止异常数据。
            unsafe {
                while length < 512 && *item.pWinStationName.add(length) != 0 {
                    length += 1;
                }
                String::from_utf16_lossy(std::slice::from_raw_parts(item.pWinStationName, length))
            }
        };
        sessions.push(WtsSessionInfo {
            session_id: item.SessionId,
            station_name,
            state: item.State,
        });
    }
    // SAFETY: 释放 WTSEnumerateSessionsW 分配的数组。
    unsafe { WTSFreeMemory(pointer as *mut c_void) };
    Ok(sessions)
}

/// 当前活动控制台会话 ID（无控制台时返回 `u32::MAX`）。
pub fn active_console_session_id() -> u32 {
    // SAFETY: 无参数、无副作用查询。
    unsafe { WTSGetActiveConsoleSessionId() }
}

/// 选择需要启动 Agent 的会话：活跃会话（`WTSActive`）以及活动控制台的预登录会话
/// （`WTSConnected`，用于登录界面）；排除会话 0；活动控制台会话排在最前，随后按 ID 排序。
pub fn select_agent_sessions(sessions: &[WtsSessionInfo], active_console: u32) -> Vec<u32> {
    let mut targets: Vec<(bool, u32)> = sessions
        .iter()
        .filter(|session| {
            session.session_id != 0
                && (session.state == WTSActive
                    || (session.session_id == active_console && session.state == WTSConnected))
        })
        .map(|session| (session.session_id == active_console, session.session_id))
        .collect();
    targets.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    targets.dedup_by_key(|item| item.1);
    targets
        .into_iter()
        .map(|(_, session_id)| session_id)
        .collect()
}

fn current_target_sessions() -> Result<Vec<u32>> {
    let sessions = enumerate_wts_sessions()?;
    let active_console = active_console_session_id();
    Ok(select_agent_sessions(&sessions, active_console))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentIdentity {
    User,
    SystemFallback,
}

impl AgentIdentity {
    fn desktop(self) -> &'static str {
        match self {
            Self::User => "winsta0\\default",
            Self::SystemFallback => "winsta0\\Winlogon",
        }
    }
}

struct LaunchedAgent {
    session_id: u32,
    identity: AgentIdentity,
    pid: u32,
    process: OwnedHandle,
}

struct AgentProcess {
    session_id: u32,
    identity: AgentIdentity,
    pid: u32,
    process: OwnedHandle,
    started_at: Instant,
}

fn duplicate_primary_token(existing: HANDLE) -> Result<OwnedHandle> {
    let mut primary: HANDLE = null_mut();
    // SAFETY: `existing` 为有效令牌句柄，输出指针有效。
    let ok = unsafe {
        DuplicateTokenEx(
            existing,
            TOKEN_ALL_ACCESS,
            null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    };
    if ok == 0 {
        bail!("DuplicateTokenEx 失败: {}", std::io::Error::last_os_error());
    }
    OwnedHandle::new(primary).ok_or_else(|| anyhow!("DuplicateTokenEx 返回空令牌句柄"))
}

fn enable_privilege(name: &str) -> Result<()> {
    let mut token: HANDLE = null_mut();
    // SAFETY: 获取当前进程令牌；输出指针有效。
    let ok = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
    };
    if ok == 0 {
        bail!("OpenProcessToken 失败: {}", std::io::Error::last_os_error());
    }
    let token = OwnedHandle::new(token).ok_or_else(|| anyhow!("OpenProcessToken 返回空句柄"))?;
    let name_w = wide(name);
    let mut luid = windows_sys::Win32::Foundation::LUID::default();
    // SAFETY: 名称以 NUL 结尾；LUID 输出有效。
    let ok = unsafe { LookupPrivilegeValueW(null(), name_w.as_ptr(), &mut luid) };
    if ok == 0 {
        bail!(
            "LookupPrivilegeValueW({name}) 失败: {}",
            std::io::Error::last_os_error()
        );
    }
    let privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: token 有效，TOKEN_PRIVILEGES 结构在调用期间有效。
    let ok =
        unsafe { AdjustTokenPrivileges(token.raw(), 0, &privileges, 0, null_mut(), null_mut()) };
    let err = std::io::Error::last_os_error();
    if ok == 0 || err.raw_os_error() == Some(ERROR_NOT_ALL_ASSIGNED as i32) {
        bail!("启用特权 {name} 失败: {err}");
    }
    Ok(())
}

fn enable_service_privileges() {
    for privilege in [
        "SeTcbPrivilege",
        "SeAssignPrimaryTokenPrivilege",
        "SeIncreaseQuotaPrivilege",
    ] {
        if let Err(err) = enable_privilege(privilege) {
            tracing::debug!(privilege, error = %format!("{err:#}"), "服务特权启用失败（服务账户可能已默认启用或权限不足）");
        }
    }
}

fn desired_identity(session_id: u32) -> AgentIdentity {
    let mut token: HANDLE = null_mut();
    // SAFETY: 查询指定会话用户令牌；成功时需关闭返回句柄。
    let ok = unsafe { WTSQueryUserToken(session_id, &mut token) };
    if ok != 0 {
        if !token.is_null() {
            // SAFETY: WTSQueryUserToken 返回的令牌句柄由调用方关闭。
            unsafe { CloseHandle(token) };
        }
        AgentIdentity::User
    } else {
        AgentIdentity::SystemFallback
    }
}

fn launch_agent(
    exe: &Path,
    args: &[String],
    password: &str,
    session_id: u32,
    identity: AgentIdentity,
) -> Result<LaunchedAgent> {
    let command_line = build_agent_command_line(exe, args);
    let mut command_w = wide(&command_line);
    let app_w = wide_os(exe.as_os_str());
    let cwd_w = exe
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| wide_os(parent.as_os_str()))
        .unwrap_or_else(|| wide("."));
    let mut desktop_w = wide(identity.desktop());

    let primary = match identity {
        AgentIdentity::User => {
            let mut user_token: HANDLE = null_mut();
            // SAFETY: 输出指针有效；成功返回用户令牌句柄。
            let ok = unsafe { WTSQueryUserToken(session_id, &mut user_token) };
            if ok == 0 {
                bail!(
                    "WTSQueryUserToken(session={session_id}) 失败: {}",
                    std::io::Error::last_os_error()
                );
            }
            let user_token = OwnedHandle::new(user_token)
                .ok_or_else(|| anyhow!("WTSQueryUserToken 返回空令牌"))?;
            duplicate_primary_token(user_token.raw()).context("复制用户会话令牌失败")?
        }
        AgentIdentity::SystemFallback => {
            let mut own_token: HANDLE = null_mut();
            // SAFETY: 获取服务自身 SYSTEM 令牌。
            let ok =
                unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own_token) };
            if ok == 0 {
                bail!(
                    "OpenProcessToken(SYSTEM) 失败: {}",
                    std::io::Error::last_os_error()
                );
            }
            let own_token = OwnedHandle::new(own_token)
                .ok_or_else(|| anyhow!("OpenProcessToken 返回空令牌"))?;
            let primary =
                duplicate_primary_token(own_token.raw()).context("复制服务 SYSTEM 令牌失败")?;
            let sid = session_id;
            // SAFETY: 将复制出的 SYSTEM 令牌会话 ID 改为目标交互会话。
            let ok = unsafe {
                SetTokenInformation(
                    primary.raw(),
                    TokenSessionId,
                    &sid as *const u32 as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                )
            };
            if ok == 0 {
                bail!(
                    "设置 SYSTEM 令牌会话 ID({session_id}) 失败: {}",
                    std::io::Error::last_os_error()
                );
            }
            primary
        }
    };

    let mut env_ptr: *mut c_void = null_mut();
    // SAFETY: 为 primary 令牌创建用户环境块。
    let ok = unsafe { CreateEnvironmentBlock(&mut env_ptr, primary.raw(), 0) };
    if ok == 0 {
        bail!(
            "CreateEnvironmentBlock 失败: {}",
            std::io::Error::last_os_error()
        );
    }
    let _env_guard = EnvBlock(env_ptr);
    // SAFETY: env_ptr 有效且由 CreateEnvironmentBlock 分配。
    let raw_env = unsafe { read_env_block(env_ptr) };
    let env_block = inject_env_var_block(&raw_env, SERVICE_PASSWORD_ENV, password)?;

    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        lpDesktop: desktop_w.as_mut_ptr(),
        ..Default::default()
    };
    let mut process_info = PROCESS_INFORMATION::default();
    let flags = CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW;
    // SAFETY: 所有缓冲区在调用期间有效；primary 为已复制的主令牌；环境块以双 NUL 结尾。
    let ok = unsafe {
        CreateProcessAsUserW(
            primary.raw(),
            app_w.as_ptr(),
            command_w.as_mut_ptr(),
            null(),
            null(),
            0,
            flags,
            env_block.as_ptr() as *const c_void,
            cwd_w.as_ptr(),
            &startup,
            &mut process_info,
        )
    };
    if ok == 0 {
        bail!(
            "CreateProcessAsUserW 启动会话 Agent 失败（session={session_id}，identity={identity:?}）: {}",
            std::io::Error::last_os_error()
        );
    }
    if !process_info.hThread.is_null() {
        // SAFETY: 线程句柄由调用方关闭。
        unsafe { CloseHandle(process_info.hThread) };
    }
    let process = OwnedHandle::new(process_info.hProcess)
        .ok_or_else(|| anyhow!("CreateProcessAsUserW 返回空进程句柄"))?;
    Ok(LaunchedAgent {
        session_id,
        identity,
        pid: process_info.dwProcessId,
        process,
    })
}

fn process_has_exited(handle: HANDLE) -> bool {
    // SAFETY: 进程句柄有效；0ms 查询是否已终止。
    let wait = unsafe { WaitForSingleObject(handle, 0) };
    wait == WAIT_OBJECT_0 || (wait != WAIT_TIMEOUT && wait != 0)
}

fn exit_code_of(handle: HANDLE) -> u32 {
    let mut code = 0u32;
    // SAFETY: 进程句柄有效，输出指针有效。
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
    if ok == 0 {
        0
    } else {
        code
    }
}

fn terminate_process(process: &OwnedHandle) {
    // SAFETY: 进程句柄有效；尝试终止并等待最多 3 秒。
    unsafe {
        TerminateProcess(process.raw(), 1);
        WaitForSingleObject(process.raw(), 3000);
    }
}

fn backoff_duration(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    let shift = failures.saturating_sub(1).min(5);
    let seconds = (AGENT_MIN_BACKOFF.as_secs() << shift).min(AGENT_MAX_BACKOFF.as_secs());
    Duration::from_secs(seconds)
}

struct SupervisorState {
    exe: PathBuf,
    args: Vec<String>,
    password: String,
    agents: HashMap<u32, AgentProcess>,
    failures: HashMap<u32, u32>,
    retry_after: HashMap<u32, Instant>,
}

impl SupervisorState {
    fn new(exe: PathBuf, args: Vec<String>, password: String) -> Self {
        Self {
            exe,
            args,
            password,
            agents: HashMap::new(),
            failures: HashMap::new(),
            retry_after: HashMap::new(),
        }
    }

    fn step(&mut self) {
        let target_sessions = match current_target_sessions() {
            Ok(sessions) => sessions,
            Err(err) => {
                tracing::warn!(error = %format!("{err:#}"), "枚举活动会话失败，稍后重试");
                return;
            }
        };
        let mut remove = Vec::new();
        for (session_id, agent) in &self.agents {
            if !target_sessions.contains(session_id) {
                tracing::info!(
                    session_id = *session_id,
                    pid = agent.pid,
                    "会话不再活跃，停止该会话 Agent"
                );
                remove.push(*session_id);
                continue;
            }
            let desired = desired_identity(*session_id);
            if desired != agent.identity {
                tracing::info!(
                    session_id = *session_id,
                    pid = agent.pid,
                    from = ?agent.identity,
                    to = ?desired,
                    "会话登录身份变化，重启该会话 Agent"
                );
                remove.push(*session_id);
                continue;
            }
            if process_has_exited(agent.process.raw()) {
                let exit_code = exit_code_of(agent.process.raw());
                let stable = agent.started_at.elapsed() >= AGENT_STABLE_RUN;
                let failures = if stable {
                    0
                } else {
                    self.failures
                        .get(session_id)
                        .copied()
                        .unwrap_or(0)
                        .saturating_add(1)
                };
                self.failures.insert(*session_id, failures);
                let backoff = backoff_duration(failures);
                self.retry_after
                    .insert(*session_id, Instant::now() + backoff);
                tracing::warn!(
                    session_id = *session_id,
                    pid = agent.pid,
                    exit_code,
                    stable,
                    backoff_secs = backoff.as_secs(),
                    "会话 Agent 已退出，将按退避重启"
                );
                remove.push(*session_id);
            }
        }
        for session_id in remove {
            if let Some(agent) = self.agents.remove(&session_id) {
                terminate_process(&agent.process);
            }
        }
        let now = Instant::now();
        for session_id in target_sessions {
            if self.agents.contains_key(&session_id) {
                continue;
            }
            if let Some(retry_at) = self.retry_after.get(&session_id) {
                if now < *retry_at {
                    continue;
                }
            }
            let identity = desired_identity(session_id);
            match launch_agent(&self.exe, &self.args, &self.password, session_id, identity) {
                Ok(launched) => {
                    tracing::info!(
                        session_id = launched.session_id,
                        pid = launched.pid,
                        identity = ?launched.identity,
                        desktop = identity.desktop(),
                        "已启动会话 Agent"
                    );
                    let started_at = Instant::now();
                    self.agents.insert(
                        session_id,
                        AgentProcess {
                            session_id,
                            identity: launched.identity,
                            pid: launched.pid,
                            process: launched.process,
                            started_at,
                        },
                    );
                    self.retry_after.remove(&session_id);
                }
                Err(err) => {
                    let failures = self
                        .failures
                        .get(&session_id)
                        .copied()
                        .unwrap_or(0)
                        .saturating_add(1);
                    self.failures.insert(session_id, failures);
                    let backoff = backoff_duration(failures);
                    self.retry_after
                        .insert(session_id, Instant::now() + backoff);
                    tracing::warn!(
                        session_id,
                        identity = ?identity,
                        error = %format!("{err:#}"),
                        backoff_secs = backoff.as_secs(),
                        "启动会话 Agent 失败，将按退避重试"
                    );
                }
            }
        }
    }

    fn shutdown(&mut self) {
        for (_, agent) in self.agents.drain() {
            tracing::info!(
                session_id = agent.session_id,
                pid = agent.pid,
                "服务停止，终止会话 Agent"
            );
            terminate_process(&agent.process);
        }
    }
}

fn run_supervisor(exe: PathBuf, args: Vec<String>, password: String) -> Result<()> {
    enable_service_privileges();
    tracing::info!(
        exe = %exe.display(),
        agent_args_count = args.len(),
        "Windows 服务监督器已启动"
    );
    let mut state = SupervisorState::new(exe, args, password);
    while !SERVICE_STOP_REQUESTED.load(Ordering::Acquire) {
        state.step();
        let deadline = Instant::now() + SERVICE_POLL_INTERVAL;
        while Instant::now() < deadline && !SERVICE_STOP_REQUESTED.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    state.shutdown();
    tracing::info!("Windows 服务监督器已停止");
    Ok(())
}

static SERVICE_STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static SERVICE_STATUS_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static SERVICE_STATE: AtomicU32 = AtomicU32::new(0);
static SERVICE_CONTROLS: AtomicU32 = AtomicU32::new(0);
static SERVICE_CONFIG_PATH: OnceLock<PathBuf> = OnceLock::new();
static SERVICE_NAME_WIDE: OnceLock<Vec<u16>> = OnceLock::new();

unsafe fn set_service_status(
    state: u32,
    controls: u32,
    win32_exit_code: u32,
    service_exit_code: u32,
    checkpoint: u32,
    wait_hint: u32,
) {
    let handle = SERVICE_STATUS_HANDLE.load(Ordering::Acquire);
    if handle.is_null() {
        return;
    }
    SERVICE_STATE.store(state, Ordering::Release);
    SERVICE_CONTROLS.store(controls, Ordering::Release);
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls,
        dwWin32ExitCode: win32_exit_code,
        dwServiceSpecificExitCode: service_exit_code,
        dwCheckPoint: checkpoint,
        dwWaitHint: wait_hint,
    };
    // SAFETY: handle 来自 RegisterServiceCtrlHandlerExW，status 在调用期间有效。
    unsafe { SetServiceStatus(handle, &status) };
}

unsafe extern "system" fn service_control_handler(
    control: u32,
    _event_type: u32,
    _event_data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            SERVICE_STOP_REQUESTED.store(true, Ordering::Release);
            // SAFETY: 状态句柄在 ServiceMain 生命周期内有效。
            unsafe {
                set_service_status(SERVICE_STOP_PENDING, 0, 0, 0, 1, 5000);
            }
        }
        SERVICE_CONTROL_INTERROGATE => {
            let state = SERVICE_STATE.load(Ordering::Acquire);
            if state != 0 {
                let controls = SERVICE_CONTROLS.load(Ordering::Acquire);
                // SAFETY: 状态句柄在 ServiceMain 生命周期内有效。
                unsafe {
                    set_service_status(state, controls, 0, 0, 0, 0);
                }
            }
        }
        _ => {}
    }
    0
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let Some(name_w) = SERVICE_NAME_WIDE.get() else {
        return;
    };
    // SAFETY: 服务名与回调指针有效；context 为空。
    let handle = unsafe {
        RegisterServiceCtrlHandlerExW(name_w.as_ptr(), Some(service_control_handler), null())
    };
    if handle.is_null() {
        return;
    }
    SERVICE_STATUS_HANDLE.store(handle, Ordering::Release);
    // SAFETY: 已注册状态句柄。
    unsafe {
        set_service_status(SERVICE_START_PENDING, 0, 0, 0, 1, 3000);
    }
    let result = (|| -> Result<()> {
        let config_path = SERVICE_CONFIG_PATH
            .get()
            .ok_or_else(|| anyhow!("服务配置路径未初始化"))?;
        let config = ServiceConfig::load(config_path)?;
        let password = config.password()?;
        let exe = std::env::current_exe().context("获取服务可执行文件路径失败")?;
        // SAFETY: 状态句柄有效。
        unsafe {
            set_service_status(
                SERVICE_RUNNING,
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
                0,
                0,
                0,
                0,
            );
        }
        tracing::info!(
            config = %config_path.display(),
            "Windows 服务已进入运行状态"
        );
        run_supervisor(exe, config.agent_args.clone(), password)
    })();
    match result {
        Ok(()) => {
            // SAFETY: 状态句柄有效。
            unsafe {
                set_service_status(SERVICE_STOPPED, 0, 0, 0, 0, 0);
            }
        }
        Err(err) => {
            tracing::error!(error = %format!("{err:#}"), "Windows 服务运行失败");
            // SAFETY: 状态句柄有效。
            unsafe {
                set_service_status(SERVICE_STOPPED, 0, ERROR_SERVICE_SPECIFIC_ERROR, 1, 0, 0);
            }
        }
    }
    SERVICE_STATUS_HANDLE.store(null_mut(), Ordering::Release);
}

/// 连接 SCM 并阻塞运行服务控制分发器（需在服务进程主线程调用；直接终端运行会失败）。
pub fn run_service_dispatcher(service_name: &str, config_path: &Path) -> Result<()> {
    validate_service_name(service_name)?;
    let _ = SERVICE_CONFIG_PATH.set(config_path.to_path_buf());
    let name_w = wide(service_name);
    let _ = SERVICE_NAME_WIDE.set(name_w.clone());
    SERVICE_STOP_REQUESTED.store(false, Ordering::Release);
    SERVICE_STATE.store(0, Ordering::Release);
    SERVICE_CONTROLS.store(0, Ordering::Release);
    SERVICE_STATUS_HANDLE.store(null_mut(), Ordering::Release);
    let mut table_name = name_w;
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: table_name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    // SAFETY: 表以空项结尾，表与名称缓冲区在调用期间有效。
    let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT as i32) {
            bail!(
                "无法连接 Windows 服务控制管理器（请用 --install-service 安装并通过 SCM 启动，不能直接在终端运行 --service）: {err}"
            );
        }
        bail!("StartServiceCtrlDispatcherW 失败: {err}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_env_block(entries: &[&str]) -> Vec<u16> {
        let mut block = Vec::new();
        for entry in entries {
            block.extend(entry.encode_utf16());
            block.push(0);
        }
        block.push(0);
        block
    }

    #[test]
    fn service_config_roundtrip_and_debug_redacts_password() {
        let args = vec![
            "--bind".to_string(),
            "127.0.0.1:18080".to_string(),
            "--auto-accept".to_string(),
        ];
        let config = ServiceConfig::new(args.clone(), "123456").unwrap();
        let debug = format!("{config:?}");
        assert!(!debug.contains("123456"), "Debug 不应泄露密码");
        assert!(debug.contains("<redacted>"));
        assert_eq!(config.password().unwrap(), "123456");

        let dir = std::env::temp_dir().join(format!(
            "mz-service-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("service.json");
        config.save(&path).expect("保存服务配置失败");
        let loaded = ServiceConfig::load(&path).expect("加载服务配置失败");
        assert_eq!(loaded.agent_args, args);
        assert_eq!(loaded.password().unwrap(), "123456");
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("123456"), "配置文件不应包含明文密码");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn service_config_rejects_control_args_and_empty_password() {
        assert!(ServiceConfig::new(vec!["--service".to_string()], "123456").is_err());
        assert!(ServiceConfig::new(
            vec!["--password".to_string(), "123456".to_string()],
            "123456"
        )
        .is_err());
        assert!(ServiceConfig::new(vec!["--bind".to_string()], "123456").is_ok());
        assert!(ServiceConfig::new(vec![], "").is_err());
        assert!(ServiceConfig::new(vec![], "bad\0pass").is_err());
        assert!(ServiceConfig::new(vec!["--password=123456".to_string()], "123456").is_err());
    }

    #[test]
    fn quotes_windows_arguments_per_command_line_rules() {
        assert_eq!(quote_windows_arg("simple"), "simple");
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(quote_windows_arg("a b"), "\"a b\"");
        assert_eq!(quote_windows_arg("a\tb"), "\"a\tb\"");
        assert_eq!(quote_windows_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote_windows_arg("a\\"), "a\\");
        assert_eq!(
            quote_windows_arg(r"C:\path with space\"),
            r#""C:\path with space\\""#
        );
        assert_eq!(quote_windows_arg(r"C:\plain\path"), r"C:\plain\path");
    }

    #[test]
    fn builds_agent_command_line_and_service_image_path() {
        let exe = Path::new(r"C:\Program Files\CatClaw Remote\mz-host.exe");
        let args = vec![
            "--bind".to_string(),
            "0.0.0.0:8080".to_string(),
            "--name".to_string(),
            "我的 主机".to_string(),
            "--auto-accept".to_string(),
        ];
        let line = build_agent_command_line(exe, &args);
        assert!(line.starts_with(r#""C:\Program Files\CatClaw Remote\mz-host.exe" --agent "#));
        assert!(line.contains(r#" --name "我的 主机""#));
        assert!(line.ends_with(" --auto-accept"));

        let config = Path::new(r"C:\ProgramData\CatClawRemote\service.json");
        let image = build_service_image_path(exe, "CatClawRemoteHost", config);
        assert_eq!(
            image,
            r#""C:\Program Files\CatClaw Remote\mz-host.exe" --service --service-name CatClawRemoteHost --service-config C:\ProgramData\CatClawRemote\service.json"#
        );
        let custom = build_service_image_path(
            Path::new(r"C:\mz-host.exe"),
            "My Service",
            Path::new(r"C:\Program Data\service.json"),
        );
        assert!(custom.contains("--service-name \"My Service\""));
        assert!(custom.contains("--service-config \"C:\\Program Data\\service.json\""));
    }

    #[test]
    fn injects_password_into_environment_block() {
        let block = make_env_block(&["SystemRoot=C:\\Windows", "TEMP=C:\\Temp"]);
        let injected = inject_env_var_block(&block, SERVICE_PASSWORD_ENV, "s3cr3t").unwrap();
        let entries = parse_env_entries(&injected);
        assert!(entries.contains(&format!("{SERVICE_PASSWORD_ENV}=s3cr3t")));
        assert!(entries.contains(&"SystemRoot=C:\\Windows".to_string()));
        assert_eq!(injected.last(), Some(&0));
        assert_eq!(injected[injected.len() - 2], 0);

        let replaced = inject_env_var_block(&block, SERVICE_PASSWORD_ENV, "new-password");
        let block_with_old = inject_env_var_block(
            &make_env_block(&["A=1"]),
            SERVICE_PASSWORD_ENV,
            "old-password",
        )
        .unwrap();
        let replaced_entries = parse_env_entries(&replaced.unwrap());
        assert!(replaced_entries.contains(&format!("{SERVICE_PASSWORD_ENV}=new-password")));
        let old_entries = parse_env_entries(&block_with_old);
        assert!(old_entries.contains(&format!("{SERVICE_PASSWORD_ENV}=old-password")));

        assert!(inject_env_var_block(&block, "K", "bad\0value").is_err());
        assert!(inject_env_var_block(&block, "BAD=KEY", "v").is_err());
    }

    #[test]
    fn selects_active_and_console_connected_sessions() {
        let sessions = vec![
            WtsSessionInfo {
                session_id: 0,
                station_name: "Services".to_string(),
                state: WTSActive,
            },
            WtsSessionInfo {
                session_id: 1,
                station_name: "RDP-Tcp#0".to_string(),
                state: 4, // WTSDisconnected
            },
            WtsSessionInfo {
                session_id: 2,
                station_name: "Console".to_string(),
                state: WTSConnected,
            },
            WtsSessionInfo {
                session_id: 3,
                station_name: "RDP-Tcp#1".to_string(),
                state: WTSActive,
            },
        ];
        assert_eq!(select_agent_sessions(&sessions, 2), vec![2, 3]);
        assert_eq!(select_agent_sessions(&sessions, 99), vec![3]);
        assert_eq!(select_agent_sessions(&sessions, 1), vec![3]);
        let no_targets = vec![
            WtsSessionInfo {
                session_id: 0,
                station_name: "Services".to_string(),
                state: WTSActive,
            },
            WtsSessionInfo {
                session_id: 1,
                station_name: "RDP-Tcp#0".to_string(),
                state: 4,
            },
            WtsSessionInfo {
                session_id: 2,
                station_name: "Console".to_string(),
                state: WTSConnected,
            },
        ];
        assert!(select_agent_sessions(&no_targets, 1).is_empty());
    }

    #[test]
    fn backoff_duration_grows_and_caps() {
        assert_eq!(backoff_duration(0), Duration::ZERO);
        assert_eq!(backoff_duration(1), Duration::from_secs(2));
        assert_eq!(backoff_duration(2), Duration::from_secs(4));
        assert_eq!(backoff_duration(3), Duration::from_secs(8));
        assert_eq!(backoff_duration(4), Duration::from_secs(16));
        assert_eq!(backoff_duration(5), Duration::from_secs(30));
        assert_eq!(backoff_duration(9), Duration::from_secs(30));
    }

    #[test]
    fn maps_service_states_to_labels() {
        assert_eq!(service_state_label(SERVICE_STOPPED), "STOPPED");
        assert_eq!(service_state_label(SERVICE_START_PENDING), "START_PENDING");
        assert_eq!(service_state_label(SERVICE_STOP_PENDING), "STOP_PENDING");
        assert_eq!(service_state_label(SERVICE_RUNNING), "RUNNING");
        assert_eq!(service_state_label(999), "UNKNOWN");
        let status = ServiceStatus {
            state: SERVICE_RUNNING,
            exit_code: 0,
            service_exit_code: 0,
            pid: 1234,
        };
        assert_eq!(status.state_label(), "RUNNING");
    }

    #[test]
    fn enumerates_wts_sessions_and_active_console() {
        let sessions = enumerate_wts_sessions().expect("WTSEnumerateSessionsW 失败");
        assert!(!sessions.is_empty(), "至少应枚举到服务会话 0");
        let _ = active_console_session_id();
    }
}
