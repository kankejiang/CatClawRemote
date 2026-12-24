//! 猫爪远程信令服务（P0：T1.1 骨架 + T1.2 设备注册/一次性密码 + T1.3 会话房间与 SDP/ICE 转发 + T1.4 TURN 短期凭证）。
//!
//! 当前实现：
//! - `GET /healthz`：健康检查
//! - `GET /ws`：WebSocket 信令入口
//!   - `hello` → `hello_ack`（分配 session_id）
//!   - `heartbeat` → `heartbeat_ack`
//!   - `host_register` → `host_registered`（被控端注册设备与一次性密码哈希）
//!   - `connect_request` → 向被控端推送 `incoming_connection`（失败返回 `connect_failed`）
//!   - `connection_accepted` / `connection_rejected` → 建立/拒绝会话
//!   - `session_started`（含 ICE 服务器配置）→ 双方
//!   - `offer` / `answer` / `ice_candidate` / `ice_gathering_done` / `session_end` 在会话双方间转发
//!   - `turn_refresh` → `turn_credentials`（coturn REST 短期凭证；未配置 TURN 时返回 `not_implemented`）
//!   - 版本不匹配 / 非法 JSON / 未实现消息 → `error`
//!
//! T1.5 起在此基础上增加限流与指标。当前状态全部保存在进程内存中。

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use mz_core::{
    error_codes, verify_one_time_password, ConnectFailedPayload, ConnectRequestPayload,
    ConnectionAcceptedPayload, ConnectionRejectedPayload, Envelope, ErrorPayload,
    HeartbeatAckPayload, HelloAckPayload, HelloPayload, HostRegisterPayload, HostRegisteredPayload,
    IceCandidatePayload, IceGatheringDonePayload, IceServer, IncomingConnectionPayload, PeerInfo,
    Platform, Role, SdpPayload, SessionEndPayload, SessionStartedPayload, TurnRefreshPayload,
    PROTOCOL_VERSION,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{net::TcpListener, sync::mpsc};
use tracing::{debug, info, warn};
use uuid::Uuid;

pub mod turn;
use turn::TurnConfig;

/// 默认最大并发 WebSocket 连接数。
const DEFAULT_MAX_CONNECTIONS: usize = 4096;
/// 默认单条 WebSocket 消息上限（256 KiB，远大于 SDP 等控制消息）。
const DEFAULT_WS_MAX_MESSAGE_BYTES: usize = 256 * 1024;
/// 默认单个 WebSocket 帧上限（128 KiB）。
const DEFAULT_WS_MAX_FRAME_BYTES: usize = 128 * 1024;
/// 密码失败计数条目超过该时长未再失败则清理（30 分钟）。
const PASSWORD_FAILURE_WINDOW_MS: u64 = 30 * 60 * 1000;
/// 密码失败计数表条目上限（防止大量伪造设备码导致内存增长）。
const PASSWORD_FAILURE_MAX_ENTRIES: usize = 4096;

/// 应用状态：连接表、在线设备表、会话表与计数器。
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Mutex<ServerState>>,
    connections: Arc<AtomicUsize>,
    started_at_ms: u64,
    host_password_ttl_secs: u64,
    rate_limit_per_min: u32,
    max_connections: usize,
    ws_max_message_bytes: usize,
    ws_max_frame_bytes: usize,
    stun_urls: Option<Vec<String>>,
    turn: Option<TurnConfig>,
}

#[derive(Default)]
struct ServerState {
    conns: HashMap<String, ConnCtx>,
    devices: HashMap<String, DeviceEntry>,
    sessions: HashMap<String, SessionEntry>,
    /// 按目标设备码统计的跨连接密码失败与退避（内存态，不持久化、不含密码/内容）。
    password_failures: HashMap<String, PasswordFailureEntry>,
}

#[derive(Default, Clone)]
struct PasswordFailureEntry {
    attempts: u32,
    blocked_until_ms: u64,
    last_failure_ms: u64,
}

#[derive(Clone)]
struct ConnCtx {
    role: Role,
    name: String,
    platform: Platform,
    pubkey: String,
    device_id: Option<String>,
    tx: mpsc::UnboundedSender<Message>,
    rate_window_start_ms: u64,
    rate_count: u32,
    failed_password_attempts: u32,
    password_blocked_until_ms: u64,
}

#[derive(Clone)]
struct DeviceEntry {
    conn_id: String,
    name: String,
    platform: Platform,
    pubkey: String,
    /// 临时连接码哈希（兼容旧协议时也存旧一次性密码哈希）。
    temporary_code_hash: Option<String>,
    temporary_code_expires_at: u64,
    /// 临时连接码对应的会话结束过，后续不能再次使用（仅新协议永久码存在时生效）。
    temporary_code_consumed: bool,
    /// 永久连接码哈希；旧被控端为 `None`。
    permanent_code_hash: Option<String>,
    #[allow(dead_code)]
    allow_unattended: bool,
}

#[derive(Clone)]
struct SessionEntry {
    session_id: String,
    device_id: String,
    host_conn: String,
    controller_conn: String,
    host: PeerInfo,
    started: bool,
    /// 本次会话使用临时连接码认证；会话结束（且已开始）后临时码失效。
    uses_temporary_code: bool,
}

/// 关闭会话：已开始的临时连接码会话结束后，永久标记该临时码失效。
fn retire_session(st: &mut ServerState, session_id: &str) -> Option<SessionEntry> {
    let session = st.sessions.remove(session_id)?;
    if session.started && session.uses_temporary_code {
        if let Some(device) = st.devices.get_mut(&session.device_id) {
            device.temporary_code_consumed = true;
        }
    }
    Some(session)
}

impl AppState {
    pub fn new() -> Self {
        let ttl = std::env::var("SIGNAL_HOST_PASSWORD_TTL_SECS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(300);
        Self::with_password_ttl(ttl)
    }

    /// 指定一次性密码有效期的构造器（测试用）。
    pub fn with_password_ttl(ttl_secs: u64) -> Self {
        let rate_limit_per_min = std::env::var("SIGNAL_RATE_LIMIT_PER_MIN")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(120);
        let max_connections = std::env::var("SIGNAL_MAX_CONNECTIONS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(DEFAULT_MAX_CONNECTIONS);
        let ws_max_message_bytes = std::env::var("SIGNAL_WS_MAX_MESSAGE_BYTES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value >= 1024)
            .unwrap_or(DEFAULT_WS_MAX_MESSAGE_BYTES);
        let ws_max_frame_bytes = std::env::var("SIGNAL_WS_MAX_FRAME_BYTES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value >= 512)
            .unwrap_or(DEFAULT_WS_MAX_FRAME_BYTES)
            .min(ws_max_message_bytes);
        Self {
            inner: Arc::new(Mutex::new(ServerState::default())),
            connections: Arc::new(AtomicUsize::new(0)),
            started_at_ms: now_ms(),
            host_password_ttl_secs: ttl_secs.max(1),
            rate_limit_per_min,
            max_connections,
            ws_max_message_bytes,
            ws_max_frame_bytes,
            stun_urls: None,
            turn: TurnConfig::from_env(),
        }
    }

    /// 覆盖最大并发 WebSocket 连接数（超出返回 503 server_busy；测试用）。
    pub fn with_max_connections(mut self, max_connections: usize) -> Self {
        self.max_connections = max_connections.max(1);
        self
    }

    /// 覆盖 WebSocket 单条消息/单个帧大小上限（测试用）。
    pub fn with_ws_limits(mut self, max_message_bytes: usize, max_frame_bytes: usize) -> Self {
        self.ws_max_message_bytes = max_message_bytes.max(1024);
        self.ws_max_frame_bytes = max_frame_bytes.max(512).min(self.ws_max_message_bytes);
        self
    }

    /// 覆盖 TURN 配置（测试或自定义配置用）。
    pub fn with_turn(mut self, turn: Option<TurnConfig>) -> Self {
        self.turn = turn;
        self
    }

    /// 覆盖 STUN URL 列表（传空列表用于纯局域网直连，不下发外部 STUN）。
    pub fn with_stun_servers(mut self, urls: Vec<String>) -> Self {
        self.stun_urls = Some(
            urls.into_iter()
                .map(|url| url.trim().to_string())
                .filter(|url| !url.is_empty())
                .collect(),
        );
        self
    }

    /// 覆盖每连接每分钟消息上限（测试用）。
    pub fn with_rate_limit(mut self, messages_per_min: u32) -> Self {
        self.rate_limit_per_min = messages_per_min.max(1);
        self
    }

    /// 连接级令牌桶：每小时窗口内允许 `rate_limit_per_min` 条业务消息。
    fn allow_message(&self, conn_id: &str) -> bool {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(conn) = st.conns.get_mut(conn_id) else {
            return true;
        };
        let now = now_ms();
        if now.saturating_sub(conn.rate_window_start_ms) >= 60_000 {
            conn.rate_window_start_ms = now;
            conn.rate_count = 0;
        }
        if conn.rate_count >= self.rate_limit_per_min {
            return false;
        }
        conn.rate_count += 1;
        true
    }

    /// 连接断开时清理其设备注册与会话，并通知对端。
    fn cleanup_connection(&self, conn_id: &str) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ctx) = st.conns.remove(conn_id) else {
            return;
        };
        if ctx.role == Role::Host {
            st.devices.retain(|_, device| device.conn_id != conn_id);
        }

        let ended: Vec<SessionEntry> = st
            .sessions
            .values()
            .filter(|session| session.host_conn == conn_id || session.controller_conn == conn_id)
            .cloned()
            .collect();

        for session in ended {
            retire_session(&mut st, &session.session_id);
            let peer_conn = if session.host_conn == conn_id {
                &session.controller_conn
            } else {
                &session.host_conn
            };
            if let Some(peer) = st.conns.get(peer_conn) {
                send_typed(
                    &peer.tx,
                    "session_end",
                    &SessionEndPayload {
                        session_id: session.session_id.clone(),
                        reason: "peer_disconnected".to_string(),
                    },
                );
            }
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

/// 当前 Unix 毫秒时间戳。
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 清理过期密码失败条目并限制表大小，避免大量伪造设备码造成内存增长。
fn prune_password_failures(st: &mut ServerState, now: u64) {
    st.password_failures
        .retain(|_, entry| now.saturating_sub(entry.last_failure_ms) < PASSWORD_FAILURE_WINDOW_MS);
    if st.password_failures.len() >= PASSWORD_FAILURE_MAX_ENTRIES {
        if let Some(oldest) = st
            .password_failures
            .iter()
            .min_by_key(|(_, entry)| entry.last_failure_ms)
            .map(|(key, _)| key.clone())
        {
            st.password_failures.remove(&oldest);
        }
    }
}

/// 构造完整路由（供 main 与集成测试共用）。
pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/ws", get(ws_handler))
        .with_state(state)
}

/// 健康检查。
async fn healthz(State(state): State<AppState>) -> impl IntoResponse {
    let (online_devices, active_sessions) = {
        let st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        (st.devices.len(), st.sessions.len())
    };
    Json(json!({
        "status": "ok",
        "service": "mz-signaling",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": PROTOCOL_VERSION,
        "connections": state.connections.load(Ordering::Relaxed),
        "online_devices": online_devices,
        "active_sessions": active_sessions,
        "started_at_ms": state.started_at_ms,
        "server_time": now_ms(),
    }))
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    // 原子预占连接名额，避免并发升级绕过上限；升级失败/连接结束时由 guard 释放。
    let mut current = state.connections.load(Ordering::Relaxed);
    let guard = loop {
        if current >= state.max_connections {
            warn!(
                connections = current,
                max_connections = state.max_connections,
                "ws connection rejected: server busy"
            );
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "error",
                    "error": "server_busy",
                    "connections": current,
                    "max_connections": state.max_connections,
                })),
            )
                .into_response();
        }
        match state.connections.compare_exchange_weak(
            current,
            current + 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => {
                break ConnectionGuard {
                    connections: state.connections.clone(),
                }
            }
            Err(actual) => current = actual,
        }
    };
    ws.max_message_size(state.ws_max_message_bytes)
        .max_frame_size(state.ws_max_frame_bytes)
        .on_upgrade(move |socket| handle_socket(socket, state, guard))
        .into_response()
}

struct ConnectionGuard {
    connections: Arc<AtomicUsize>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.connections.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn handle_socket(socket: WebSocket, state: AppState, _guard: ConnectionGuard) {
    let connections = state.connections.load(Ordering::Relaxed);
    let connection_id = Uuid::new_v4().to_string();
    info!(%connection_id, connections, "ws connected");

    let (mut sender, mut receiver) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
    let writer = tokio::spawn(async move {
        while let Some(message) = out_rx.recv().await {
            if sender.send(message).await.is_err() {
                break;
            }
        }
        let _ = sender.close().await;
    });

    let mut hello: Option<HelloPayload> = None;

    while let Some(incoming) = receiver.next().await {
        let message = match incoming {
            Ok(m) => m,
            Err(err) => {
                warn!(%connection_id, error = %err, "ws receive error");
                break;
            }
        };

        match message {
            Message::Text(text) => {
                let raw = text.to_string();
                let env = match Envelope::parse(&raw) {
                    Ok(env) => env,
                    Err(err) => {
                        debug!(%connection_id, error = %err, "invalid json");
                        let reply =
                            error_message(error_codes::BAD_REQUEST, "invalid envelope JSON", None);
                        if out_tx.send(reply).is_err() {
                            break;
                        }
                        continue;
                    }
                };

                if !env.is_supported_version() {
                    let reply = error_message(
                        error_codes::UNSUPPORTED_VERSION,
                        &format!(
                            "unsupported protocol version: {} (server supports {})",
                            env.v, PROTOCOL_VERSION
                        ),
                        Some(env.id),
                    );
                    if out_tx.send(reply).is_err() {
                        break;
                    }
                    continue;
                }

                match env.msg_type.as_str() {
                    "hello" => match env.payload_as::<HelloPayload>() {
                        Ok(payload) => {
                            if hello.is_some() {
                                let reply = error_message(
                                    error_codes::BAD_REQUEST,
                                    "duplicate hello",
                                    Some(env.id),
                                );
                                if out_tx.send(reply).is_err() {
                                    break;
                                }
                                continue;
                            }
                            info!(
                                %connection_id,
                                role = ?payload.role,
                                platform = ?payload.platform,
                                name = %payload.name,
                                mode = ?payload.mode,
                                "hello"
                            );
                            {
                                let mut st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
                                st.conns.insert(
                                    connection_id.clone(),
                                    ConnCtx {
                                        role: payload.role,
                                        name: payload.name.clone(),
                                        platform: payload.platform,
                                        pubkey: payload.pubkey.clone(),
                                        device_id: payload.device_id.clone(),
                                        tx: out_tx.clone(),
                                        rate_window_start_ms: now_ms(),
                                        rate_count: 0,
                                        failed_password_attempts: 0,
                                        password_blocked_until_ms: 0,
                                    },
                                );
                            }
                            hello = Some(payload);
                            let ack = HelloAckPayload {
                                session_id: connection_id.clone(),
                                server_time: now_ms(),
                            };
                            let reply = envelope_message("hello_ack", &ack).unwrap_or_else(|| {
                                error_message(
                                    error_codes::INTERNAL,
                                    "failed to encode hello_ack",
                                    Some(env.id.clone()),
                                )
                            });
                            if out_tx.send(reply).is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            let reply = error_message(
                                error_codes::BAD_REQUEST,
                                &format!("invalid hello payload: {err}"),
                                Some(env.id),
                            );
                            if out_tx.send(reply).is_err() {
                                break;
                            }
                        }
                    },
                    "heartbeat" => {
                        if hello.is_none() {
                            let reply = error_message(
                                error_codes::UNAUTHORIZED,
                                "hello required before heartbeat",
                                Some(env.id),
                            );
                            if out_tx.send(reply).is_err() {
                                break;
                            }
                            continue;
                        }
                        let ack = HeartbeatAckPayload {
                            server_time: now_ms(),
                        };
                        let reply = envelope_message("heartbeat_ack", &ack).unwrap_or_else(|| {
                            error_message(
                                error_codes::INTERNAL,
                                "failed to encode heartbeat_ack",
                                Some(env.id.clone()),
                            )
                        });
                        if out_tx.send(reply).is_err() {
                            break;
                        }
                    }
                    _ => {
                        if hello.is_none() {
                            let reply = error_message(
                                error_codes::UNAUTHORIZED,
                                "hello required before other messages",
                                Some(env.id),
                            );
                            if out_tx.send(reply).is_err() {
                                break;
                            }
                            continue;
                        }
                        if !state.allow_message(&connection_id) {
                            let reply = error_message(
                                error_codes::RATE_LIMITED,
                                "too many messages, slow down",
                                Some(env.id),
                            );
                            if out_tx.send(reply).is_err() {
                                break;
                            }
                            continue;
                        }
                        if let Err(mut err) = process_message(&state, &connection_id, &env) {
                            if err.ref_id.is_none() {
                                err.ref_id = Some(env.id);
                            }
                            let reply = envelope_message("error", &err).unwrap_or_else(|| {
                                error_message(error_codes::INTERNAL, "failed to encode error", None)
                            });
                            if out_tx.send(reply).is_err() {
                                break;
                            }
                        }
                    }
                }
            }
            Message::Binary(_) => {
                let reply = error_message(
                    error_codes::BAD_REQUEST,
                    "binary frames are not supported on signaling channel",
                    None,
                );
                if out_tx.send(reply).is_err() {
                    break;
                }
            }
            Message::Close(frame) => {
                debug!(%connection_id, ?frame, "ws close");
                break;
            }
            // Ping/Pong 由底层自动处理；其他帧暂忽略。
            _ => {}
        }
    }

    state.cleanup_connection(&connection_id);
    drop(out_tx);
    writer.abort();
    info!(%connection_id, "ws disconnected");
}

fn process_message(state: &AppState, conn_id: &str, env: &Envelope) -> Result<(), ErrorPayload> {
    match env.msg_type.as_str() {
        "host_register" => handle_host_register(state, conn_id, env),
        "connect_request" => handle_connect_request(state, conn_id, env),
        "connection_accepted" => handle_connection_accepted(state, conn_id, env),
        "connection_rejected" => handle_connection_rejected(state, conn_id, env),
        "offer" => {
            let payload: SdpPayload = parse_payload(env)?;
            forward_session_payload(
                state,
                conn_id,
                "offer",
                &payload.session_id,
                &payload,
                false,
            )
        }
        "answer" => {
            let payload: SdpPayload = parse_payload(env)?;
            forward_session_payload(
                state,
                conn_id,
                "answer",
                &payload.session_id,
                &payload,
                false,
            )
        }
        "ice_candidate" => {
            let payload: IceCandidatePayload = parse_payload(env)?;
            forward_session_payload(
                state,
                conn_id,
                "ice_candidate",
                &payload.session_id,
                &payload,
                false,
            )
        }
        "ice_gathering_done" => {
            let payload: IceGatheringDonePayload = parse_payload(env)?;
            forward_session_payload(
                state,
                conn_id,
                "ice_gathering_done",
                &payload.session_id,
                &payload,
                false,
            )
        }
        "session_end" => {
            let payload: SessionEndPayload = parse_payload(env)?;
            forward_session_payload(
                state,
                conn_id,
                "session_end",
                &payload.session_id,
                &payload,
                true,
            )
        }
        "turn_refresh" => handle_turn_refresh(state, conn_id, env),
        other => Err(protocol_error(
            error_codes::NOT_IMPLEMENTED,
            format!("message type not implemented: {other}"),
        )),
    }
}

fn handle_host_register(
    state: &AppState,
    conn_id: &str,
    env: &Envelope,
) -> Result<(), ErrorPayload> {
    let payload: HostRegisterPayload = parse_payload(env)?;
    if payload.device_id.trim().is_empty() {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "device_id must not be empty",
        ));
    }
    if payload.name.trim().is_empty() {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "name must not be empty",
        ));
    }
    if payload.one_time_password_hash.len() != 64
        || !payload
            .one_time_password_hash
            .chars()
            .all(|c| c.is_ascii_hexdigit())
    {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "one_time_password_hash must be 64 hex characters",
        ));
    }
    if let Some(permanent) = &payload.permanent_code_hash {
        if permanent.len() != 64 || !permanent.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(protocol_error(
                error_codes::BAD_REQUEST,
                "permanent_code_hash must be 64 hex characters",
            ));
        }
    }

    let mut st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    let conn = get_conn(&st, conn_id)?;
    if conn.role != Role::Host {
        return Err(protocol_error(
            error_codes::UNAUTHORIZED,
            "only host role can register a device",
        ));
    }
    if let Some(existing) = st.devices.get(&payload.device_id) {
        if existing.conn_id != conn_id {
            return Err(protocol_error(
                error_codes::BAD_REQUEST,
                "device_id already registered by another connection",
            ));
        }
    }

    let expires_at = now_ms().saturating_add(state.host_password_ttl_secs.saturating_mul(1000));
    st.devices.insert(
        payload.device_id.clone(),
        DeviceEntry {
            conn_id: conn_id.to_string(),
            name: payload.name.clone(),
            platform: conn.platform,
            pubkey: conn.pubkey.clone(),
            temporary_code_hash: Some(payload.one_time_password_hash.to_ascii_lowercase()),
            temporary_code_expires_at: expires_at,
            temporary_code_consumed: false,
            permanent_code_hash: payload
                .permanent_code_hash
                .as_ref()
                .map(|hash| hash.to_ascii_lowercase()),
            allow_unattended: payload.allow_unattended,
        },
    );
    if let Some(ctx) = st.conns.get_mut(conn_id) {
        ctx.device_id = Some(payload.device_id.clone());
        ctx.name = payload.name.clone();
    }
    let tx = conn.tx;
    send_typed(
        &tx,
        "host_registered",
        &HostRegisteredPayload {
            device_id: payload.device_id,
            expires_at,
        },
    );
    Ok(())
}

fn handle_connect_request(
    state: &AppState,
    conn_id: &str,
    env: &Envelope,
) -> Result<(), ErrorPayload> {
    let payload: ConnectRequestPayload = parse_payload(env)?;
    let requested_target = payload.target_device_id.trim().to_string();
    if payload.password.is_empty() {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "password must not be empty",
        ));
    }
    if payload.controller.pubkey.trim().is_empty() {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "controller.pubkey must not be empty",
        ));
    }

    let mut st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    let conn = get_conn(&st, conn_id)?;
    if conn.role != Role::Controller {
        return Err(protocol_error(
            error_codes::UNAUTHORIZED,
            "only controller role can connect",
        ));
    }
    let controller_tx = conn.tx.clone();
    let now = now_ms();

    if conn.password_blocked_until_ms > now {
        send_typed(
            &controller_tx,
            "connect_failed",
            &ConnectFailedPayload {
                reason: "rate_limited".to_string(),
            },
        );
        return Ok(());
    }

    // IP + 连接码模式：主控不填写设备码时，目标 IP 对应的单主机网关会自动解析在线主机。
    let target_device_id = if requested_target.is_empty() {
        let online: Vec<String> = st
            .devices
            .iter()
            .filter(|(_, device)| {
                st.conns
                    .get(&device.conn_id)
                    .is_some_and(|c| c.role == Role::Host && !c.tx.is_closed())
            })
            .map(|(id, _)| id.clone())
            .collect();
        match online.len() {
            1 => online[0].clone(),
            0 => {
                send_typed(
                    &controller_tx,
                    "connect_failed",
                    &ConnectFailedPayload {
                        reason: "peer_offline".to_string(),
                    },
                );
                return Ok(());
            }
            _ => {
                send_typed(
                    &controller_tx,
                    "connect_failed",
                    &ConnectFailedPayload {
                        reason: "device_id_required".to_string(),
                    },
                );
                return Ok(());
            }
        }
    } else {
        requested_target
    };

    let Some(device) = st.devices.get(&target_device_id).cloned() else {
        send_typed(
            &controller_tx,
            "connect_failed",
            &ConnectFailedPayload {
                reason: "peer_offline".to_string(),
            },
        );
        return Ok(());
    };

    let host_conn = st.conns.get(&device.conn_id).cloned();
    let Some(host_conn) = host_conn.filter(|c| c.role == Role::Host && !c.tx.is_closed()) else {
        st.devices.remove(&target_device_id);
        send_typed(
            &controller_tx,
            "connect_failed",
            &ConnectFailedPayload {
                reason: "peer_offline".to_string(),
            },
        );
        return Ok(());
    };

    let permanent_ok = device
        .permanent_code_hash
        .as_deref()
        .is_some_and(|hash| verify_one_time_password(&target_device_id, &payload.password, hash));
    let legacy_host = device.permanent_code_hash.is_none();
    let mut uses_temporary_code = false;
    let password_ok = if permanent_ok {
        true
    } else {
        let temporary_matches = device.temporary_code_hash.as_deref().is_some_and(|hash| {
            verify_one_time_password(&target_device_id, &payload.password, hash)
        });
        if temporary_matches {
            if !legacy_host && device.temporary_code_consumed {
                send_typed(
                    &controller_tx,
                    "connect_failed",
                    &ConnectFailedPayload {
                        reason: "temporary_code_expired".to_string(),
                    },
                );
                return Ok(());
            }
            if now > device.temporary_code_expires_at {
                send_typed(
                    &controller_tx,
                    "connect_failed",
                    &ConnectFailedPayload {
                        reason: "password_expired".to_string(),
                    },
                );
                return Ok(());
            }
            uses_temporary_code = !legacy_host;
            true
        } else {
            false
        }
    };
    if !password_ok {
        let failure_key = target_device_id.clone();
        let global_blocked_until = st
            .password_failures
            .get(&failure_key)
            .map(|entry| entry.blocked_until_ms)
            .unwrap_or(0);
        if global_blocked_until > now {
            // 跨连接退避窗口内：错误密码直接返回 rate_limited，不再提供新的猜测次数。
            if let Some(ctx) = st.conns.get_mut(conn_id) {
                ctx.password_blocked_until_ms =
                    ctx.password_blocked_until_ms.max(global_blocked_until);
            }
            send_typed(
                &controller_tx,
                "connect_failed",
                &ConnectFailedPayload {
                    reason: "rate_limited".to_string(),
                },
            );
            return Ok(());
        }
        prune_password_failures(&mut st, now);
        let delay = {
            let entry = st.password_failures.entry(failure_key).or_default();
            entry.attempts = entry.attempts.saturating_add(1);
            entry.last_failure_ms = now;
            if entry.attempts >= 5 {
                let extra = entry.attempts.saturating_sub(5).min(4);
                let delay = 30_000u64.saturating_mul(1u64 << extra).min(300_000);
                entry.blocked_until_ms = now.saturating_add(delay);
                delay
            } else {
                0
            }
        };
        if let Some(ctx) = st.conns.get_mut(conn_id) {
            ctx.failed_password_attempts = ctx.failed_password_attempts.saturating_add(1);
            if delay > 0 {
                ctx.password_blocked_until_ms = now.saturating_add(delay);
            }
        }
        send_typed(
            &controller_tx,
            "connect_failed",
            &ConnectFailedPayload {
                reason: "bad_password".to_string(),
            },
        );
        return Ok(());
    }

    // 正确密码可恢复：清除当前连接与该设备的跨连接失败计数（避免合法用户被他人错误尝试长期锁住）。
    if let Some(ctx) = st.conns.get_mut(conn_id) {
        ctx.failed_password_attempts = 0;
        ctx.password_blocked_until_ms = 0;
    }
    st.password_failures.remove(&target_device_id);

    let session_id = Uuid::new_v4().to_string();
    let session = SessionEntry {
        session_id: session_id.clone(),
        device_id: target_device_id.clone(),
        host_conn: device.conn_id.clone(),
        controller_conn: conn_id.to_string(),
        host: PeerInfo {
            name: device.name.clone(),
            platform: device.platform,
            pubkey: device.pubkey.clone(),
        },
        started: false,
        uses_temporary_code,
    };
    st.sessions.insert(session_id.clone(), session);

    let incoming = IncomingConnectionPayload {
        session_id: session_id.clone(),
        controller: payload.controller,
        password_ok: true,
    };
    if !send_typed(&host_conn.tx, "incoming_connection", &incoming) {
        st.sessions.remove(&session_id);
        send_typed(
            &controller_tx,
            "connect_failed",
            &ConnectFailedPayload {
                reason: "peer_offline".to_string(),
            },
        );
    }
    Ok(())
}

fn handle_connection_accepted(
    state: &AppState,
    conn_id: &str,
    env: &Envelope,
) -> Result<(), ErrorPayload> {
    let payload: ConnectionAcceptedPayload = parse_payload(env)?;
    let mut st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    let conn = get_conn(&st, conn_id)?;
    let Some(session) = st.sessions.get(&payload.session_id).cloned() else {
        return Err(protocol_error(error_codes::BAD_REQUEST, "unknown session"));
    };
    if session.host_conn != conn_id {
        return Err(protocol_error(
            error_codes::UNAUTHORIZED,
            "only the host can accept this session",
        ));
    }
    if session.started {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "session already started",
        ));
    }
    let Some(controller) = st.conns.get(&session.controller_conn).cloned() else {
        st.sessions.remove(&payload.session_id);
        return Err(protocol_error(
            error_codes::PEER_OFFLINE,
            "controller disconnected",
        ));
    };

    let ice_servers = ice_servers_for_session(state, &session.session_id);
    let host_started = SessionStartedPayload {
        session_id: session.session_id.clone(),
        peer: PeerInfo {
            name: controller.name.clone(),
            platform: controller.platform,
            pubkey: controller.pubkey.clone(),
        },
        ice_servers: ice_servers.clone(),
    };
    let controller_started = SessionStartedPayload {
        session_id: session.session_id.clone(),
        peer: session.host.clone(),
        ice_servers,
    };

    let host_ok = send_typed(&conn.tx, "session_started", &host_started);
    let controller_ok = send_typed(&controller.tx, "session_started", &controller_started);
    if !host_ok || !controller_ok {
        st.sessions.remove(&payload.session_id);
        return Err(protocol_error(
            error_codes::PEER_OFFLINE,
            "peer disconnected",
        ));
    }
    if let Some(entry) = st.sessions.get_mut(&payload.session_id) {
        entry.started = true;
    }
    info!(session_id = %payload.session_id, allow_clipboard = payload.allow_clipboard, allow_file = payload.allow_file, "session started");
    Ok(())
}

fn handle_connection_rejected(
    state: &AppState,
    conn_id: &str,
    env: &Envelope,
) -> Result<(), ErrorPayload> {
    let payload: ConnectionRejectedPayload = parse_payload(env)?;
    let mut st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    let _conn = get_conn(&st, conn_id)?;
    let Some(session) = st.sessions.get(&payload.session_id).cloned() else {
        return Err(protocol_error(error_codes::BAD_REQUEST, "unknown session"));
    };
    if session.host_conn != conn_id {
        return Err(protocol_error(
            error_codes::UNAUTHORIZED,
            "only the host can reject this session",
        ));
    }
    st.sessions.remove(&payload.session_id);
    if let Some(controller) = st.conns.get(&session.controller_conn) {
        send_typed(
            &controller.tx,
            "connect_failed",
            &ConnectFailedPayload {
                reason: payload.reason,
            },
        );
    }
    Ok(())
}

fn forward_session_payload<T: Serialize>(
    state: &AppState,
    conn_id: &str,
    msg_type: &str,
    session_id: &str,
    payload: &T,
    remove_session: bool,
) -> Result<(), ErrorPayload> {
    let mut st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    let _conn = get_conn(&st, conn_id)?;
    let Some(session) = st.sessions.get(session_id).cloned() else {
        return Err(protocol_error(error_codes::BAD_REQUEST, "unknown session"));
    };
    if !session.started {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "session not started",
        ));
    }
    if session.host_conn != conn_id && session.controller_conn != conn_id {
        return Err(protocol_error(
            error_codes::UNAUTHORIZED,
            "not a participant of this session",
        ));
    }

    let peer_conn_id = if session.host_conn == conn_id {
        &session.controller_conn
    } else {
        &session.host_conn
    };
    let Some(peer) = st.conns.get(peer_conn_id).cloned() else {
        retire_session(&mut st, session_id);
        return Err(protocol_error(error_codes::PEER_OFFLINE, "peer is offline"));
    };
    if !send_typed(&peer.tx, msg_type, payload) {
        retire_session(&mut st, session_id);
        return Err(protocol_error(
            error_codes::PEER_OFFLINE,
            "peer connection is closed",
        ));
    }
    if remove_session {
        retire_session(&mut st, session_id);
    }
    Ok(())
}

fn get_conn(st: &ServerState, conn_id: &str) -> Result<ConnCtx, ErrorPayload> {
    st.conns.get(conn_id).cloned().ok_or_else(|| {
        protocol_error(
            error_codes::UNAUTHORIZED,
            "hello required before other messages",
        )
    })
}

fn parse_payload<T: DeserializeOwned>(env: &Envelope) -> Result<T, ErrorPayload> {
    env.payload_as::<T>().map_err(|err| {
        protocol_error(
            error_codes::BAD_REQUEST,
            format!("invalid {} payload: {err}", env.msg_type),
        )
    })
}

fn protocol_error(code: &str, message: impl Into<String>) -> ErrorPayload {
    ErrorPayload {
        code: code.to_string(),
        message: message.into(),
        ref_id: None,
    }
}

fn handle_turn_refresh(
    state: &AppState,
    conn_id: &str,
    env: &Envelope,
) -> Result<(), ErrorPayload> {
    let payload: TurnRefreshPayload = parse_payload(env)?;
    let st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    let conn = get_conn(&st, conn_id)?;
    let Some(session) = st.sessions.get(&payload.session_id) else {
        return Err(protocol_error(error_codes::BAD_REQUEST, "unknown session"));
    };
    if session.host_conn != conn_id && session.controller_conn != conn_id {
        return Err(protocol_error(
            error_codes::UNAUTHORIZED,
            "not a participant of this session",
        ));
    }
    if !session.started {
        return Err(protocol_error(
            error_codes::BAD_REQUEST,
            "session not started",
        ));
    }
    let Some(turn) = &state.turn else {
        return Err(protocol_error(
            error_codes::NOT_IMPLEMENTED,
            "TURN is not configured on this signaling server",
        ));
    };
    let Some(credentials) = turn.credentials(&payload.session_id, now_ms() / 1000) else {
        return Err(protocol_error(
            error_codes::INTERNAL,
            "failed to generate TURN credentials",
        ));
    };
    send_typed(&conn.tx, "turn_credentials", &credentials);
    Ok(())
}

fn ice_servers_for_session(state: &AppState, session_id: &str) -> Vec<IceServer> {
    let mut servers = state.stun_servers();
    if let Some(turn) = &state.turn {
        if let Some(server) = turn.ice_server(session_id, now_ms() / 1000) {
            servers.push(server);
        }
    }
    servers
}

impl AppState {
    fn stun_servers(&self) -> Vec<IceServer> {
        let urls = match &self.stun_urls {
            Some(urls) => urls.clone(),
            None => {
                let raw = std::env::var("SIGNAL_STUN_URLS")
                    .unwrap_or_else(|_| "stun:stun.cloudflare.com:3478".to_string());
                let mut parsed: Vec<String> = raw
                    .split(',')
                    .map(|item| item.trim().to_string())
                    .filter(|item| !item.is_empty())
                    .collect();
                if parsed.is_empty() {
                    parsed.push("stun:stun.cloudflare.com:3478".to_string());
                }
                parsed
            }
        };
        if urls.is_empty() {
            return Vec::new();
        }
        vec![IceServer {
            urls,
            username: None,
            credential: None,
        }]
    }
}

fn send_typed<T: Serialize>(
    tx: &mpsc::UnboundedSender<Message>,
    msg_type: &str,
    payload: &T,
) -> bool {
    match envelope_message(msg_type, payload) {
        Some(message) => tx.send(message).is_ok(),
        None => false,
    }
}

fn envelope_message<T: Serialize>(msg_type: &str, payload: &T) -> Option<Message> {
    let env = Envelope::new(msg_type, Uuid::new_v4().to_string(), now_ms(), payload).ok()?;
    serde_json::to_string(&env)
        .ok()
        .map(|text| Message::Text(text.into()))
}

fn error_message(code: &str, message: &str, ref_id: Option<String>) -> Message {
    let payload = ErrorPayload {
        code: code.to_string(),
        message: message.to_string(),
        ref_id,
    };
    envelope_message("error", &payload).unwrap_or_else(|| {
        Message::Text(
            format!(
                r#"{{"v":"{}","type":"error","id":"0","ts":{},"payload":{{"code":"internal","message":"failed to encode error"}}}}"#,
                PROTOCOL_VERSION,
                now_ms()
            )
            .into(),
        )
    })
}

/// 启动服务（监听地址由 `SIGNAL_BIND` 指定，默认 `127.0.0.1:8080`）。
pub async fn serve(state: AppState) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let bind = std::env::var("SIGNAL_BIND").unwrap_or_else(|_| "127.0.0.1:8080".to_string());
    let listener = TcpListener::bind(&bind).await?;
    let addr = listener.local_addr()?;
    info!(%addr, protocol = PROTOCOL_VERSION, "mz-signaling listening (ws path: /ws)");

    axum::serve(listener, app(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                let _ = signal.recv().await;
            }
            Err(err) => {
                warn!(%err, "failed to install SIGTERM handler");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    info!("shutting down");
}
