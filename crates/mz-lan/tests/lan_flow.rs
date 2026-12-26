//! 局域网端到端测试：被控端启动本地网关，主控端通过局域网地址连接并完成 WebRTC DataChannel ping/pong。

use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_lan::{connect_lan_with_identity, HostConfig, HostHandle};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

fn test_identity() -> Arc<DeviceIdentity> {
    Arc::new(DeviceIdentity::generate().expect("生成测试设备身份失败"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lan_datachannel_ping_pong() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("mz_lan=debug,mz_signaling=warn")
        .with_test_writer()
        .try_init();

    let device_id = "MZ-LAN-TEST";
    let password = "123456";

    let host = HostHandle::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: device_id.to_string(),
        password: password.to_string(),
        name: "测试主机".to_string(),
        platform: mz_core::Platform::Windows,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动局域网主机失败");
    let lan_url = host.info.lan_ws_url.clone();
    let ws_url = host.info.ws_url.clone();
    println!("host gateway addr: {}", host.info.gateway_addr);
    println!("host loopback url: {ws_url}");
    println!("host LAN url:      {lan_url}");
    assert!(lan_url.starts_with("ws://"));

    let controller = timeout(
        Duration::from_secs(30),
        connect_lan_with_identity(
            &lan_url,
            device_id,
            password,
            "测试主控",
            None,
            Some(test_identity()),
        ),
    )
    .await
    .expect("主控连接超时")
    .expect("主控连接失败");

    let host_report = timeout(Duration::from_secs(10), host.wait())
        .await
        .expect("等待主机结束超时")
        .expect("主机会话失败");

    assert!(controller.data_channel_ok);
    assert!(host_report.data_channel_ok);
    assert_eq!(controller.session_id, host_report.session_id);
    assert_eq!(controller.peer_name, "测试主机");
    assert_eq!(host_report.peer_name, "测试主控");
    assert!(!host_report.ping_nonce.is_empty());
    assert_eq!(controller.sas_code, host_report.sas_code);
    assert_eq!(controller.sas_code.len(), 6);
    assert!(controller.sas_code.chars().all(|c| c.is_ascii_digit()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_runtime_accepts_two_sessions_in_a_row() {
    use mz_core::Platform;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        HostRuntime,
    };

    let host_pairing = PairingStore::in_memory();
    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-LAN-MULTI".to_string(),
        password: "123456".to_string(),
        name: "多会话主机".to_string(),
        platform: Platform::Linux,
        identity: Some(test_identity()),
        pairing: Some(host_pairing.clone()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let lan_ws_url = runtime.info().lan_ws_url;
    let controller_identity = test_identity();
    let controller_pairing = PairingStore::in_memory();
    let host_trusted = Arc::new(std::sync::Mutex::new(Vec::<bool>::new()));

    let host_flags = host_trusted.clone();
    let host_task = tokio::spawn(async move {
        for i in 0..2 {
            let session = timeout(
                Duration::from_secs(10),
                runtime.accept_session(Duration::from_secs(10)),
            )
            .await
            .expect("等待主控连接超时")
            .expect("接受会话失败");
            host_flags.lock().unwrap().push(session.peer_trusted);
            let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
                .await
                .expect("主机 ping/pong 失败");
            assert_eq!(nonce, format!("round-{i}"));
            let session_id = session.session_id.clone();
            session.close().await;
            runtime.end_session(&session_id, "round_done").await;
        }
    });

    for i in 0..2 {
        let session = timeout(
            Duration::from_secs(10),
            connect_session(ControllerConfig {
                ws_url: lan_ws_url.clone(),
                device_id: "MZ-LAN-MULTI".to_string(),
                password: "123456".to_string(),
                controller_name: format!("测试主控-{i}"),
                platform: Platform::Linux,
                tls_fingerprint: None,
                identity: Some(controller_identity.clone()),
                pairing: Some(controller_pairing.clone()),
            }),
        )
        .await
        .expect("主控连接超时")
        .expect("主控连接失败");
        assert_eq!(
            session.peer_trusted,
            i > 0,
            "第 {i} 轮主控端配对状态（首次应为 false，二次应为 true）"
        );
        send_ping_and_wait_pong(
            session.channel.clone(),
            &format!("round-{i}"),
            Duration::from_secs(10),
        )
        .await
        .expect("主控 ping/pong 失败");
        session.close().await;
    }

    timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
    assert_eq!(
        *host_trusted.lock().unwrap(),
        vec![false, true],
        "主机端首次会话为首次配对，二次会话应识别为已配对"
    );
    assert_eq!(host_pairing.len(), 1);
    assert_eq!(controller_pairing.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_receives_terminal_datachannel() {
    use mz_core::Platform;
    use mz_lan::{connect_session, ControllerConfig, HostRuntime};

    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-LAN-TERM".to_string(),
        password: "123456".to_string(),
        name: "终端通道主机".to_string(),
        platform: Platform::Windows,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let lan_ws_url = runtime.info().lan_ws_url;

    let host_task = tokio::spawn(async move {
        let mut session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待主控连接超时")
        .expect("接受会话失败");
        let channel = timeout(
            Duration::from_secs(10),
            session.wait_terminal_channel(Duration::from_secs(10)),
        )
        .await
        .expect("等待 terminal DataChannel 超时")
        .expect("主控端未创建 terminal DataChannel");
        channel.label().await.expect("读取 terminal 标签失败")
    });

    let controller = timeout(
        Duration::from_secs(10),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url,
            device_id: "MZ-LAN-TERM".to_string(),
            password: "123456".to_string(),
            controller_name: "终端通道主控".to_string(),
            platform: Platform::Android,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("主控连接超时")
    .expect("主控连接失败");

    assert_eq!(
        timeout(Duration::from_secs(10), host_task)
            .await
            .expect("等待主机任务超时")
            .expect("主机任务异常"),
        "terminal"
    );
    controller.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn temporary_connection_code_is_single_use_and_ip_only_connect_works() {
    use mz_core::Platform;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        HostRuntime,
    };

    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-LAN-TEMP".to_string(),
        password: "654321".to_string(),
        name: "连接码测试主机".to_string(),
        platform: Platform::Windows,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let info = runtime.info();
    assert_ne!(info.temporary_code, "654321");
    assert_eq!(info.temporary_code.len(), 6);
    assert!(info.temporary_code.chars().all(|c| c.is_ascii_digit()));
    let lan_ws_url = info.lan_ws_url;
    let temporary_code = info.temporary_code;

    let host_task = tokio::spawn(async move {
        for i in 0..2 {
            let session = timeout(
                Duration::from_secs(10),
                runtime.accept_session(Duration::from_secs(10)),
            )
            .await
            .expect("等待主控连接超时")
            .expect("接受会话失败");
            let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
                .await
                .expect("主机 ping/pong 失败");
            assert_eq!(nonce, format!("code-round-{i}"));
            let session_id = session.session_id.clone();
            session.close().await;
            runtime.end_session(&session_id, "round_done").await;
        }
    });

    let controller_identity = test_identity();
    let controller_pairing = PairingStore::in_memory();

    // 第 1 次：只填 IP（device_id 留空）+ 临时连接码。
    let first = timeout(
        Duration::from_secs(10),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url.clone(),
            device_id: String::new(),
            password: temporary_code.clone(),
            controller_name: "IP+连接码主控-1".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(controller_identity.clone()),
            pairing: Some(controller_pairing.clone()),
        }),
    )
    .await
    .expect("主控连接超时")
    .expect("临时连接码首次连接失败");
    send_ping_and_wait_pong(
        first.channel.clone(),
        "code-round-0",
        Duration::from_secs(10),
    )
    .await
    .expect("主控 ping/pong 失败");
    first.close().await;

    // 给主机一点时间完成会话收尾并标记临时连接码失效。
    tokio::time::sleep(Duration::from_millis(150)).await;

    // 第 2 次：同一临时连接码在会话结束后不能再连接。
    let rejected = match timeout(
        Duration::from_secs(10),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url.clone(),
            device_id: String::new(),
            password: temporary_code.clone(),
            controller_name: "IP+连接码主控-2".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(controller_identity.clone()),
            pairing: Some(controller_pairing.clone()),
        }),
    )
    .await
    .expect("等待拒绝结果超时")
    {
        Ok(_) => panic!("临时连接码在会话结束后不应允许再次连接"),
        Err(err) => err.to_string(),
    };
    assert!(
        rejected.contains("temporary_code_expired"),
        "unexpected error: {rejected}"
    );

    // 第 3 次：永久连接码 + 不填设备码仍可建立新会话。
    let permanent = timeout(
        Duration::from_secs(10),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url,
            device_id: String::new(),
            password: "654321".to_string(),
            controller_name: "IP+连接码主控-3".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(controller_identity),
            pairing: Some(controller_pairing),
        }),
    )
    .await
    .expect("主控连接超时")
    .expect("永久连接码连接失败");
    send_ping_and_wait_pong(
        permanent.channel.clone(),
        "code-round-1",
        Duration::from_secs(10),
    )
    .await
    .expect("主控 ping/pong 失败");
    permanent.close().await;

    timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_wss_gateway_registers_with_pinned_certificate() {
    use mz_core::Platform;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        DirectTlsIdentity, HostRuntime,
    };

    let cert_dir = std::env::temp_dir().join(format!("mz-direct-flow-{}", uuid::Uuid::new_v4()));
    let device_id = "MZ-DIRECT-TEST";
    let password = "123456";

    let mut runtime = HostRuntime::start_direct(
        HostConfig {
            bind: "0.0.0.0:0".to_string(),
            device_id: device_id.to_string(),
            password: password.to_string(),
            name: "直连测试主机".to_string(),
            platform: Platform::Linux,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
            require_confirmation: false,
        },
        "127.0.0.1:0",
        &cert_dir,
        &["desktop.example.test".to_string()],
    )
    .await
    .expect("启动直连 WSS HostRuntime 失败");
    let info = runtime.info();
    assert!(info.ws_url.starts_with("wss://"));
    assert_eq!(
        info.direct_ws_url.as_deref(),
        Some(info.lan_ws_url.as_str())
    );
    let fingerprint = info.tls_fingerprint.clone().expect("缺少证书指纹");
    assert_eq!(fingerprint.len(), 64);
    assert!(info.lan_ws_url.starts_with("wss://"));

    let host_task = tokio::spawn(async move {
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待直连主控超时")
        .expect("接受直连会话失败");
        let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
            .await
            .expect("直连主机 ping/pong 失败");
        assert_eq!(nonce, "direct-round");
        let session_id = session.session_id.clone();
        session.close().await;
        runtime.end_session(&session_id, "direct_done").await;
    });

    // 错误指纹必须被 TLS 固定校验拒绝。
    let bad_fp = "0".repeat(64);
    assert_ne!(bad_fp, fingerprint);
    let wrong = connect_session(ControllerConfig {
        ws_url: info.ws_url.clone(),
        device_id: device_id.to_string(),
        password: password.to_string(),
        controller_name: "错误指纹主控".to_string(),
        platform: Platform::Android,
        tls_fingerprint: Some(bad_fp),
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
    })
    .await;
    assert!(wrong.is_err(), "错误证书指纹不应握手成功");

    // 正确指纹完成信令与 WebRTC DataChannel 握手。
    let session = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: info.ws_url.clone(),
            device_id: device_id.to_string(),
            password: password.to_string(),
            controller_name: "直连测试主控".to_string(),
            platform: Platform::Android,
            tls_fingerprint: Some(fingerprint.clone()),
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("直连主控连接超时")
    .expect("直连主控连接失败");
    send_ping_and_wait_pong(
        session.channel.clone(),
        "direct-round",
        Duration::from_secs(10),
    )
    .await
    .expect("直连主控 ping/pong 失败");
    session.close().await;
    timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待直连主机任务超时")
        .expect("直连主机任务异常");

    // 再次加载同一证书目录，指纹必须保持不变。
    let reloaded = DirectTlsIdentity::load_or_generate(&cert_dir, &[]).expect("重新加载证书失败");
    assert_eq!(reloaded.fingerprint_sha256, fingerprint);
    let _ = std::fs::remove_dir_all(&cert_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_rejects_offer_signed_by_other_identity_and_accepts_retry() {
    use mz_core::identity::{extract_dtls_fingerprint, SdpKind};
    use mz_core::{
        ConnectRequestPayload, ControllerInfo, HelloAckPayload, HelloPayload, Platform, Role,
        SdpPayload, SessionEndPayload, SessionStartedPayload,
    };
    use mz_lan::signal_client::SignalClient;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        HostRuntime, LanOfferer,
    };

    let host_pairing = PairingStore::in_memory();
    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-LAN-AUTH".to_string(),
        password: "123456".to_string(),
        name: "验签主机".to_string(),
        platform: Platform::Windows,
        identity: Some(test_identity()),
        pairing: Some(host_pairing.clone()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let lan_ws_url = runtime.info().lan_ws_url;

    let host_task = tokio::spawn(async move {
        let result = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待非法会话超时");
        let err = match result {
            Ok(_) => panic!("应拒绝由不匹配身份签名的 offer"),
            Err(err) => err,
        };
        assert!(
            format!("{err:#}").contains("offer 的 DTLS 指纹验签失败"),
            "错误信息应指出 offer 验签失败: {err:#}"
        );

        // 拒绝伪造会话后，同一 HostRuntime 仍应接受合法主控连接。
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待合法会话超时")
        .expect("接受合法会话失败");
        assert_eq!(session.sas_code.len(), 6);
        let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
            .await
            .expect("主机 ping/pong 失败");
        assert_eq!(nonce, "after-reject");
        let session_id = session.session_id.clone();
        session.close().await;
        runtime.end_session(&session_id, "retry_done").await;
    });

    // 原始信令客户端冒充主控：hello/connect_request 声明合法公钥，但 offer 用另一把私钥签名。
    let claimed_identity = test_identity();
    let mut sig = SignalClient::connect(&lan_ws_url)
        .await
        .expect("连接信令失败");
    sig.send(
        "hello",
        &HelloPayload {
            role: Role::Controller,
            device_id: None,
            name: "伪造签名主控".to_string(),
            platform: Platform::Linux,
            pubkey: claimed_identity.pubkey_base64(),
            capabilities: vec!["datachannel".to_string()],
            mode: Some("direct".to_string()),
        },
    )
    .await
    .expect("发送 hello 失败");
    let _: HelloAckPayload = timeout(Duration::from_secs(5), sig.recv_type(&["hello_ack"]))
        .await
        .expect("等待 hello_ack 超时")
        .expect("接收 hello_ack 失败")
        .payload_as()
        .expect("解析 hello_ack 失败");
    sig.send(
        "connect_request",
        &ConnectRequestPayload {
            target_device_id: "MZ-LAN-AUTH".to_string(),
            password: "123456".to_string(),
            controller: ControllerInfo {
                name: "伪造签名主控".to_string(),
                platform: Platform::Linux,
                pubkey: claimed_identity.pubkey_base64(),
                device_id: None,
            },
        },
    )
    .await
    .expect("发送 connect_request 失败");
    let started_env = timeout(Duration::from_secs(10), sig.recv_type(&["session_started"]))
        .await
        .expect("等待 session_started 超时")
        .expect("接收 session_started 失败");
    let started: SessionStartedPayload =
        started_env.payload_as().expect("解析 session_started 失败");

    let mut offerer = LanOfferer::new().await.expect("创建 offerer 失败");
    let offer_sdp = offerer.create_offer().await.expect("创建 offer 失败");
    let offer_fp = extract_dtls_fingerprint(&offer_sdp).expect("提取 offer 指纹失败");
    let forger = DeviceIdentity::generate().expect("生成伪造身份失败");
    let forged_sig = forger
        .sign_dtls_fingerprint(&started.session_id, SdpKind::Offer, &offer_fp)
        .expect("伪造签名失败");
    sig.send(
        "offer",
        &SdpPayload {
            session_id: started.session_id.clone(),
            sdp: offer_sdp,
            fingerprint_sig: forged_sig,
        },
    )
    .await
    .expect("发送伪造 offer 失败");
    let end_env = timeout(Duration::from_secs(10), sig.recv_type(&["session_end"]))
        .await
        .expect("等待 session_end 超时")
        .expect("接收 session_end 失败");
    let end: SessionEndPayload = end_env.payload_as().expect("解析 session_end 失败");
    assert_eq!(end.reason, "fingerprint_verify_failed");
    let _ = sig.close().await;
    let _ = offerer.close().await;

    // 合法主控重新连接并通过 ping/pong。
    let session = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url,
            device_id: "MZ-LAN-AUTH".to_string(),
            password: "123456".to_string(),
            controller_name: "合法主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("合法主控连接超时")
    .expect("合法主控连接失败");
    send_ping_and_wait_pong(
        session.channel.clone(),
        "after-reject",
        Duration::from_secs(10),
    )
    .await
    .expect("主控 ping/pong 失败");
    session.close().await;
    timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
    assert!(
        host_pairing
            .is_trusted(&claimed_identity.pubkey_base64())
            .is_none(),
        "验签失败的伪造主控公钥不应写入配对记录"
    );
    assert_eq!(host_pairing.len(), 1, "仅合法主控应被记录为已配对");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn controller_rejects_answer_signed_by_other_identity() {
    use mz_core::hash_one_time_password;
    use mz_core::identity::{extract_dtls_fingerprint, SdpKind};
    use mz_core::{
        ConnectionAcceptedPayload, HelloAckPayload, HelloPayload, HostRegisterPayload,
        IncomingConnectionPayload, Platform, Role, SdpPayload, SessionEndPayload,
        SessionStartedPayload,
    };
    use mz_lan::signal_client::SignalClient;
    use mz_lan::{connect_session, start_lan_gateway, ControllerConfig, LanAnswerer};

    let (addr, gateway_task) = start_lan_gateway("127.0.0.1:0", 3600)
        .await
        .expect("启动局域网网关失败");
    let ws_url = format!("ws://127.0.0.1:{}/ws", addr.port());
    let host_identity = test_identity();
    let mut host_sig = SignalClient::connect(&ws_url)
        .await
        .expect("假主机连接信令失败");
    host_sig
        .send(
            "hello",
            &HelloPayload {
                role: Role::Host,
                device_id: Some("MZ-FAKE-HOST".to_string()),
                name: "伪造被控端".to_string(),
                platform: Platform::Linux,
                pubkey: host_identity.pubkey_base64(),
                capabilities: vec!["datachannel".to_string()],
                mode: Some("direct".to_string()),
            },
        )
        .await
        .expect("假主机发送 hello 失败");
    let _: HelloAckPayload = timeout(Duration::from_secs(5), host_sig.recv_type(&["hello_ack"]))
        .await
        .expect("等待 hello_ack 超时")
        .expect("接收 hello_ack 失败")
        .payload_as()
        .expect("解析 hello_ack 失败");
    host_sig
        .send(
            "host_register",
            &HostRegisterPayload {
                device_id: "MZ-FAKE-HOST".to_string(),
                name: "伪造被控端".to_string(),
                one_time_password_hash: hash_one_time_password("MZ-FAKE-HOST", "123456"),
                permanent_code_hash: None,
                allow_unattended: true,
            },
        )
        .await
        .expect("假主机发送 host_register 失败");
    timeout(
        Duration::from_secs(5),
        host_sig.recv_type(&["host_registered"]),
    )
    .await
    .expect("等待 host_registered 超时")
    .expect("接收 host_registered 失败");

    let ws_for_controller = ws_url.clone();
    let controller_task = tokio::spawn(async move {
        connect_session(ControllerConfig {
            ws_url: ws_for_controller,
            device_id: "MZ-FAKE-HOST".to_string(),
            password: "123456".to_string(),
            controller_name: "验签主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        })
        .await
    });

    let incoming_env = timeout(
        Duration::from_secs(10),
        host_sig.recv_type(&["incoming_connection"]),
    )
    .await
    .expect("等待 incoming_connection 超时")
    .expect("接收 incoming_connection 失败");
    let incoming: IncomingConnectionPayload = incoming_env
        .payload_as()
        .expect("解析 incoming_connection 失败");
    host_sig
        .send(
            "connection_accepted",
            &ConnectionAcceptedPayload {
                session_id: incoming.session_id.clone(),
                allow_clipboard: true,
                allow_file: true,
            },
        )
        .await
        .expect("假主机发送 connection_accepted 失败");
    let started_env = timeout(
        Duration::from_secs(10),
        host_sig.recv_type(&["session_started"]),
    )
    .await
    .expect("等待 session_started 超时")
    .expect("接收 session_started 失败");
    let started: SessionStartedPayload =
        started_env.payload_as().expect("解析 session_started 失败");
    let offer_env = timeout(Duration::from_secs(20), host_sig.recv_type(&["offer"]))
        .await
        .expect("等待 offer 超时")
        .expect("接收 offer 失败");
    let offer: SdpPayload = offer_env.payload_as().expect("解析 offer 失败");
    assert_eq!(offer.session_id, started.session_id);

    let mut answerer = LanAnswerer::new().await.expect("创建 answerer 失败");
    let answer_sdp = answerer
        .accept_offer(&offer.sdp)
        .await
        .expect("生成 answer 失败");
    let answer_fp = extract_dtls_fingerprint(&answer_sdp).expect("提取 answer 指纹失败");
    let forger = DeviceIdentity::generate().expect("生成伪造身份失败");
    let forged_sig = forger
        .sign_dtls_fingerprint(&started.session_id, SdpKind::Answer, &answer_fp)
        .expect("伪造 answer 签名失败");
    host_sig
        .send(
            "answer",
            &SdpPayload {
                session_id: started.session_id.clone(),
                sdp: answer_sdp,
                fingerprint_sig: forged_sig,
            },
        )
        .await
        .expect("发送伪造 answer 失败");

    let end_env = timeout(
        Duration::from_secs(10),
        host_sig.recv_type(&["session_end"]),
    )
    .await
    .expect("等待 session_end 超时")
    .expect("接收 session_end 失败");
    let end: SessionEndPayload = end_env.payload_as().expect("解析 session_end 失败");
    assert_eq!(end.reason, "fingerprint_verify_failed");

    let result = timeout(Duration::from_secs(10), controller_task)
        .await
        .expect("等待主控任务超时")
        .expect("主控任务异常");
    let err = match result {
        Ok(_) => panic!("主控应拒绝由不匹配身份签名的 answer"),
        Err(err) => err,
    };
    assert!(
        format!("{err:#}").contains("answer 的 DTLS 指纹验签失败"),
        "错误信息应指出 answer 验签失败: {err:#}"
    );

    let _ = answerer.close().await;
    let _ = host_sig.close().await;
    gateway_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pairing_records_persist_and_second_session_is_trusted() {
    use mz_core::pairing::PAIRING_FILE_NAME;
    use mz_core::Platform;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        HostRuntime,
    };

    let dir = std::env::temp_dir().join(format!("mz-pairing-flow-{}", uuid::Uuid::new_v4()));
    let host_pairing_path = dir.join("host").join(PAIRING_FILE_NAME);
    let controller_pairing_path = dir.join("controller").join(PAIRING_FILE_NAME);
    let host_identity = test_identity();
    let controller_identity = test_identity();
    let host_pubkey = host_identity.pubkey_base64();
    let controller_pubkey = controller_identity.pubkey_base64();

    // 第一轮：双方均无配对记录 → 首次配对，成功握手后写入记录（含 first_sas）。
    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-PAIR-1".to_string(),
        password: "123456".to_string(),
        name: "配对主机".to_string(),
        platform: Platform::Linux,
        identity: Some(host_identity.clone()),
        pairing: Some(PairingStore::open(&host_pairing_path).expect("打开主机配对记录失败")),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let lan_ws_url = runtime.info().lan_ws_url;
    let host_task = tokio::spawn(async move {
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待主控连接超时")
        .expect("接受会话失败");
        let trusted = session.peer_trusted;
        let sas = session.sas_code.clone();
        let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
            .await
            .expect("主机 ping/pong 失败");
        assert_eq!(nonce, "round-1");
        let session_id = session.session_id.clone();
        session.close().await;
        runtime.end_session(&session_id, "round_1_done").await;
        (trusted, sas)
    });

    let session = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url.clone(),
            device_id: "MZ-PAIR-1".to_string(),
            password: "123456".to_string(),
            controller_name: "配对主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(controller_identity.clone()),
            pairing: Some(
                PairingStore::open(&controller_pairing_path).expect("打开主控配对记录失败"),
            ),
        }),
    )
    .await
    .expect("第一轮主控连接超时")
    .expect("第一轮主控连接失败");
    assert!(!session.peer_trusted, "第二轮之前应首次配对");
    let first_sas = session.sas_code.clone();
    send_ping_and_wait_pong(session.channel.clone(), "round-1", Duration::from_secs(10))
        .await
        .expect("主控 ping/pong 失败");
    session.close().await;

    let (host_peer_trusted, host_sas) = timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待第一轮主机任务超时")
        .expect("第一轮主机任务异常");
    assert!(!host_peer_trusted, "主机端首轮应为首次配对");
    assert_eq!(host_sas, first_sas);

    // 重新从磁盘加载配对记录：双方均应记录对端公钥与首次 SAS。
    let host_store = PairingStore::open(&host_pairing_path).expect("重新加载主机配对记录失败");
    let controller_store =
        PairingStore::open(&controller_pairing_path).expect("重新加载主控配对记录失败");
    let host_record = host_store
        .is_trusted(&controller_pubkey)
        .expect("主机配对记录缺少主控公钥");
    assert_eq!(host_record.name, "配对主控");
    assert_eq!(host_record.platform, "linux");
    assert_eq!(host_record.first_sas, first_sas);
    let controller_record = controller_store
        .is_trusted(&host_pubkey)
        .expect("主控配对记录缺少主机公钥");
    assert_eq!(controller_record.name, "配对主机");
    assert_eq!(controller_record.platform, "linux");
    assert_eq!(controller_record.first_sas, first_sas);

    // 第二轮：复用同一身份与配对记录文件（重新打开）→ 双方应直接识别为已配对。
    let mut runtime2 = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-PAIR-1".to_string(),
        password: "123456".to_string(),
        name: "配对主机".to_string(),
        platform: Platform::Linux,
        identity: Some(host_identity),
        pairing: Some(PairingStore::open(&host_pairing_path).expect("打开主机配对记录失败")),
        require_confirmation: false,
    })
    .await
    .expect("第二轮启动 HostRuntime 失败");
    let lan_ws_url2 = runtime2.info().lan_ws_url;
    let host_task2 = tokio::spawn(async move {
        let session = timeout(
            Duration::from_secs(10),
            runtime2.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待第二轮主控连接超时")
        .expect("第二轮接受会话失败");
        let trusted = session.peer_trusted;
        let sas = session.sas_code.clone();
        let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
            .await
            .expect("第二轮主机 ping/pong 失败");
        assert_eq!(nonce, "round-2");
        let session_id = session.session_id.clone();
        session.close().await;
        runtime2.end_session(&session_id, "round_2_done").await;
        (trusted, sas)
    });

    let session2 = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url2,
            device_id: "MZ-PAIR-1".to_string(),
            password: "123456".to_string(),
            controller_name: "配对主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(controller_identity),
            pairing: Some(
                PairingStore::open(&controller_pairing_path).expect("打开主控配对记录失败"),
            ),
        }),
    )
    .await
    .expect("第二轮主控连接超时")
    .expect("第二轮主控连接失败");
    assert!(session2.peer_trusted, "第二轮主控端应识别为已配对");
    let second_sas = session2.sas_code.clone();
    assert_eq!(second_sas.len(), 6);
    send_ping_and_wait_pong(session2.channel.clone(), "round-2", Duration::from_secs(10))
        .await
        .expect("第二轮主控 ping/pong 失败");
    session2.close().await;
    let (host_peer_trusted2, host_sas2) = timeout(Duration::from_secs(10), host_task2)
        .await
        .expect("等待第二轮主机任务超时")
        .expect("第二轮主机任务异常");
    assert!(host_peer_trusted2, "第二轮主机端应识别为已配对");
    assert_eq!(host_sas2, second_sas);

    let host_store2 = PairingStore::open(&host_pairing_path).expect("再次加载主机配对记录失败");
    let updated = host_store2
        .is_trusted(&controller_pubkey)
        .expect("第二轮后主机配对记录缺失");
    assert_eq!(
        updated.first_sas, first_sas,
        "首次配对 SAS 不应被后续会话覆盖"
    );
    assert_eq!(updated.last_sas, second_sas, "最近会话 SAS 应更新");
    assert_eq!(host_store2.len(), 1);
    let controller_store2 =
        PairingStore::open(&controller_pairing_path).expect("再次加载主控配对记录失败");
    let updated_controller = controller_store2
        .is_trusted(&host_pubkey)
        .expect("第二轮后主控配对记录缺失");
    assert_eq!(updated_controller.first_sas, first_sas);
    assert_eq!(updated_controller.last_sas, second_sas);
    assert_eq!(controller_store2.len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_rejects_incoming_request_and_recovers() {
    use mz_core::Platform;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        HostRuntime,
    };

    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-CONFIRM".to_string(),
        password: "123456".to_string(),
        name: "确认主机".to_string(),
        platform: Platform::Linux,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let lan_ws_url = runtime.info().lan_ws_url;

    let host_task = tokio::spawn(async move {
        let incoming = timeout(
            Duration::from_secs(10),
            runtime.wait_incoming(Duration::from_secs(10)),
        )
        .await
        .expect("等待 incoming_connection 超时")
        .expect("等待 incoming_connection 失败");
        assert_eq!(incoming.controller.name, "被拒绝主控");
        assert_eq!(incoming.controller.platform, Platform::Linux);
        assert!(incoming.password_ok);
        runtime
            .reject_incoming(&incoming.session_id, "user_rejected")
            .await
            .expect("发送 connection_rejected 失败");

        // 拒绝后同一 HostRuntime 仍可接受后续合法主控。
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待合法会话超时")
        .expect("接受合法会话失败");
        let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
            .await
            .expect("主机 ping/pong 失败");
        assert_eq!(nonce, "after-reject");
        let session_id = session.session_id.clone();
        session.close().await;
        runtime.end_session(&session_id, "confirm_done").await;
    });

    let rejected = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url.clone(),
            device_id: "MZ-CONFIRM".to_string(),
            password: "123456".to_string(),
            controller_name: "被拒绝主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("等待主控连接超时");
    let err = match rejected {
        Ok(_) => panic!("主机拒绝时不应建立会话"),
        Err(err) => err,
    };
    assert!(
        format!("{err:#}").contains("user_rejected"),
        "主控应收到 user_rejected 原因: {err:#}"
    );

    let session = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url,
            device_id: "MZ-CONFIRM".to_string(),
            password: "123456".to_string(),
            controller_name: "合法主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("合法主控连接超时")
    .expect("合法主控连接失败");
    send_ping_and_wait_pong(
        session.channel.clone(),
        "after-reject",
        Duration::from_secs(10),
    )
    .await
    .expect("主控 ping/pong 失败");
    session.close().await;
    timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_passwords_trigger_rate_limited_on_same_signaling_connection() {
    use mz_core::{
        ConnectFailedPayload, ConnectRequestPayload, ControllerInfo, HelloAckPayload, HelloPayload,
        Platform, Role,
    };
    use mz_lan::signal_client::SignalClient;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        HostRuntime,
    };

    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-PASS".to_string(),
        password: "123456".to_string(),
        name: "密码主机".to_string(),
        platform: Platform::Linux,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let lan_ws_url = runtime.info().lan_ws_url;

    let attacker = test_identity();
    let mut sig = SignalClient::connect(&lan_ws_url)
        .await
        .expect("连接信令失败");
    sig.send(
        "hello",
        &HelloPayload {
            role: Role::Controller,
            device_id: None,
            name: "密码尝试主控".to_string(),
            platform: Platform::Linux,
            pubkey: attacker.pubkey_base64(),
            capabilities: vec![],
            mode: Some("direct".to_string()),
        },
    )
    .await
    .expect("发送 hello 失败");
    let _: HelloAckPayload = timeout(Duration::from_secs(5), sig.recv_type(&["hello_ack"]))
        .await
        .expect("等待 hello_ack 超时")
        .expect("接收 hello_ack 失败")
        .payload_as()
        .expect("解析 hello_ack 失败");
    let controller_info = || ControllerInfo {
        name: "密码尝试主控".to_string(),
        platform: Platform::Linux,
        pubkey: attacker.pubkey_base64(),
        device_id: None,
    };

    for index in 0..5 {
        sig.send(
            "connect_request",
            &ConnectRequestPayload {
                target_device_id: "MZ-PASS".to_string(),
                password: format!("wrong-{index}"),
                controller: controller_info(),
            },
        )
        .await
        .expect("发送错误密码 connect_request 失败");
        let env = timeout(Duration::from_secs(5), sig.recv_type(&["connect_failed"]))
            .await
            .expect("等待 connect_failed 超时")
            .expect("接收 connect_failed 失败");
        let failed: ConnectFailedPayload = env.payload_as().expect("解析 connect_failed 失败");
        assert_eq!(
            failed.reason, "bad_password",
            "第 {index} 次错误密码应返回 bad_password"
        );
    }
    // 第 6 次即使密码正确也在指数退避窗口内，返回 rate_limited。
    sig.send(
        "connect_request",
        &ConnectRequestPayload {
            target_device_id: "MZ-PASS".to_string(),
            password: "123456".to_string(),
            controller: controller_info(),
        },
    )
    .await
    .expect("发送第 6 次 connect_request 失败");
    let env = timeout(Duration::from_secs(5), sig.recv_type(&["connect_failed"]))
        .await
        .expect("等待 rate_limited 超时")
        .expect("接收 connect_failed 失败");
    let failed: ConnectFailedPayload = env.payload_as().expect("解析 connect_failed 失败");
    assert_eq!(failed.reason, "rate_limited");
    let _ = sig.close().await;

    // 退避仅作用于原主控连接：新连接使用正确密码仍可正常握手。
    let host_task = tokio::spawn(async move {
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待合法会话超时")
        .expect("接受合法会话失败");
        let nonce = wait_ping_and_reply(session.channel.clone(), Duration::from_secs(10))
            .await
            .expect("主机 ping/pong 失败");
        assert_eq!(nonce, "after-rate-limit");
        let session_id = session.session_id.clone();
        session.close().await;
        runtime.end_session(&session_id, "rate_limit_done").await;
    });
    let session = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url,
            device_id: "MZ-PASS".to_string(),
            password: "123456".to_string(),
            controller_name: "正常主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("正常主控连接超时")
    .expect("正常主控连接失败");
    send_ping_and_wait_pong(
        session.channel.clone(),
        "after-rate-limit",
        Duration::from_secs(10),
    )
    .await
    .expect("正常主控 ping/pong 失败");
    session.close().await;
    timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn busy_rejects_second_controller_while_session_active() {
    use mz_core::Platform;
    use mz_lan::{
        connect_session, send_ping_and_wait_pong, wait_ping_and_reply, ControllerConfig,
        HostRuntime,
    };

    let mut runtime = HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: "MZ-BUSY".to_string(),
        password: "123456".to_string(),
        name: "忙碌主机".to_string(),
        platform: Platform::Linux,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败");
    let lan_ws_url = runtime.info().lan_ws_url;

    let host_task = tokio::spawn(async move {
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待第一主控连接超时")
        .expect("接受第一会话失败");
        let channel = session.channel.clone();
        let session_id = session.session_id.clone();
        let session_task = async move {
            let nonce = wait_ping_and_reply(channel, Duration::from_secs(10))
                .await
                .expect("第一主控 ping/pong 失败");
            assert_eq!(nonce, "first");
            tokio::time::sleep(Duration::from_millis(900)).await;
            Ok::<(), anyhow::Error>(())
        };
        tokio::pin!(session_task);
        let result = {
            let busy = runtime.reject_new_requests_while_busy();
            tokio::pin!(busy);
            tokio::select! {
                res = &mut session_task => res,
                _ = &mut busy => Ok(()),
            }
        };
        result.expect("第一会话任务失败");
        session.close().await;
        runtime.end_session(&session_id, "busy_done").await;
    });

    let first = timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url.clone(),
            device_id: "MZ-BUSY".to_string(),
            password: "123456".to_string(),
            controller_name: "第一个主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("第一主控连接超时")
    .expect("第一主控连接失败");
    send_ping_and_wait_pong(first.channel.clone(), "first", Duration::from_secs(10))
        .await
        .expect("第一主控 ping/pong 失败");

    let second_result = timeout(
        Duration::from_secs(10),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url,
            device_id: "MZ-BUSY".to_string(),
            password: "123456".to_string(),
            controller_name: "第二个主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("第二主控连接超时");
    let err = match second_result {
        Ok(_) => panic!("会话进行中应拒绝第二个主控"),
        Err(err) => err,
    };
    assert!(
        format!("{err:#}").contains("busy"),
        "第二主控应收到 busy 原因: {err:#}"
    );
    first.close().await;
    timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
}
