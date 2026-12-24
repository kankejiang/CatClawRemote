//! T1.2/T1.3 端到端测试：设备注册、一次性密码校验、会话接受/拒绝、SDP/ICE 转发与断线清理。

use futures_util::{SinkExt, StreamExt};
use mz_core::{
    error_codes, hash_one_time_password, ConnectFailedPayload, ConnectRequestPayload,
    ConnectionAcceptedPayload, ConnectionRejectedPayload, ControllerInfo, Envelope, ErrorPayload,
    HelloAckPayload, HelloPayload, HostRegisterPayload, HostRegisteredPayload, IceCandidatePayload,
    IceGatheringDonePayload, IncomingConnectionPayload, Platform, Role, SdpPayload,
    SessionEndPayload, SessionStartedPayload, TurnCredentialsPayload, TurnRefreshPayload,
};
use mz_signaling::{app, now_ms, turn::TurnConfig, AppState};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn next_envelope(ws: &mut Ws) -> Envelope {
    let message = ws.next().await.expect("stream ended").expect("ws error");
    match message {
        tokio_tungstenite::tungstenite::Message::Text(text) => {
            Envelope::parse(text.as_str()).expect("invalid server envelope")
        }
        other => panic!("unexpected message: {other:?}"),
    }
}

async fn send_envelope<T: serde::Serialize>(ws: &mut Ws, msg_type: &str, id: &str, payload: &T) {
    let env = Envelope::new(msg_type, id, now_ms(), payload).unwrap();
    ws.send(tokio_tungstenite::tungstenite::Message::text(
        serde_json::to_string(&env).unwrap(),
    ))
    .await
    .unwrap();
}

async fn connect(addr: std::net::SocketAddr) -> Ws {
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect failed");
    ws
}

async fn hello(ws: &mut Ws, role: Role, name: &str, platform: Platform, pubkey: &str) {
    let payload = HelloPayload {
        role,
        device_id: None,
        name: name.to_string(),
        platform,
        pubkey: pubkey.to_string(),
        capabilities: vec!["h264".to_string()],
        mode: None,
    };
    send_envelope(ws, "hello", "hello-1", &payload).await;
    let ack_env = next_envelope(ws).await;
    assert_eq!(ack_env.msg_type, "hello_ack");
    let _: HelloAckPayload = ack_env.payload_as().unwrap();
}

fn controller_info() -> ControllerInfo {
    ControllerInfo {
        name: "测试手机".to_string(),
        platform: Platform::Android,
        pubkey: "CTRL_PUB".to_string(),
        device_id: Some("CTRL-DEVICE".to_string()),
    }
}

#[tokio::test]
async fn host_register_connect_forward_and_cleanup() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::with_password_ttl(60));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let device_id = "MZ-123456";
    let password = "123456";
    let password_hash = hash_one_time_password(device_id, password);

    // 被控端：Windows，注册设备与一次性密码哈希。
    let mut host = connect(addr).await;
    hello(
        &mut host,
        Role::Host,
        "办公室电脑",
        Platform::Windows,
        "HOST_PUB",
    )
    .await;
    send_envelope(
        &mut host,
        "host_register",
        "h1",
        &HostRegisterPayload {
            device_id: device_id.to_string(),
            name: "办公室电脑".to_string(),
            one_time_password_hash: password_hash.clone(),
            permanent_code_hash: None,
            allow_unattended: false,
        },
    )
    .await;
    let env = next_envelope(&mut host).await;
    assert_eq!(env.msg_type, "host_registered");
    let registered: HostRegisteredPayload = env.payload_as().unwrap();
    assert_eq!(registered.device_id, device_id);
    assert!(registered.expires_at > now_ms());

    // 主控端：Android。
    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;

    // 主控端不能注册设备。
    send_envelope(
        &mut controller,
        "host_register",
        "c0",
        &HostRegisterPayload {
            device_id: "OTHER".to_string(),
            name: "x".to_string(),
            one_time_password_hash: password_hash.clone(),
            permanent_code_hash: None,
            allow_unattended: false,
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "error");
    let err: ErrorPayload = env.payload_as().unwrap();
    assert_eq!(err.code, error_codes::UNAUTHORIZED);

    // 密码错误 → connect_failed bad_password。
    send_envelope(
        &mut controller,
        "connect_request",
        "c1",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: "wrong".to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "connect_failed");
    let failed: ConnectFailedPayload = env.payload_as().unwrap();
    assert_eq!(failed.reason, "bad_password");

    // 密码正确 → 被控端收到 incoming_connection。
    send_envelope(
        &mut controller,
        "connect_request",
        "c2",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: password.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut host).await;
    assert_eq!(env.msg_type, "incoming_connection");
    let incoming: IncomingConnectionPayload = env.payload_as().unwrap();
    assert!(incoming.password_ok);
    assert_eq!(incoming.controller.name, "测试手机");
    let session_id = incoming.session_id.clone();

    // 被控端接受 → 双方收到 session_started 与 ICE 服务器。
    send_envelope(
        &mut host,
        "connection_accepted",
        "h2",
        &ConnectionAcceptedPayload {
            session_id: session_id.clone(),
            allow_clipboard: true,
            allow_file: false,
        },
    )
    .await;

    let host_env = next_envelope(&mut host).await;
    assert_eq!(host_env.msg_type, "session_started");
    let host_started: SessionStartedPayload = host_env.payload_as().unwrap();
    assert_eq!(host_started.session_id, session_id);
    assert_eq!(host_started.peer.name, "测试手机");
    assert_eq!(host_started.peer.platform, Platform::Android);
    assert!(!host_started.ice_servers.is_empty());
    assert!(!host_started.ice_servers[0].urls.is_empty());

    let ctrl_env = next_envelope(&mut controller).await;
    assert_eq!(ctrl_env.msg_type, "session_started");
    let ctrl_started: SessionStartedPayload = ctrl_env.payload_as().unwrap();
    assert_eq!(ctrl_started.session_id, session_id);
    assert_eq!(ctrl_started.peer.name, "办公室电脑");
    assert_eq!(ctrl_started.peer.platform, Platform::Windows);

    // offer 主控 → 被控。
    let offer = SdpPayload {
        session_id: session_id.clone(),
        sdp: "v=0 offer".to_string(),
        fingerprint_sig: "sig-offer".to_string(),
    };
    send_envelope(&mut controller, "offer", "c3", &offer).await;
    let env = next_envelope(&mut host).await;
    assert_eq!(env.msg_type, "offer");
    assert_eq!(env.payload_as::<SdpPayload>().unwrap(), offer);

    // answer 被控 → 主控。
    let answer = SdpPayload {
        session_id: session_id.clone(),
        sdp: "v=0 answer".to_string(),
        fingerprint_sig: "sig-answer".to_string(),
    };
    send_envelope(&mut host, "answer", "h3", &answer).await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "answer");
    assert_eq!(env.payload_as::<SdpPayload>().unwrap(), answer);

    // ICE candidate 主控 → 被控，ice_gathering_done 被控 → 主控。
    let candidate = IceCandidatePayload {
        session_id: session_id.clone(),
        candidate: "candidate:1 1 udp 2122260223 192.0.2.1 54400 typ host".to_string(),
        mid: Some("0".to_string()),
        index: Some(0),
    };
    send_envelope(&mut controller, "ice_candidate", "c4", &candidate).await;
    let env = next_envelope(&mut host).await;
    assert_eq!(env.msg_type, "ice_candidate");
    assert_eq!(env.payload_as::<IceCandidatePayload>().unwrap(), candidate);

    send_envelope(
        &mut host,
        "ice_gathering_done",
        "h4",
        &IceGatheringDonePayload {
            session_id: session_id.clone(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "ice_gathering_done");

    // 主控结束会话 → 被控收到 session_end；会话被移除。
    send_envelope(
        &mut controller,
        "session_end",
        "c5",
        &SessionEndPayload {
            session_id: session_id.clone(),
            reason: "user_closed".to_string(),
        },
    )
    .await;
    let env = next_envelope(&mut host).await;
    assert_eq!(env.msg_type, "session_end");
    let ended: SessionEndPayload = env.payload_as().unwrap();
    assert_eq!(ended.session_id, session_id);
    assert_eq!(ended.reason, "user_closed");

    send_envelope(&mut controller, "offer", "c6", &offer).await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "error");
    let err: ErrorPayload = env.payload_as().unwrap();
    assert_eq!(err.code, error_codes::BAD_REQUEST);

    // 被控端拒绝连接 → 主控收到 connect_failed。
    send_envelope(
        &mut controller,
        "connect_request",
        "c7",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: password.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut host).await;
    assert_eq!(env.msg_type, "incoming_connection");
    let incoming: IncomingConnectionPayload = env.payload_as().unwrap();
    send_envelope(
        &mut host,
        "connection_rejected",
        "h5",
        &ConnectionRejectedPayload {
            session_id: incoming.session_id,
            reason: "user_rejected".to_string(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "connect_failed");
    assert_eq!(
        env.payload_as::<ConnectFailedPayload>().unwrap().reason,
        "user_rejected"
    );

    // 新建会话后断开被控端连接 → 主控收到 session_end(peer_disconnected)。
    send_envelope(
        &mut controller,
        "connect_request",
        "c8",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: password.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut host).await;
    let incoming: IncomingConnectionPayload = env.payload_as().unwrap();
    send_envelope(
        &mut host,
        "connection_accepted",
        "h6",
        &ConnectionAcceptedPayload {
            session_id: incoming.session_id.clone(),
            allow_clipboard: true,
            allow_file: true,
        },
    )
    .await;
    let _ = next_envelope(&mut host).await;
    let ctrl_started: SessionStartedPayload =
        next_envelope(&mut controller).await.payload_as().unwrap();
    assert_eq!(ctrl_started.session_id, incoming.session_id);

    host.close(None).await.unwrap();
    drop(host);
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "session_end");
    let ended: SessionEndPayload = env.payload_as().unwrap();
    assert_eq!(ended.session_id, incoming.session_id);
    assert_eq!(ended.reason, "peer_disconnected");

    // 被控端已离线，再次连接失败。
    send_envelope(
        &mut controller,
        "connect_request",
        "c9",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: password.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "connect_failed");
    assert_eq!(
        env.payload_as::<ConnectFailedPayload>().unwrap().reason,
        "peer_offline"
    );

    server.abort();
}

#[tokio::test]
async fn expired_password_is_rejected() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::with_password_ttl(1));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let device_id = "MZ-TTL";
    let mut host = connect(addr).await;
    hello(
        &mut host,
        Role::Host,
        "办公室电脑",
        Platform::Windows,
        "HOST_PUB",
    )
    .await;
    send_envelope(
        &mut host,
        "host_register",
        "h1",
        &HostRegisterPayload {
            device_id: device_id.to_string(),
            name: "办公室电脑".to_string(),
            one_time_password_hash: hash_one_time_password(device_id, "123456"),
            permanent_code_hash: None,
            allow_unattended: false,
        },
    )
    .await;
    let env = next_envelope(&mut host).await;
    assert_eq!(env.msg_type, "host_registered");

    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;

    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;
    send_envelope(
        &mut controller,
        "connect_request",
        "c1",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: "123456".to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "connect_failed");
    assert_eq!(
        env.payload_as::<ConnectFailedPayload>().unwrap().reason,
        "password_expired"
    );

    server.abort();
}

#[tokio::test]
async fn turn_credentials_are_included_and_refreshable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let turn = TurnConfig {
        urls: vec![
            "turn:turn.example.com:3478?transport=udp".to_string(),
            "turns:turn.example.com:5349?transport=tcp".to_string(),
        ],
        shared_secret: Some("test-secret".to_string()),
        static_username: None,
        static_credential: None,
        ttl_secs: 600,
    };
    let router = app(AppState::with_password_ttl(60).with_turn(Some(turn.clone())));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let device_id = "MZ-TURN";
    let password = "123456";
    let mut host = connect(addr).await;
    hello(
        &mut host,
        Role::Host,
        "办公室电脑",
        Platform::Windows,
        "HOST_PUB",
    )
    .await;
    send_envelope(
        &mut host,
        "host_register",
        "h1",
        &HostRegisterPayload {
            device_id: device_id.to_string(),
            name: "办公室电脑".to_string(),
            one_time_password_hash: hash_one_time_password(device_id, password),
            permanent_code_hash: None,
            allow_unattended: false,
        },
    )
    .await;
    assert_eq!(next_envelope(&mut host).await.msg_type, "host_registered");

    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;
    send_envelope(
        &mut controller,
        "connect_request",
        "c1",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: password.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let incoming: IncomingConnectionPayload = next_envelope(&mut host).await.payload_as().unwrap();
    send_envelope(
        &mut host,
        "connection_accepted",
        "h2",
        &ConnectionAcceptedPayload {
            session_id: incoming.session_id.clone(),
            allow_clipboard: true,
            allow_file: false,
        },
    )
    .await;
    let host_started: SessionStartedPayload = next_envelope(&mut host).await.payload_as().unwrap();
    assert_eq!(host_started.ice_servers.len(), 2);
    let turn_server = host_started
        .ice_servers
        .iter()
        .find(|server| server.username.is_some())
        .expect("TURN ice server should be present");
    assert_eq!(turn_server.urls.len(), 2);
    assert!(turn_server
        .username
        .as_deref()
        .unwrap()
        .ends_with(&format!(":{}", incoming.session_id)));
    assert!(turn_server.credential.is_some());
    let ctrl_started: SessionStartedPayload =
        next_envelope(&mut controller).await.payload_as().unwrap();
    assert_eq!(ctrl_started.ice_servers.len(), 2);

    // 会话中刷新 TURN 凭证。
    send_envelope(
        &mut controller,
        "turn_refresh",
        "c2",
        &TurnRefreshPayload {
            session_id: incoming.session_id.clone(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "turn_credentials");
    let credentials: TurnCredentialsPayload = env.payload_as().unwrap();
    assert_eq!(credentials.urls, turn.urls);
    assert_eq!(credentials.ttl_sec, 600);
    assert!(credentials
        .username
        .ends_with(&format!(":{}", incoming.session_id)));
    assert_eq!(
        credentials.credential,
        mz_signaling::turn::coturn_rest_credential("test-secret", &credentials.username).unwrap()
    );

    server.abort();
}

#[tokio::test]
async fn rate_limit_returns_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::with_password_ttl(60).with_rate_limit(3));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;
    for index in 0..3 {
        send_envelope(
            &mut controller,
            "connect_request",
            &format!("r{index}"),
            &ConnectRequestPayload {
                target_device_id: "MISSING".to_string(),
                password: "123456".to_string(),
                controller: controller_info(),
            },
        )
        .await;
        let env = next_envelope(&mut controller).await;
        assert_eq!(env.msg_type, "connect_failed");
        assert_eq!(
            env.payload_as::<ConnectFailedPayload>().unwrap().reason,
            "peer_offline"
        );
    }

    send_envelope(
        &mut controller,
        "connect_request",
        "r-limit",
        &ConnectRequestPayload {
            target_device_id: "MISSING".to_string(),
            password: "123456".to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "error");
    let err: ErrorPayload = env.payload_as().unwrap();
    assert_eq!(err.code, error_codes::RATE_LIMITED);
    assert_eq!(err.ref_id.as_deref(), Some("r-limit"));

    server.abort();
}

#[tokio::test]
async fn repeated_bad_passwords_trigger_backoff() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::with_password_ttl(60));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let device_id = "MZ-BACKOFF";
    let password = "123456";
    let mut host = connect(addr).await;
    hello(
        &mut host,
        Role::Host,
        "办公室电脑",
        Platform::Windows,
        "HOST_PUB",
    )
    .await;
    send_envelope(
        &mut host,
        "host_register",
        "h1",
        &HostRegisterPayload {
            device_id: device_id.to_string(),
            name: "办公室电脑".to_string(),
            one_time_password_hash: hash_one_time_password(device_id, password),
            permanent_code_hash: None,
            allow_unattended: false,
        },
    )
    .await;
    assert_eq!(next_envelope(&mut host).await.msg_type, "host_registered");

    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;
    for index in 0..5 {
        send_envelope(
            &mut controller,
            "connect_request",
            &format!("bad{index}"),
            &ConnectRequestPayload {
                target_device_id: device_id.to_string(),
                password: "wrong".to_string(),
                controller: controller_info(),
            },
        )
        .await;
        let env = next_envelope(&mut controller).await;
        assert_eq!(env.msg_type, "connect_failed");
        assert_eq!(
            env.payload_as::<ConnectFailedPayload>().unwrap().reason,
            "bad_password"
        );
    }

    // 第 6 次即使密码正确，也在退避窗口内被拒绝。
    send_envelope(
        &mut controller,
        "connect_request",
        "good-after-backoff",
        &ConnectRequestPayload {
            target_device_id: device_id.to_string(),
            password: password.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let env = next_envelope(&mut controller).await;
    assert_eq!(env.msg_type, "connect_failed");
    assert_eq!(
        env.payload_as::<ConnectFailedPayload>().unwrap().reason,
        "rate_limited"
    );

    server.abort();
}

#[tokio::test]
async fn temporary_code_is_single_use_after_session_end_and_permanent_code_keeps_working() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::with_password_ttl(60));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let device_id = "MZ-CODE-1";
    let temporary_code = "123456";
    let permanent_code = "654321";
    let mut host = connect(addr).await;
    hello(
        &mut host,
        Role::Host,
        "办公室电脑",
        Platform::Windows,
        "HOST_PUB_CODE",
    )
    .await;
    send_envelope(
        &mut host,
        "host_register",
        "h1",
        &HostRegisterPayload {
            device_id: device_id.to_string(),
            name: "办公室电脑".to_string(),
            one_time_password_hash: hash_one_time_password(device_id, temporary_code),
            permanent_code_hash: Some(hash_one_time_password(device_id, permanent_code)),
            allow_unattended: true,
        },
    )
    .await;
    assert_eq!(next_envelope(&mut host).await.msg_type, "host_registered");

    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;

    // 只填 IP（目标设备码留空）+ 临时连接码：单主机网关自动解析目标。
    send_envelope(
        &mut controller,
        "connect_request",
        "c-temp-1",
        &ConnectRequestPayload {
            target_device_id: String::new(),
            password: temporary_code.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let incoming: IncomingConnectionPayload = next_envelope(&mut host).await.payload_as().unwrap();
    send_envelope(
        &mut host,
        "connection_accepted",
        "h2",
        &ConnectionAcceptedPayload {
            session_id: incoming.session_id.clone(),
            allow_clipboard: true,
            allow_file: false,
        },
    )
    .await;
    let host_started: SessionStartedPayload = next_envelope(&mut host).await.payload_as().unwrap();
    let controller_started: SessionStartedPayload =
        next_envelope(&mut controller).await.payload_as().unwrap();
    assert_eq!(host_started.session_id, incoming.session_id);
    assert_eq!(controller_started.session_id, incoming.session_id);

    send_envelope(
        &mut controller,
        "session_end",
        "c-end-1",
        &SessionEndPayload {
            session_id: incoming.session_id.clone(),
            reason: "controller_done".to_string(),
        },
    )
    .await;
    let end: SessionEndPayload = next_envelope(&mut host).await.payload_as().unwrap();
    assert_eq!(end.session_id, incoming.session_id);
    assert_eq!(end.reason, "controller_done");

    // 会话结束后临时连接码立即失效。
    send_envelope(
        &mut controller,
        "connect_request",
        "c-temp-2",
        &ConnectRequestPayload {
            target_device_id: String::new(),
            password: temporary_code.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let failed: ConnectFailedPayload = next_envelope(&mut controller).await.payload_as().unwrap();
    assert_eq!(failed.reason, "temporary_code_expired");

    // 永久连接码仍可继续建立新会话。
    send_envelope(
        &mut controller,
        "connect_request",
        "c-perm-1",
        &ConnectRequestPayload {
            target_device_id: String::new(),
            password: permanent_code.to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let incoming_perm: IncomingConnectionPayload =
        next_envelope(&mut host).await.payload_as().unwrap();
    assert!(incoming_perm.session_id != incoming.session_id);
    assert!(incoming_perm.password_ok);

    server.abort();
}

#[tokio::test]
async fn omitted_device_id_requires_single_online_host() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::with_password_ttl(60));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let mut host_a = connect(addr).await;
    hello(
        &mut host_a,
        Role::Host,
        "主机 A",
        Platform::Windows,
        "HOST_A",
    )
    .await;
    send_envelope(
        &mut host_a,
        "host_register",
        "ha",
        &HostRegisterPayload {
            device_id: "MZ-A".to_string(),
            name: "主机 A".to_string(),
            one_time_password_hash: hash_one_time_password("MZ-A", "111111"),
            permanent_code_hash: Some(hash_one_time_password("MZ-A", "222222")),
            allow_unattended: true,
        },
    )
    .await;
    assert_eq!(next_envelope(&mut host_a).await.msg_type, "host_registered");

    let mut host_b = connect(addr).await;
    hello(
        &mut host_b,
        Role::Host,
        "主机 B",
        Platform::Windows,
        "HOST_B",
    )
    .await;
    send_envelope(
        &mut host_b,
        "host_register",
        "hb",
        &HostRegisterPayload {
            device_id: "MZ-B".to_string(),
            name: "主机 B".to_string(),
            one_time_password_hash: hash_one_time_password("MZ-B", "333333"),
            permanent_code_hash: Some(hash_one_time_password("MZ-B", "444444")),
            allow_unattended: true,
        },
    )
    .await;
    assert_eq!(next_envelope(&mut host_b).await.msg_type, "host_registered");

    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;
    send_envelope(
        &mut controller,
        "connect_request",
        "c-multi",
        &ConnectRequestPayload {
            target_device_id: String::new(),
            password: "222222".to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let failed: ConnectFailedPayload = next_envelope(&mut controller).await.payload_as().unwrap();
    assert_eq!(failed.reason, "device_id_required");

    // 显式指定设备码仍可按旧模式连接。
    send_envelope(
        &mut controller,
        "connect_request",
        "c-explicit",
        &ConnectRequestPayload {
            target_device_id: "MZ-A".to_string(),
            password: "222222".to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let incoming: IncomingConnectionPayload =
        next_envelope(&mut host_a).await.payload_as().unwrap();
    assert!(incoming.password_ok);

    server.abort();
}

#[tokio::test]
async fn permanent_code_survives_temporary_code_ttl_expiry() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::with_password_ttl(1));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let device_id = "MZ-PERM";
    let mut host = connect(addr).await;
    hello(
        &mut host,
        Role::Host,
        "办公室电脑",
        Platform::Windows,
        "HOST_PUB_PERM",
    )
    .await;
    send_envelope(
        &mut host,
        "host_register",
        "h1",
        &HostRegisterPayload {
            device_id: device_id.to_string(),
            name: "办公室电脑".to_string(),
            one_time_password_hash: hash_one_time_password(device_id, "123456"),
            permanent_code_hash: Some(hash_one_time_password(device_id, "654321")),
            allow_unattended: true,
        },
    )
    .await;
    assert_eq!(next_envelope(&mut host).await.msg_type, "host_registered");

    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;

    let mut controller = connect(addr).await;
    hello(
        &mut controller,
        Role::Controller,
        "测试手机",
        Platform::Android,
        "CTRL_PUB",
    )
    .await;
    send_envelope(
        &mut controller,
        "connect_request",
        "c-temp",
        &ConnectRequestPayload {
            target_device_id: String::new(),
            password: "123456".to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let failed: ConnectFailedPayload = next_envelope(&mut controller).await.payload_as().unwrap();
    assert_eq!(failed.reason, "password_expired");

    send_envelope(
        &mut controller,
        "connect_request",
        "c-perm",
        &ConnectRequestPayload {
            target_device_id: String::new(),
            password: "654321".to_string(),
            controller: controller_info(),
        },
    )
    .await;
    let incoming: IncomingConnectionPayload = next_envelope(&mut host).await.payload_as().unwrap();
    assert!(incoming.password_ok);

    server.abort();
}
