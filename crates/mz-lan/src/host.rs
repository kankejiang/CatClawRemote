//! 局域网被控端运行时：启动本机信令网关、注册设备，并按会话逐个接受主控连接。

use crate::gateway::{
    detect_lan_ip, format_ws_url, format_wss_url, loopback_ip, start_lan_gateway,
    start_lan_gateway_tls_reloadable, TLS_RELOAD_INTERVAL,
};
use crate::signal_client::SignalClient;
use crate::tls::DirectTlsIdentity;
use crate::webrtc_lan::{wait_ping_and_reply, LanAnswerer};
use anyhow::{bail, Context, Result};
use mz_core::connection_code::generate_connection_code;
use mz_core::identity::{
    default_identity_path, extract_dtls_fingerprint, key_id_from_pubkey, sas_code,
    verify_sdp_fingerprint, DeviceIdentity, SdpKind,
};
use mz_core::pairing::{default_pairing_path, PairingStore};
use mz_core::{
    error_codes, hash_one_time_password, ConnectionAcceptedPayload, ConnectionRejectedPayload,
    ControllerInfo, Envelope, ErrorPayload, HelloAckPayload, HelloPayload, HostRegisterPayload,
    HostRegisteredPayload, IncomingConnectionPayload, PeerInfo, Platform, Role, SdpPayload,
    SessionEndPayload, SessionStartedPayload, REDACTED_SECRET,
};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use webrtc::data_channel::DataChannel;
use webrtc::peer_connection::RTCPeerConnectionState;

/// 局域网网关的一次性密码有效期（7 天）；长期运行的被控端重启后密码才会变化。
pub const LAN_PASSWORD_TTL_SECS: u64 = 7 * 24 * 3600;

#[derive(Clone)]
pub struct HostConfig {
    /// 局域网网关监听地址，例如 `0.0.0.0:8080` 或 `0.0.0.0:0`（测试用随机端口）。
    pub bind: String,
    pub device_id: String,
    pub password: String,
    pub name: String,
    pub platform: Platform,
    /// 设备长期 Ed25519 身份；`None` 时从默认身份文件加载/生成。
    pub identity: Option<Arc<DeviceIdentity>>,
    /// 已配对主控记录；`None` 时使用默认配对记录文件。
    pub pairing: Option<PairingStore>,
    /// 是否要求被控端人工确认主控连接请求（true 时在标准输入提示 y/N；`--auto-accept` 类场景设为 false）。
    pub require_confirmation: bool,
}

impl std::fmt::Debug for HostConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostConfig")
            .field("bind", &self.bind)
            .field("device_id", &self.device_id)
            .field("password", &REDACTED_SECRET)
            .field("name", &self.name)
            .field("platform", &self.platform)
            .field("identity", &self.identity)
            .field("pairing", &self.pairing)
            .field("require_confirmation", &self.require_confirmation)
            .finish()
    }
}

/// 已通过信令收到、尚未确认的主控连接请求。
#[derive(Clone, Debug)]
pub struct HostIncoming {
    pub session_id: String,
    pub controller: ControllerInfo,
    pub password_ok: bool,
}

/// 解析交互式确认输入：`y` / `yes`（大小写不敏感）接受，其余（含空行/EOF）拒绝。
pub fn parse_connection_confirmation(line: &str) -> bool {
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// 被控端交互式确认提示：打印主控端信息与一次性密码校验状态，从标准输入读取一行决定接受或拒绝。
///
/// 供终端形态的被控端（Windows/Linux `mz-host`、PoC CLI）复用；GUI/服务化场景可改用
/// [`HostRuntime::wait_incoming`] + [`HostRuntime::accept_incoming`] / [`HostRuntime::reject_incoming`]。
pub async fn prompt_connection_confirmation(incoming: &HostIncoming) -> bool {
    use std::io::Write as _;
    let key_id =
        key_id_from_pubkey(&incoming.controller.pubkey).unwrap_or_else(|_| "invalid".to_string());
    println!();
    println!(
        "收到主控连接请求：{}（{}，公钥标识 {}）",
        incoming.controller.name,
        incoming.controller.platform.as_str(),
        key_id
    );
    if let Some(device_id) = &incoming.controller.device_id {
        println!("主控设备码：{device_id}");
    }
    println!(
        "连接码校验：{}",
        if incoming.password_ok {
            "通过"
        } else {
            "未通过"
        }
    );
    println!("防诈骗提醒：如非本人预期，或对方要求转账、提供验证码，请拒绝并立即挂断。");
    print!("允许对方控制本机？输入 y 接受，其他输入拒绝 [y/N]: ");
    let _ = std::io::stdout().flush();
    let line = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        line
    })
    .await
    .unwrap_or_default();
    let accepted = parse_connection_confirmation(&line);
    if accepted {
        println!("已接受主控连接请求");
    } else {
        println!("已拒绝主控连接请求");
    }
    accepted
}

/// 解析逐文件接收确认输入：`y` / `yes`（大小写不敏感）接受，其余（含空行/EOF）拒绝。
pub fn parse_file_confirmation(line: &str) -> bool {
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// 被控端逐文件接收确认提示：打印远端文件名与大小，从标准输入读取一行决定是否接收。
///
/// 调用方应先校验 offer（`mz_core::file::validate_file_offer`），避免把未校验的远端文件名
/// 直接输出到终端；EOF/空行视为拒绝。供终端形态的 Linux/Windows 被控端复用。
pub async fn prompt_file_confirmation(name: &str, size: u64) -> bool {
    use std::io::Write as _;
    println!();
    println!("主控端请求发送文件：{name}（{size} 字节）");
    println!("防诈骗提醒：请确认这是你预期接收的文件，且来自你信任的主控端。");
    print!("允许接收并保存该文件到本机文件接收目录？输入 y 接受，其他输入拒绝 [y/N]: ");
    let _ = std::io::stdout().flush();
    let line = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        line
    })
    .await
    .unwrap_or_default();
    let accepted = parse_file_confirmation(&line);
    if accepted {
        println!("已接受文件接收请求：{name}（{size} 字节）");
    } else {
        println!("已拒绝文件接收请求：{name}");
    }
    accepted
}

#[derive(Clone)]
pub struct HostInfo {
    pub gateway_addr: SocketAddr,
    /// 本机自动化/测试使用的回环信令地址（明文模式 `ws://`，直连模式 `wss://`）。
    pub ws_url: String,
    /// 局域网其他设备应连接的信令地址（明文模式 `ws://`，直连模式 `wss://`）。
    pub lan_ws_url: String,
    pub device_id: String,
    /// 永久连接码（可重复使用，不随临时码会话结束失效）。
    pub password: String,
    /// 临时连接码（仅可使用一次，本次会话结束后失效；重启被控端生成新码）。
    pub temporary_code: String,
    /// 本机设备身份 Ed25519 公钥（标准 Base64）。
    pub pubkey: String,
    /// 直连模式 TLS 证书 SHA-256 指纹（小写十六进制）；明文局域网模式为 `None`。
    pub tls_fingerprint: Option<String>,
    /// 直连模式局域网 WSS 地址；明文局域网模式为 `None`。
    pub direct_ws_url: Option<String>,
}

impl std::fmt::Debug for HostInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostInfo")
            .field("gateway_addr", &self.gateway_addr)
            .field("ws_url", &self.ws_url)
            .field("lan_ws_url", &self.lan_ws_url)
            .field("device_id", &self.device_id)
            .field("password", &REDACTED_SECRET)
            .field("temporary_code", &REDACTED_SECRET)
            .field("pubkey", &self.pubkey)
            .field("tls_fingerprint", &self.tls_fingerprint)
            .field("direct_ws_url", &self.direct_ws_url)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct HostReport {
    pub session_id: String,
    pub peer_name: String,
    pub data_channel_ok: bool,
    pub ping_nonce: String,
    /// 双方计算一致的 6 位 SAS 确认码。
    pub sas_code: String,
    /// 本次会话开始前，主控端公钥是否已在配对记录中。
    pub peer_trusted: bool,
}

/// 已通过信令完成 offer / answer、并拿到原始 `control` DataChannel 的被控会话。
pub struct HostSession {
    pub session_id: String,
    pub peer_name: String,
    pub peer: PeerInfo,
    pub channel: Arc<dyn DataChannel>,
    /// 双方计算一致的 6 位 SAS 确认码（T6.2 起用于确认流程）。
    pub sas_code: String,
    /// 本次会话开始前，主控端公钥是否已在配对记录中（`false` 表示首次配对）。
    pub peer_trusted: bool,
    answerer: LanAnswerer,
}

impl HostSession {
    /// 取出 PeerConnection 状态流，用于在 DataChannel 未触发关闭时感知对端异常断开。
    pub fn take_connection_states(
        &mut self,
    ) -> Option<tokio::sync::mpsc::UnboundedReceiver<RTCPeerConnectionState>> {
        self.answerer.take_state_rx()
    }

    /// 是否协商启用了 H.264 视频发送轨。
    pub fn has_video(&self) -> bool {
        self.answerer.has_video()
    }

    /// 获取协商后的 H.264 视频轨写入句柄（主控 offer 含 video 媒体段且已协商成功时）。
    pub async fn video_sender(&self) -> Result<Option<crate::VideoSampleSender>> {
        self.answerer.video_sender().await
    }

    /// 是否协商启用了 Opus 音频发送轨。
    pub fn has_audio(&self) -> bool {
        self.answerer.has_audio()
    }

    /// 获取协商后的 Opus 音频轨写入句柄（主控 offer 含 audio 媒体段且已协商成功时）。
    pub async fn audio_sender(&self) -> Result<Option<crate::AudioSampleSender>> {
        self.answerer.audio_sender().await
    }

    /// 取出等待 `control` 期间已暂存的 `file` DataChannel（主控端创建了 `file` 通道时）。
    pub fn take_file_channel(&mut self) -> Option<Arc<dyn DataChannel>> {
        self.answerer.take_file_channel()
    }

    /// 取出等待 `control` 期间已暂存的 `terminal` DataChannel。
    pub fn take_terminal_channel(&mut self) -> Option<Arc<dyn DataChannel>> {
        self.answerer.take_terminal_channel()
    }

    /// 等待主控端的 `file` DataChannel（不存在或超时返回 `None`）。
    pub async fn wait_file_channel(&mut self, limit: Duration) -> Option<Arc<dyn DataChannel>> {
        self.answerer.wait_file_channel(limit).await
    }

    /// 等待主控端的 `terminal` DataChannel（不存在或超时返回 `None`）。
    pub async fn wait_terminal_channel(&mut self, limit: Duration) -> Option<Arc<dyn DataChannel>> {
        self.answerer.wait_terminal_channel(limit).await
    }

    /// 取出剩余的 DataChannel 接收端，用于后台等待 `file` 通道而不阻塞 `control`。
    pub fn take_channel_receiver(
        &mut self,
    ) -> Option<tokio::sync::mpsc::UnboundedReceiver<Arc<dyn DataChannel>>> {
        self.answerer.take_channel_receiver()
    }

    pub async fn close(self) {
        self.answerer.close().await;
    }
}

/// 可复用的局域网被控端运行时：注册一次，持续接受后续主控会话。
pub struct HostRuntime {
    config: HostConfig,
    sig: SignalClient,
    info: HostInfo,
    gateway_task: JoinHandle<()>,
    identity: Arc<DeviceIdentity>,
    pairing: PairingStore,
}

impl HostRuntime {
    /// 启动明文局域网网关（`ws://`，兼容既有 PoC/测试）。
    pub async fn start(config: HostConfig) -> Result<Self> {
        let (addr, gateway_task) = start_lan_gateway(&config.bind, LAN_PASSWORD_TTL_SECS).await?;
        let ws_url = format_ws_url(loopback_ip(), addr.port());
        let lan_ip = detect_lan_ip().unwrap_or_else(loopback_ip);
        let lan_ws_url = format_ws_url(lan_ip, addr.port());
        Self::register(config, addr, gateway_task, ws_url, lan_ws_url, None).await
    }

    /// 启动直连模式：内置 WSS 网关（TLS + 自签名证书持久化），主控端使用证书指纹固定校验。
    pub async fn start_direct(
        config: HostConfig,
        direct_bind: &str,
        cert_dir: &std::path::Path,
        extra_sans: &[String],
    ) -> Result<Self> {
        let identity = DirectTlsIdentity::load_or_generate(cert_dir, extra_sans)?;
        let (addr, gateway_task) = start_lan_gateway_tls_reloadable(
            direct_bind,
            LAN_PASSWORD_TTL_SECS,
            &identity,
            cert_dir,
            TLS_RELOAD_INTERVAL,
        )
        .await?;
        let ws_url = format_wss_url(loopback_ip(), addr.port());
        let lan_ip = detect_lan_ip().unwrap_or_else(loopback_ip);
        let lan_ws_url = format_wss_url(lan_ip, addr.port());
        tracing::info!(
            url = %lan_ws_url,
            fingerprint = %identity.fingerprint_sha256,
            cert_dir = %cert_dir.display(),
            "直连 WSS 网关已启动"
        );
        Self::register(
            config,
            addr,
            gateway_task,
            ws_url,
            lan_ws_url,
            Some(identity.fingerprint_sha256),
        )
        .await
    }

    async fn register(
        config: HostConfig,
        addr: SocketAddr,
        gateway_task: JoinHandle<()>,
        ws_url: String,
        lan_ws_url: String,
        tls_fingerprint: Option<String>,
    ) -> Result<Self> {
        let identity = match config.identity.clone() {
            Some(identity) => identity,
            None => match DeviceIdentity::load_or_create(&default_identity_path()) {
                Ok(identity) => Arc::new(identity),
                Err(err) => {
                    gateway_task.abort();
                    return Err(err.context("加载或生成被控端设备身份失败"));
                }
            },
        };
        if mz_core::connection_code::is_valid_permanent_code(&config.password) {
            if let Err(err) = mz_core::connection_code::validate_permanent_code(
                &identity,
                &config.device_id,
                &config.password,
            ) {
                gateway_task.abort();
                return Err(err.context("永久连接码校验失败（需由当前设备身份生成并与设备码一致）"));
            }
        }
        let pairing = match config.pairing.clone() {
            Some(store) => store,
            None => match PairingStore::open(default_pairing_path()) {
                Ok(store) => store,
                Err(err) => {
                    gateway_task.abort();
                    return Err(err.context("加载被控端配对记录失败"));
                }
            },
        };
        let sig = match tls_fingerprint.as_deref() {
            Some(fingerprint) => SignalClient::connect_pinned(&ws_url, fingerprint).await,
            None => SignalClient::connect(&ws_url).await,
        };
        let mut sig = match sig {
            Ok(sig) => sig,
            Err(err) => {
                gateway_task.abort();
                return Err(err);
            }
        };

        let registered = async {
            let hello = HelloPayload {
                role: Role::Host,
                device_id: Some(config.device_id.clone()),
                name: config.name.clone(),
                platform: config.platform,
                pubkey: identity.pubkey_base64(),
                capabilities: vec!["datachannel".to_string(), "lan-x11".to_string()],
                mode: Some("direct".to_string()),
            };
            sig.send("hello", &hello).await?;
            let ack_env = timeout(Duration::from_secs(5), sig.recv_type(&["hello_ack"]))
                .await
                .context("等待 hello_ack 超时")??;
            let _: HelloAckPayload = ack_env.payload_as()?;

            let mut temporary_code = generate_connection_code();
            while temporary_code == config.password {
                temporary_code = generate_connection_code();
            }
            let temporary_hash = hash_one_time_password(&config.device_id, &temporary_code);
            let permanent_hash = hash_one_time_password(&config.device_id, &config.password);
            sig.send(
                "host_register",
                &HostRegisterPayload {
                    device_id: config.device_id.clone(),
                    name: config.name.clone(),
                    one_time_password_hash: temporary_hash,
                    permanent_code_hash: Some(permanent_hash),
                    allow_unattended: true,
                },
            )
            .await?;
            let reg_env = timeout(Duration::from_secs(5), sig.recv_type(&["host_registered"]))
                .await
                .context("等待 host_registered 超时")??;
            let _: HostRegisteredPayload = reg_env.payload_as()?;
            tracing::info!(
                device_id = %config.device_id,
                key_id = %identity.key_id(),
                pubkey = %identity.pubkey_base64(),
                "主机已注册到局域网网关，等待主控连接"
            );
            Ok(temporary_code)
        }
        .await;
        let temporary_code = match registered {
            Ok(code) => code,
            Err(err) => {
                gateway_task.abort();
                let _ = sig.close().await;
                return Err(err);
            }
        };

        let info = HostInfo {
            gateway_addr: addr,
            ws_url,
            lan_ws_url: lan_ws_url.clone(),
            device_id: config.device_id.clone(),
            password: config.password.clone(),
            temporary_code,
            pubkey: identity.pubkey_base64(),
            direct_ws_url: tls_fingerprint.as_ref().map(|_| lan_ws_url),
            tls_fingerprint,
        };
        Ok(Self {
            config,
            sig,
            info,
            gateway_task,
            identity,
            pairing,
        })
    }

    pub fn info(&self) -> HostInfo {
        self.info.clone()
    }

    pub fn device_id(&self) -> &str {
        &self.config.device_id
    }

    /// 读取下一条期望的信令；忽略上一会话遗留的 `session_end`、对端离线等过期错误。
    ///
    /// 例如主控端被强杀后，网关已清理会话并通知主机；主机随后补发上一会话的 `session_end`
    /// 会收到 `bad_request: unknown session`，这类错误不应影响下一会话。
    async fn recv_expected(&mut self, expected: &[&str]) -> Result<Envelope> {
        loop {
            let env = self.sig.recv().await?;
            if expected.contains(&env.msg_type.as_str()) {
                return Ok(env);
            }
            if env.msg_type == "error" {
                let err: ErrorPayload = env.payload_as().unwrap_or(ErrorPayload {
                    code: "unknown".to_string(),
                    message: "invalid error payload".to_string(),
                    ref_id: None,
                });
                let stale = err.code == error_codes::BAD_REQUEST
                    && err.message.to_ascii_lowercase().contains("unknown session");
                if stale {
                    tracing::debug!(%err.message, "忽略上一会话遗留的信令错误");
                    continue;
                }
                bail!("信令错误 {}: {}", err.code, err.message);
            }
            tracing::debug!(
                msg_type = %env.msg_type,
                "忽略无关信令消息（等待 {:?}）",
                expected
            );
        }
    }

    /// 等待下一个主控请求，完成自动确认、SDP 交换并返回已建立的 `control` DataChannel。
    ///
    /// 返回时 DataChannel 可能尚未触发 `OnOpen`，调用方首次 `poll()` 时即可收到打开事件。
    pub async fn accept_session(&mut self, incoming_timeout: Duration) -> Result<HostSession> {
        self.accept_session_with_options(incoming_timeout, false)
            .await
    }

    /// 与 [`accept_session`](Self::accept_session) 相同，但当主控 offer 含 `m=video` 且
    /// `enable_video` 为真时，启用 H.264 视频发送轨（可通过 [`HostSession::video_sender`] 写入样本）。
    pub async fn accept_session_with_options(
        &mut self,
        incoming_timeout: Duration,
        enable_video: bool,
    ) -> Result<HostSession> {
        self.accept_session_with_video_bitrate(
            incoming_timeout,
            enable_video,
            crate::webrtc_lan::DEFAULT_VIDEO_BITRATE_BPS,
        )
        .await
    }

    /// 同 [`accept_session_with_options`](Self::accept_session_with_options)，并指定视频发送端
    /// GCC/TWCC 拥塞控制与 pacer 的初始码率（bps）。
    pub async fn accept_session_with_video_bitrate(
        &mut self,
        incoming_timeout: Duration,
        enable_video: bool,
        initial_video_bitrate: u32,
    ) -> Result<HostSession> {
        self.accept_session_with_media(incoming_timeout, enable_video, false, initial_video_bitrate)
            .await
    }

    /// 同 [`accept_session_with_video_bitrate`](Self::accept_session_with_video_bitrate)，额外通过
    /// `enable_audio` 控制是否在主控 offer 含 `m=audio` 时启用 Opus 音频发送轨（T3.7）。
    pub async fn accept_session_with_media(
        &mut self,
        incoming_timeout: Duration,
        enable_video: bool,
        enable_audio: bool,
        initial_video_bitrate: u32,
    ) -> Result<HostSession> {
        let incoming = self.wait_incoming(incoming_timeout).await?;
        if self.config.require_confirmation && !prompt_connection_confirmation(&incoming).await {
            self.reject_incoming(&incoming.session_id, "user_rejected")
                .await?;
            bail!("已拒绝主控连接请求（user_rejected）");
        }
        self.accept_incoming_with_media(incoming, enable_video, enable_audio, initial_video_bitrate)
            .await
    }

    /// 等待下一个主控连接请求（不自动接受，可交给确认 UI 或交互提示决定）。
    pub async fn wait_incoming(&mut self, incoming_timeout: Duration) -> Result<HostIncoming> {
        let incoming_env = timeout(
            incoming_timeout,
            self.recv_expected(&["incoming_connection"]),
        )
        .await
        .map_err(|_| anyhow::anyhow!("等待主控连接超时"))??;
        let incoming: IncomingConnectionPayload = incoming_env.payload_as()?;
        tracing::info!(
            session_id = %incoming.session_id,
            controller = %incoming.controller.name,
            password_ok = incoming.password_ok,
            "收到主控连接请求"
        );
        Ok(HostIncoming {
            session_id: incoming.session_id,
            controller: incoming.controller,
            password_ok: incoming.password_ok,
        })
    }

    /// 拒绝主控连接请求（`reason`: `user_rejected` / `busy` / `bad_password`）。
    pub async fn reject_incoming(&mut self, session_id: &str, reason: &str) -> Result<()> {
        self.sig
            .send(
                "connection_rejected",
                &ConnectionRejectedPayload {
                    session_id: session_id.to_string(),
                    reason: reason.to_string(),
                },
            )
            .await?;
        tracing::info!(session_id = %session_id, reason, "已拒绝主控连接请求");
        Ok(())
    }

    /// 确认接受一个等待中的主控连接请求并完成 WebRTC offer / answer 协商。
    pub async fn accept_incoming(
        &mut self,
        incoming: HostIncoming,
        enable_video: bool,
        initial_video_bitrate: u32,
    ) -> Result<HostSession> {
        self.accept_incoming_with_media(incoming, enable_video, false, initial_video_bitrate)
            .await
    }

    /// 同 [`accept_incoming`](Self::accept_incoming)，并在 `enable_audio` 为真且 offer 含
    /// `m=audio` 时启用 Opus 音频发送轨。
    pub async fn accept_incoming_with_media(
        &mut self,
        incoming: HostIncoming,
        enable_video: bool,
        enable_audio: bool,
        initial_video_bitrate: u32,
    ) -> Result<HostSession> {
        let session_id = incoming.session_id;
        let controller_name = incoming.controller.name;
        self.sig
            .send(
                "connection_accepted",
                &ConnectionAcceptedPayload {
                    session_id: session_id.clone(),
                    allow_clipboard: true,
                    allow_file: true,
                },
            )
            .await?;
        tracing::info!(
            session_id = %session_id,
            controller = %controller_name,
            "已接受主控连接请求，等待会话启动"
        );

        let started_env = timeout(
            Duration::from_secs(10),
            self.recv_expected(&["session_started"]),
        )
        .await
        .context("等待 session_started 超时")??;
        let started: SessionStartedPayload = started_env.payload_as()?;
        if started.session_id != session_id {
            bail!("session_started 的 session_id 与请求不一致");
        }
        tracing::info!(
            session_id = %started.session_id,
            peer = %started.peer.name,
            "会话已建立，等待 WebRTC offer"
        );

        let offer_env = timeout(Duration::from_secs(20), self.recv_expected(&["offer"]))
            .await
            .context("等待 offer 超时")??;
        let offer: SdpPayload = offer_env.payload_as()?;
        if offer.session_id != started.session_id {
            bail!("offer 的 session_id 不匹配");
        }
        let offer_fingerprint = match verify_sdp_fingerprint(
            &started.peer.pubkey,
            &started.session_id,
            SdpKind::Offer,
            &offer.sdp,
            &offer.fingerprint_sig,
        ) {
            Ok(fingerprint) => fingerprint,
            Err(err) => {
                tracing::warn!(
                    session_id = %started.session_id,
                    peer = %started.peer.name,
                    error = %format!("{err:#}"),
                    "主控 offer 的 DTLS 指纹验签失败，拒绝会话"
                );
                self.end_session(&started.session_id, "fingerprint_verify_failed")
                    .await;
                return Err(err.context("offer 的 DTLS 指纹验签失败"));
            }
        };

        let offer_has_video = enable_video && offer.sdp.contains("m=video");
        let offer_has_audio = enable_audio && offer.sdp.contains("m=audio");
        let mut answerer = match (offer_has_video, offer_has_audio) {
            (true, true) => {
                tracing::info!(
                    session_id = %started.session_id,
                    initial_bitrate = initial_video_bitrate,
                    "offer 含视频与音频媒体段，启用 H.264 视频与 Opus 音频发送轨"
                );
                LanAnswerer::new_with_video_and_audio(initial_video_bitrate).await?
            }
            (true, false) => {
                tracing::info!(
                    session_id = %started.session_id,
                    initial_bitrate = initial_video_bitrate,
                    "offer 含视频媒体段，启用 H.264 视频发送轨"
                );
                LanAnswerer::new_with_video_bitrate(initial_video_bitrate).await?
            }
            (false, true) => {
                tracing::info!(
                    session_id = %started.session_id,
                    "offer 含音频媒体段，启用 Opus 音频发送轨"
                );
                LanAnswerer::new_with_audio().await?
            }
            (false, false) => LanAnswerer::new().await?,
        };
        let answer_sdp = answerer.accept_offer(&offer.sdp).await?;
        let answer_fingerprint = extract_dtls_fingerprint(&answer_sdp)?;
        let fingerprint_sig = self.identity.sign_dtls_fingerprint(
            &started.session_id,
            SdpKind::Answer,
            &answer_fingerprint,
        )?;
        let sas = sas_code(
            &self.identity.pubkey_base64(),
            &started.peer.pubkey,
            &answer_fingerprint,
            &offer_fingerprint,
        )?;
        self.sig
            .send(
                "answer",
                &SdpPayload {
                    session_id: started.session_id.clone(),
                    sdp: answer_sdp,
                    fingerprint_sig,
                },
            )
            .await?;
        let peer_key =
            key_id_from_pubkey(&started.peer.pubkey).unwrap_or_else(|_| "invalid".to_string());
        let peer_trusted = self.pairing.is_trusted(&started.peer.pubkey).is_some();
        tracing::info!(
            session_id = %started.session_id,
            peer = %started.peer.name,
            peer_key = %peer_key,
            peer_trusted,
            sas = %sas,
            local_key = %self.identity.key_id(),
            "offer DTLS 指纹验签通过，answer 已签名（SAS 确认码 {}，{}）",
            sas,
            if peer_trusted { "已配对设备" } else { "首次配对" }
        );

        // 首次配对时主控端需要人工核对 SAS 并确认“信任此设备”，留足等待时间；
        // 期间若主控端取消（session_end，例如用户拒绝 SAS），立即中止等待并回到可接受新会话状态。
        let channel = tokio::select! {
            result = answerer.wait_data_channel(Duration::from_secs(60)) => result?,
            end_env = self.recv_expected(&["session_end"]) => {
                let end_env = end_env?;
                let end: SessionEndPayload = end_env.payload_as()?;
                answerer.close().await;
                bail!(
                    "主控端在建立 DataChannel 前结束会话（{}）",
                    end.reason
                );
            }
        };
        match self.pairing.trust_peer(
            &started.peer.pubkey,
            &started.peer.name,
            started.peer.platform.as_str(),
            &sas,
        ) {
            Ok(true) => tracing::info!(
                session_id = %started.session_id,
                peer = %started.peer.name,
                peer_key = %peer_key,
                sas = %sas,
                "首次配对已完成：已记录主控端公钥与首次 SAS"
            ),
            Ok(false) => tracing::debug!(
                session_id = %started.session_id,
                peer_key = %peer_key,
                sas = %sas,
                "配对记录已更新最近会话信息"
            ),
            Err(err) => tracing::warn!(
                session_id = %started.session_id,
                error = %format!("{err:#}"),
                "保存主控端配对记录失败"
            ),
        }
        Ok(HostSession {
            session_id: started.session_id,
            peer_name: started.peer.name.clone(),
            peer: started.peer,
            channel,
            sas_code: sas,
            peer_trusted,
            answerer,
        })
    }

    /// 当前会话进行期间响应新的主控连接请求：收到 `incoming_connection` 立即回复
    /// `connection_rejected{reason:"busy"}`，其余信令消息忽略。该 future 不返回，
    /// 由调用方在会话结束后通过 `tokio::select!` 取消。
    pub async fn reject_new_requests_while_busy(&mut self) {
        loop {
            match self.sig.recv().await {
                Ok(env) if env.msg_type == "incoming_connection" => {
                    if let Ok(incoming) = env.payload_as::<IncomingConnectionPayload>() {
                        tracing::info!(
                            session_id = %incoming.session_id,
                            controller = %incoming.controller.name,
                            "主机正忙，拒绝新主控连接请求"
                        );
                        let _ = self
                            .sig
                            .send(
                                "connection_rejected",
                                &ConnectionRejectedPayload {
                                    session_id: incoming.session_id,
                                    reason: "busy".to_string(),
                                },
                            )
                            .await;
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::debug!(error = %format!("{err:#}"), "会话期间读取信令失败，稍后重试");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    }

    pub async fn end_session(&mut self, session_id: &str, reason: &str) {
        let _ = self
            .sig
            .send(
                "session_end",
                &SessionEndPayload {
                    session_id: session_id.to_string(),
                    reason: reason.to_string(),
                },
            )
            .await;
    }
}

impl Drop for HostRuntime {
    fn drop(&mut self) {
        self.gateway_task.abort();
    }
}

/// 单会话 PoC 入口：启动网关并等待一次主控连接完成 ping/pong。
pub struct HostHandle {
    pub info: HostInfo,
    join: Option<JoinHandle<Result<HostReport>>>,
}

impl HostHandle {
    /// 启动网关、完成设备注册并开始等待主控连接；返回时主控端即可连接 `info.lan_ws_url`。
    pub async fn start(config: HostConfig) -> Result<Self> {
        let runtime = HostRuntime::start(config).await?;
        Self::from_runtime(runtime)
    }

    /// 启动直连模式 WSS 网关并等待一次主控连接完成 ping/pong（PoC 入口）。
    pub async fn start_direct(
        config: HostConfig,
        direct_bind: &str,
        cert_dir: &std::path::Path,
        extra_sans: &[String],
    ) -> Result<Self> {
        let runtime = HostRuntime::start_direct(config, direct_bind, cert_dir, extra_sans).await?;
        Self::from_runtime(runtime)
    }

    fn from_runtime(mut runtime: HostRuntime) -> Result<Self> {
        let info = runtime.info();
        let join = tokio::spawn(async move {
            let session = runtime.accept_session(Duration::from_secs(300)).await?;
            let nonce =
                wait_ping_and_reply(session.channel.clone(), Duration::from_secs(20)).await?;
            tracing::info!(%nonce, "已通过局域网 DataChannel 回复 pong");
            let report = HostReport {
                session_id: session.session_id.clone(),
                peer_name: session.peer_name.clone(),
                data_channel_ok: true,
                ping_nonce: nonce,
                sas_code: session.sas_code.clone(),
                peer_trusted: session.peer_trusted,
            };
            session.close().await;
            runtime.end_session(&report.session_id, "poc_done").await;
            Ok(report)
        });
        Ok(Self {
            info,
            join: Some(join),
        })
    }

    /// 等待本次主控会话完成（DataChannel ping/pong 成功）。
    pub async fn wait(mut self) -> Result<HostReport> {
        let join = self.join.take().expect("host join handle missing");
        join.await.context("主机任务异常退出")?
    }
}

impl Drop for HostHandle {
    fn drop(&mut self) {
        if let Some(join) = &self.join {
            join.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_config_debug_redacts_password() {
        let config = HostConfig {
            bind: "0.0.0.0:8080".to_string(),
            device_id: "MZ-TEST".to_string(),
            password: "123456".to_string(),
            name: "测试主机".to_string(),
            platform: Platform::Windows,
            identity: None,
            pairing: None,
            require_confirmation: true,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("123456"));
        assert!(debug.contains(REDACTED_SECRET));

        let info = HostInfo {
            gateway_addr: "127.0.0.1:8080".parse().unwrap(),
            ws_url: "ws://127.0.0.1:8080/ws".to_string(),
            lan_ws_url: "ws://127.0.0.1:8080/ws".to_string(),
            device_id: "MZ-TEST".to_string(),
            password: "654321".to_string(),
            temporary_code: "112233".to_string(),
            pubkey: "PUB".to_string(),
            tls_fingerprint: None,
            direct_ws_url: None,
        };
        let debug = format!("{info:?}");
        assert!(!debug.contains("654321"));
        assert!(!debug.contains("112233"));
        assert!(debug.contains(REDACTED_SECRET));
    }

    #[test]
    fn parses_connection_confirmation_answers() {
        for accepted in ["y", "Y", "yes", "YES", " yes ", "Y\r\n"] {
            assert!(
                parse_connection_confirmation(accepted),
                "{accepted:?} 应视为接受"
            );
        }
        for rejected in ["", "\r\n", "n", "N", "no", "0", "maybe", "yy"] {
            assert!(
                !parse_connection_confirmation(rejected),
                "{rejected:?} 应视为拒绝"
            );
        }
    }

    #[test]
    fn parses_file_confirmation_answers() {
        for accepted in ["y", "Y", "yes", "YES", " yes ", "Y\r\n"] {
            assert!(parse_file_confirmation(accepted), "{accepted:?} 应视为接受");
        }
        for rejected in ["", "\r\n", "n", "N", "no", "0", "maybe", "yy"] {
            assert!(
                !parse_file_confirmation(rejected),
                "{rejected:?} 应视为拒绝"
            );
        }
    }
}
