//! 猫爪远程 · Windows 被控端（WGC/GDI 截屏 + H.264 编码 + SendInput + 局域网直连）。
//!
//! 启动本地信令网关并注册设备，主控端（Android / PC）连接后持续推送屏幕 JPEG 帧并执行远端键鼠输入。
//! 支持作为 Windows 服务（LocalSystem）安装并由服务监督每个活动登录会话的交互 Agent（T3.8）。

#[cfg(not(windows))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("mz-host 当前仅支持 Windows（Linux 被控端请使用 mz-linux-host）");
}

#[cfg(windows)]
struct FileLogWriter(std::sync::Arc<std::sync::Mutex<std::fs::File>>);

#[cfg(windows)]
impl std::io::Write for FileLogWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        match self.0.lock() {
            Ok(mut file) => file.write(buffer),
            Err(_) => Ok(buffer.len()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.0.lock() {
            Ok(mut file) => file.flush(),
            Err(_) => Ok(()),
        }
    }
}

#[cfg(windows)]
fn init_file_logging(path: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::Context as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建日志目录失败: {}", parent.display()))?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("打开日志文件失败: {}", path.display()))?;
    let shared = std::sync::Arc::new(std::sync::Mutex::new(file));
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_ansi(false)
        .with_target(false)
        .with_writer(move || FileLogWriter(std::sync::Arc::clone(&shared)))
        .init();
    Ok(())
}

#[cfg(windows)]
fn init_console_logging() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();
}

#[cfg(windows)]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    use anyhow::{bail, Context};
    use mz_acme::{ensure_certificate, run_renewal_loop, AcmeConfig};
    use mz_core::connection_code::{
        default_permanent_code_path, generate_permanent_code, is_valid_permanent_code,
        load_or_create_permanent_code, validate_permanent_code,
    };
    use mz_core::host_state::{
        now_unix_ms, publish_host_state, HostRuntimeState, HOST_STATE_VERSION,
    };
    use mz_core::identity::{default_identity_path, DeviceIdentity};
    use mz_core::pairing::PairingStore;
    use mz_ddns::{default_secret_store, run_loop, DdnsConfig, DdnsUpdater};
    use mz_win_core::{
        enumerate_monitors, select_monitor, DirectHostTlsOptions, MonitorSelector,
        WindowsHostHandle, WindowsHostOptions,
    };
    use std::path::PathBuf;
    use std::sync::Arc;

    fn default_tls_cert_dir() -> PathBuf {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local)
                .join("CatClawRemote")
                .join("direct-tls");
        }
        PathBuf::from(".mz-direct-tls")
    }

    let mut options = WindowsHostOptions::default();
    let mut password: Option<String> = None;
    let mut file_confirm_override: Option<bool> = None;
    let mut direct_bind: Option<String> = None;
    let mut tls_cert_dir: Option<PathBuf> = None;
    let mut tls_sans: Vec<String> = Vec::new();
    let mut identity_path: Option<PathBuf> = None;
    let mut pairing_path: Option<PathBuf> = None;
    let mut ddns_config_path: Option<PathBuf> = None;
    let mut acme_config_path: Option<PathBuf> = None;
    let mut list_monitors = false;
    let mut service_mode = false;
    let mut agent_mode = false;
    let mut install_service = false;
    let mut uninstall_service = false;
    let mut service_status_flag = false;
    let mut service_name = mz_win_core::service::DEFAULT_SERVICE_NAME.to_string();
    let mut service_config_path: Option<PathBuf> = None;
    let mut agent_args: Vec<String> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> anyhow::Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--bind" => {
                let value = next("--bind")?;
                options.bind = value.clone();
                agent_args.extend(["--bind".to_string(), value]);
            }
            "--device-id" => {
                let value = next("--device-id")?;
                options.device_id = value.clone();
                agent_args.extend(["--device-id".to_string(), value]);
            }
            "--permanent-code" | "--password" => {
                let value = next("--permanent-code")?;
                if !is_valid_permanent_code(&value) {
                    bail!("--permanent-code 需要 MZP1. 开头的加密永久连接码（不指定时自动生成）");
                }
                password = Some(value);
            }
            "--name" => {
                let value = next("--name")?;
                options.name = value.clone();
                agent_args.extend(["--name".to_string(), value]);
            }
            "--fps" => {
                let value = next("--fps")?;
                options.fps = value.parse()?;
                agent_args.extend(["--fps".to_string(), value]);
            }
            "--max-width" => {
                let value = next("--max-width")?;
                options.max_width = value.parse()?;
                agent_args.extend(["--max-width".to_string(), value]);
            }
            "--quality" => {
                let value = next("--quality")?;
                options.quality = value.parse()?;
                agent_args.extend(["--quality".to_string(), value]);
            }
            "--direct" => {
                if direct_bind.is_none() {
                    direct_bind = Some("0.0.0.0:8443".to_string());
                }
                agent_args.push("--direct".to_string());
            }
            "--direct-bind" => {
                let value = next("--direct-bind")?;
                direct_bind = Some(value.clone());
                agent_args.extend(["--direct-bind".to_string(), value]);
            }
            "--tls-cert-dir" => {
                let value = next("--tls-cert-dir")?;
                tls_cert_dir = Some(PathBuf::from(&value));
                agent_args.extend(["--tls-cert-dir".to_string(), value]);
            }
            "--tls-san" => {
                let value = next("--tls-san")?;
                tls_sans.push(value.clone());
                agent_args.extend(["--tls-san".to_string(), value]);
            }
            "--identity" => {
                let value = next("--identity")?;
                identity_path = Some(PathBuf::from(&value));
                agent_args.extend(["--identity".to_string(), value]);
            }
            "--pairing" => {
                let value = next("--pairing")?;
                pairing_path = Some(PathBuf::from(&value));
                agent_args.extend(["--pairing".to_string(), value]);
            }
            "--ddns-config" => {
                let value = next("--ddns-config")?;
                ddns_config_path = Some(PathBuf::from(&value));
                agent_args.extend(["--ddns-config".to_string(), value]);
            }
            "--acme-config" => {
                let value = next("--acme-config")?;
                acme_config_path = Some(PathBuf::from(&value));
                agent_args.extend(["--acme-config".to_string(), value]);
            }
            "--privacy-screen" => {
                options.privacy_screen = true;
                agent_args.push("--privacy-screen".to_string());
            }
            "--monitor" => {
                let value = next("--monitor")?;
                options.monitor = MonitorSelector::parse(&value)?;
                agent_args.extend(["--monitor".to_string(), value]);
            }
            "--list-monitors" => list_monitors = true,
            "--file-dir" => {
                let value = next("--file-dir")?;
                options.file_transfer_dir = Some(PathBuf::from(&value));
                agent_args.extend(["--file-dir".to_string(), value]);
            }
            "--audio" => {
                options.audio = true;
                agent_args.push("--audio".to_string());
            }
            "--audio-test-tone" => {
                options.audio = true;
                options.audio_test_tone = true;
                agent_args.push("--audio".to_string());
                agent_args.push("--audio-test-tone".to_string());
            }
            "--encoder" => {
                let value = next("--encoder")?;
                match value.to_ascii_lowercase().as_str() {
                    "auto" => options.software_encoder = false,
                    "software" | "sw" => options.software_encoder = true,
                    other => bail!("--encoder 仅支持 auto 或 software（收到 {other}）"),
                }
                agent_args.extend(["--encoder".to_string(), value]);
            }
            "--keep-awake" => {
                options.keep_awake = true;
                agent_args.push("--keep-awake".to_string());
            }
            "--no-terminal" => {
                options.terminal_enabled = false;
                agent_args.push("--no-terminal".to_string());
            }
            "--file-confirm" => {
                file_confirm_override = Some(true);
                agent_args.push("--file-confirm".to_string());
            }
            "--auto-accept" => {
                options.require_confirmation = false;
                agent_args.push("--auto-accept".to_string());
            }
            "--service" => service_mode = true,
            "--agent" => agent_mode = true,
            "--install-service" => install_service = true,
            "--uninstall-service" => uninstall_service = true,
            "--service-status" => service_status_flag = true,
            "--service-name" => service_name = next("--service-name")?,
            "--service-config" => {
                service_config_path = Some(PathBuf::from(next("--service-config")?))
            }
            "-h" | "--help" => {
                println!(
                    "用法: mz-host [--bind 0.0.0.0:8080] [--direct | --direct-bind 0.0.0.0:8443] [--tls-cert-dir 目录] [--tls-san 域名]... [--acme-config ACME配置JSON] [--identity 身份文件] [--pairing 配对记录文件] [--ddns-config DDNS配置JSON] [--privacy-screen] [--no-terminal] [--monitor primary|编号] [--list-monitors] [--file-dir 接收目录] [--file-confirm] [--audio] [--audio-test-tone] [--encoder auto|software] [--keep-awake] [--auto-accept] [--device-id MZ-WIN-8F3K] [--permanent-code MZP1....] [--name 名称] [--fps 10] [--max-width 1280] [--quality 65] [--install-service | --uninstall-service | --service-status] [--service-name 服务名] [--service-config 服务配置JSON] [--service] [--agent]"
                );
                println!("默认每次主控连接请求在终端提示 y/N 确认；--auto-accept 跳过确认（仅测试/受信环境）。");
                println!("--file-confirm 每次接收文件前在终端提示 y/N 逐文件确认（默认与连接确认一致：启用人工确认时开启，--auto-accept 时关闭）。");
                println!("默认使用明文 ws:// 局域网模式；加 --direct 启用直连 WSS（TLS + 证书指纹固定校验，默认 :8443）。");
                println!("--acme-config 在直连模式下通过 ACME HTTP-01 自动申请/续期证书（见 crates/mz-acme/README.md）。");
                println!("--ddns-config 启用 DDNS 后台更新（Cloudflare / DuckDNS / RFC 2136，凭证存 DPAPI；见 crates/mz-ddns/README.md）。");
                println!("--privacy-screen 远端会话期间在所选显示器显示隐私屏（本地黑屏、抓屏排除），会话结束自动关闭。");
                println!("--monitor 选择要捕获和控制的显示器（primary 或编号，编号见 --list-monitors；默认 primary）；输入坐标映射到所选显示器，支持多显示器与不同 DPI 缩放。");
                println!("--list-monitors 列出当前所有显示器（编号、名称、分辨率、位置、主显示器标记与 DPI 缩放）后退出。");
                println!("--file-dir 启用文件接收并保存到指定目录（默认关闭；64KB 分块、SHA-256 校验、跨会话断点续传；文件名经校验且拒绝覆盖不同内容文件）。");
                println!("--audio 启用系统声音采集：WASAPI loopback 采集默认播放设备（48kHz 立体声 Opus 20ms，96kbps）经 WebRTC 音频轨发送（默认关闭；需要 Windows 默认音频输出端点）。");
                println!("--audio-test-tone 诊断用：启用音频轨并发送 440Hz 测试音，不依赖 Windows 声卡（同时隐含 --audio）。");
                println!("--encoder auto|software 选择 H.264 编码器：auto 优先硬件 MFT 并回退软件；software 强制跳过硬件 MFT。");
                println!("--keep-awake 在 host 运行期间阻止 Windows 休眠与显示器熄屏（适合远程协助/长期会话）。");
                println!("--no-terminal 禁止主控端打开远程终端（即使 --auto-accept 也不允许）。");
                println!("--install-service 以管理员身份安装并启动 Windows 服务（LocalSystem、自动启动；需显式 --auto-accept；将当前普通参数与 DPAPI 加密密码写入服务配置）。");
                println!("--uninstall-service 停止并删除已安装的 Windows 服务（保留服务配置与日志文件）。");
                println!("--service-status 查询 Windows 服务状态与 PID。");
                println!("--service Windows 服务模式（由 SCM 启动，监督活动登录会话的 Agent；不能在终端直接运行）。");
                println!("--agent 会话内 Agent 模式（由服务通过用户令牌启动，密码经环境变量 MZ_HOST_PASSWORD 传入；也可手动调试）。");
                println!("--service-name 自定义服务名（默认 CatClawRemoteHost）；--service-config 自定义服务配置路径（默认 %ProgramData%\\CatClawRemote\\service.json）。");
                println!("需要 Windows 交互式桌面会话（WGC 截屏，不可用时回退 GDI；SendInput）。");
                return Ok(());
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }
    options.file_confirm = file_confirm_override.unwrap_or(options.require_confirmation);
    let service_action_count = [
        install_service,
        uninstall_service,
        service_status_flag,
        service_mode,
    ]
    .iter()
    .filter(|value| **value)
    .count();
    if file_confirm_override == Some(true) && (service_action_count > 0 || agent_mode) {
        bail!(
            "Windows 服务/Agent 模式无终端交互界面，不能使用 --file-confirm（请使用 --auto-accept）"
        );
    }
    if service_action_count > 1 {
        bail!(
            "--install-service / --uninstall-service / --service-status / --service 不能同时使用"
        );
    }
    if list_monitors && service_action_count > 0 {
        bail!("--list-monitors 不能与服务管理参数同时使用");
    }
    if agent_mode && (service_action_count > 0 || list_monitors) {
        bail!("--agent 不能与服务管理参数或 --list-monitors 同时使用");
    }
    if install_service {
        if options.require_confirmation {
            bail!(
                "Windows 服务在后台运行且无终端交互确认界面，请显式添加 --auto-accept（仅受信环境）"
            );
        }
        let identity = match identity_path.as_ref() {
            Some(path) => {
                DeviceIdentity::load_or_create(path).context("加载或创建被控端设备身份失败")?
            }
            None => DeviceIdentity::load_or_create(&default_identity_path())
                .context("加载或创建被控端设备身份失败")?,
        };
        let generated_password = password.is_none();
        let password = match password {
            Some(code) => {
                validate_permanent_code(&identity, &options.device_id, &code)
                    .context("校验 --permanent-code 失败")?;
                code
            }
            None => generate_permanent_code(&identity, &options.device_id, &options.name)
                .context("生成加密永久连接码失败")?,
        };
        let config_path =
            service_config_path.unwrap_or_else(mz_win_core::service::default_service_config_path);
        let config = mz_win_core::service::ServiceConfig::new(agent_args, &password)
            .context("生成服务配置失败")?;
        config
            .save(&config_path)
            .with_context(|| format!("写入服务配置失败: {}", config_path.display()))?;
        if let Err(err) = mz_win_core::service::restrict_service_config_permissions(&config_path) {
            let _ = std::fs::remove_file(&config_path);
            return Err(err.context("限制服务配置访问权限失败"));
        }
        let exe = std::env::current_exe().context("获取 mz-host 可执行文件路径失败")?;
        mz_win_core::service::install_service(&service_name, &exe, &config_path)?;
        println!("Windows 服务已安装: {service_name}（自动启动，LocalSystem）");
        println!("服务配置: {}", config_path.display());
        if generated_password {
            println!("已生成永久连接码: {password}");
        }
        match mz_win_core::service::start_service(&service_name) {
            Ok(()) => println!("Windows 服务已启动: {service_name}"),
            Err(err) => {
                eprintln!("服务已安装但启动失败: {err:#}");
                eprintln!(
                    "排查后可使用 --uninstall-service 清理，或查看服务日志 {}。",
                    mz_win_core::service::default_service_log_path().display()
                );
                return Err(err);
            }
        }
        return Ok(());
    }
    if uninstall_service {
        mz_win_core::service::uninstall_service(&service_name)?;
        println!("Windows 服务已停止并删除: {service_name}");
        return Ok(());
    }
    if service_status_flag {
        let status = mz_win_core::service::service_status(&service_name)?;
        println!(
            "Windows 服务 {service_name}: 状态={} PID={} 退出码=0x{:08x} 服务退出码={}",
            status.state_label(),
            status.pid,
            status.exit_code,
            status.service_exit_code
        );
        return Ok(());
    }
    if service_mode {
        init_file_logging(&mz_win_core::service::default_service_log_path())?;
        let config_path =
            service_config_path.unwrap_or_else(mz_win_core::service::default_service_config_path);
        return mz_win_core::service::run_service_dispatcher(&service_name, &config_path);
    }
    if agent_mode {
        init_file_logging(&mz_win_core::service::default_agent_log_path())?;
    } else {
        init_console_logging();
    }
    if list_monitors {
        let monitors = enumerate_monitors().context("枚举显示器失败")?;
        println!(
            "检测到 {} 台显示器（使用 --monitor primary 或编号选择）:",
            monitors.len()
        );
        for monitor in &monitors {
            println!("{}", monitor.summary());
        }
        return Ok(());
    }
    let monitors = enumerate_monitors().context("枚举显示器失败")?;
    let selected_monitor = select_monitor(&monitors, &options.monitor).context("选择显示器失败")?;
    if agent_mode && password.is_none() {
        let env_password = std::env::var(mz_win_core::service::SERVICE_PASSWORD_ENV)
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "服务 Agent 缺少密码（需由服务通过环境变量 {} 提供）",
                    mz_win_core::service::SERVICE_PASSWORD_ENV
                )
            })?;
        std::env::remove_var(mz_win_core::service::SERVICE_PASSWORD_ENV);
        password = Some(env_password);
    }
    let identity = match identity_path {
        Some(path) => {
            DeviceIdentity::load_or_create(&path).context("加载或创建被控端设备身份失败")?
        }
        None => DeviceIdentity::load_or_create(&default_identity_path())
            .context("加载或创建被控端设备身份失败")?,
    };
    options.password = match password {
        Some(code) => {
            validate_permanent_code(&identity, &options.device_id, &code)
                .context("校验永久连接码失败")?;
            code
        }
        None => load_or_create_permanent_code(
            &default_permanent_code_path(),
            &identity,
            &options.device_id,
            &options.name,
        )
        .context("准备永久连接码失败")?,
    };
    if let Some(bind) = direct_bind {
        options.direct = Some(DirectHostTlsOptions {
            bind,
            cert_dir: tls_cert_dir.unwrap_or_else(default_tls_cert_dir),
            extra_sans: tls_sans,
        });
    }
    options.identity = Some(Arc::new(identity));
    if let Some(path) = pairing_path {
        options.pairing = Some(PairingStore::open(path).context("加载被控端配对记录失败")?);
    }

    let mut acme_state: Option<(AcmeConfig, PathBuf)> = None;
    if let Some(path) = acme_config_path {
        let direct = options.direct.as_ref().ok_or_else(|| {
            anyhow::anyhow!("--acme-config 需要与 --direct 或 --direct-bind 一起使用")
        })?;
        let config = AcmeConfig::load(&path).context("加载 ACME 配置失败")?;
        let cert_dir = direct.cert_dir.clone();
        let result = ensure_certificate(&config, &cert_dir)
            .await
            .context("ACME 证书准备失败")?;
        if !agent_mode {
            println!(
                "ACME 证书: {}（域名 {}，剩余 {} 天，目录 {}）",
                if result.issued {
                    "新签发"
                } else {
                    "复用有效证书"
                },
                result.domains.join(","),
                result.days_remaining,
                cert_dir.display()
            );
        }
        acme_state = Some((config, cert_dir));
    }

    let handle = WindowsHostHandle::start(options.clone()).await?;
    let mut acme_task = None;
    if let Some((config, cert_dir)) = acme_state {
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let task = tokio::spawn(async move {
            if let Err(err) = run_renewal_loop(config, cert_dir, cancel_rx).await {
                eprintln!("ACME 续期任务异常退出: {err:#}");
            }
        });
        acme_task = Some((task, cancel_tx));
    }
    let info = &handle.info;
    let _host_state_guard = match publish_host_state(&HostRuntimeState {
        version: HOST_STATE_VERSION,
        pid: std::process::id(),
        device_id: info.device_id.clone(),
        name: options.name.clone(),
        platform: "windows".to_string(),
        lan_ws_url: info.lan_ws_url.clone(),
        direct_ws_url: info.direct_ws_url.clone(),
        tls_fingerprint: info.tls_fingerprint.clone(),
        permanent_code: info.password.clone(),
        temporary_code: info.temporary_code.clone(),
        started_at_ms: now_unix_ms(),
    }) {
        Ok(guard) => Some(guard),
        Err(err) => {
            eprintln!("发布本机被控状态失败（桌面端将无法读取连接码）: {err:#}");
            None
        }
    };
    if !agent_mode {
        println!("猫爪远程 · Windows 被控端（WGC/GDI + H.264 + SendInput，局域网直连）");
        println!("目标显示器: {}", selected_monitor.summary());
        match &options.file_transfer_dir {
            Some(dir) => {
                println!("文件接收目录: {}", dir.display());
                println!(
                    "文件接收确认: {}",
                    if options.file_confirm {
                        "逐文件终端确认（输入 y 接收，其他拒绝）"
                    } else {
                        "自动接收（--file-confirm 可开启逐文件确认）"
                    }
                );
            }
            None => println!("文件接收: 未启用（使用 --file-dir 目录 开启）"),
        }
        println!(
            "系统音频: {}",
            if options.audio {
                "已启用（WASAPI loopback → Opus 音频轨，主控需协商音频轨）"
            } else {
                "未启用（使用 --audio 开启）"
            }
        );
        if let Some(direct_url) = &info.direct_ws_url {
            println!("直连 WSS 信令: {direct_url}");
            if let Some(fingerprint) = &info.tls_fingerprint {
                println!("证书指纹 (SHA-256): {fingerprint}");
            }
            println!("已尝试自动放行 Windows 防火墙入站规则；若提示权限不足，请以管理员执行 netsh 命令添加。");
        } else {
            println!("安全提示：当前为明文 ws:// 局域网模式，仅限隔离/受信网络；真实网络请使用 --direct（WSS + 证书指纹固定校验）。");
        }
        println!("局域网信令: {}", info.lan_ws_url);
        println!("设备码: {}（旧版客户端/高级模式）", info.device_id);
        println!("永久连接码: {}（可重复使用）", info.password);
        println!(
            "临时连接码: {}（仅可使用一次，本次会话结束后失效；重启被控端生成新码）",
            info.temporary_code
        );
        println!("设备公钥 (Ed25519): {}", info.pubkey);
        println!(
            "连接确认: {}",
            if options.require_confirmation {
                "终端交互确认（输入 y 接受，其他拒绝）"
            } else {
                "自动接受（--auto-accept）"
            }
        );
        println!(
            "防诈骗提示：仅在本人知情并同意时允许远程控制；公检法/客服不会要求您开启远程控制、共享屏幕或转账。"
        );
    }
    let mut ddns_task = None;
    if let Some(path) = ddns_config_path {
        let config = DdnsConfig::load(&path).context("加载 DDNS 配置失败")?;
        let store = default_secret_store().context("打开 DDNS 凭证存储失败")?;
        let updater = DdnsUpdater::new(config, Arc::new(store)).context("创建 DDNS 更新器失败")?;
        if !agent_mode {
            println!(
                "DDNS 已启用: provider={} domain={} ttl={}s interval={}s 凭证={}",
                updater.config().provider.as_str(),
                updater.config().domain,
                updater.config().ttl,
                updater.config().interval_secs,
                updater.credential_name()
            );
        }
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let task = tokio::spawn(async move {
            if let Err(err) = run_loop(updater, cancel_rx).await {
                eprintln!("DDNS 后台任务异常退出: {err:#}");
            }
        });
        ddns_task = Some((task, cancel_tx));
    }
    if agent_mode {
        tracing::info!(
            device_id = %info.device_id,
            lan_ws_url = %info.lan_ws_url,
            direct = info.direct_ws_url.is_some(),
            file_transfer = options.file_transfer_dir.is_some(),
            audio = options.audio,
            "Windows 服务 Agent 已启动（由服务监督器管理）"
        );
        match tokio::signal::ctrl_c().await {
            Ok(()) => tracing::info!("服务 Agent 收到 Ctrl+C，准备退出"),
            Err(err) => {
                tracing::debug!(%err, "服务 Agent 无法注册 Ctrl+C（无控制台），等待服务终止");
                std::future::pending::<()>().await;
            }
        }
    } else {
        println!(
            "Android 填写：IP {}，连接码 {}（永久）或 {}（临时，一次性）",
            info.lan_ws_url
                .trim_start_matches("ws://")
                .trim_start_matches("wss://")
                .trim_end_matches("/ws"),
            info.password,
            info.temporary_code
        );
        println!("等待主控连接... 按 Ctrl+C 退出");
        tokio::signal::ctrl_c().await?;
        println!("正在退出...");
    }
    if let Some((task, cancel_tx)) = ddns_task {
        let _ = cancel_tx.send(true);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), task).await;
    }
    if let Some((task, cancel_tx)) = acme_task {
        let _ = cancel_tx.send(true);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), task).await;
    }
    handle.shutdown().await;
    Ok(())
}
