//! T1.1 端到端测试：hello → hello_ack、heartbeat → heartbeat_ack、未知消息/非法 JSON 的错误返回。

use futures_util::{SinkExt, StreamExt};
use mz_core::{
    error_codes, Envelope, ErrorPayload, HeartbeatAckPayload, HelloAckPayload, HelloPayload,
    Platform, Role,
};
use mz_signaling::{app, now_ms, AppState};
use serde_json::json;
use tokio::net::TcpListener;

async fn next_envelope(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> Envelope {
    let message = ws.next().await.expect("stream ended").expect("ws error");
    match message {
        tokio_tungstenite::tungstenite::Message::Text(text) => {
            Envelope::parse(text.as_str()).expect("invalid server envelope")
        }
        other => panic!("unexpected message: {other:?}"),
    }
}

#[tokio::test]
async fn hello_heartbeat_and_errors() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::new());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect failed");

    // hello -> hello_ack
    let hello = HelloPayload {
        role: Role::Controller,
        device_id: None,
        name: "测试手机".to_string(),
        platform: Platform::Android,
        pubkey: "TEST_PUBKEY".to_string(),
        capabilities: vec!["h264".to_string()],
        mode: None,
    };
    let envelope = Envelope::new("hello", "c1", now_ms(), &hello).unwrap();
    ws.send(tokio_tungstenite::tungstenite::Message::text(
        serde_json::to_string(&envelope).unwrap(),
    ))
    .await
    .unwrap();
    let ack_env = next_envelope(&mut ws).await;
    assert_eq!(ack_env.msg_type, "hello_ack");
    let ack: HelloAckPayload = ack_env.payload_as().unwrap();
    assert!(!ack.session_id.is_empty());
    assert!(ack.server_time > 0);

    // heartbeat -> heartbeat_ack
    let heartbeat = Envelope::new("heartbeat", "c2", now_ms(), &json!({})).unwrap();
    ws.send(tokio_tungstenite::tungstenite::Message::text(
        serde_json::to_string(&heartbeat).unwrap(),
    ))
    .await
    .unwrap();
    let hb_env = next_envelope(&mut ws).await;
    assert_eq!(hb_env.msg_type, "heartbeat_ack");
    let hb: HeartbeatAckPayload = hb_env.payload_as().unwrap();
    assert!(hb.server_time > 0);

    // 未实现的消息 -> error not_implemented
    let unknown = Envelope::new("future_message", "c3", now_ms(), &json!({"x": 1})).unwrap();
    ws.send(tokio_tungstenite::tungstenite::Message::text(
        serde_json::to_string(&unknown).unwrap(),
    ))
    .await
    .unwrap();
    let err_env = next_envelope(&mut ws).await;
    assert_eq!(err_env.msg_type, "error");
    let err: ErrorPayload = err_env.payload_as().unwrap();
    assert_eq!(err.code, error_codes::NOT_IMPLEMENTED);
    assert_eq!(err.ref_id.as_deref(), Some("c3"));

    // 非法 JSON -> error bad_request
    ws.send(tokio_tungstenite::tungstenite::Message::text("not-json"))
        .await
        .unwrap();
    let err_env = next_envelope(&mut ws).await;
    assert_eq!(err_env.msg_type, "error");
    let err: ErrorPayload = err_env.payload_as().unwrap();
    assert_eq!(err.code, error_codes::BAD_REQUEST);

    // 协议版本不匹配 -> error unsupported_version
    let bad_version = Envelope {
        v: "0.0".to_string(),
        msg_type: "hello".to_string(),
        id: "c4".to_string(),
        ts: 0,
        payload: json!({}),
    };
    ws.send(tokio_tungstenite::tungstenite::Message::text(
        serde_json::to_string(&bad_version).unwrap(),
    ))
    .await
    .unwrap();
    let err_env = next_envelope(&mut ws).await;
    let err: ErrorPayload = err_env.payload_as().unwrap();
    assert_eq!(err.code, error_codes::UNSUPPORTED_VERSION);

    server.abort();
}
