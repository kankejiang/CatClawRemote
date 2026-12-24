//! T3.9 文件传输端到端测试：经真实 WebRTC `control` + `file` DataChannel 发送文件，
//! 验证 64KB 分块、SHA-256 校验与跨会话断点续传。

use mz_core::file::{partial_file_name, sha256_file, sha256_hex, FILE_CHUNK_SIZE};
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_core::stream::ControlMessage;
use mz_core::Platform;
use mz_lan::{
    connect_session, send_file, ControllerConfig, FileReceiveConfig, FileReceiver, HostConfig,
    HostRuntime,
};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::timeout;
use webrtc::data_channel::DataChannelEvent;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("mz-file-flow-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_identity() -> Arc<DeviceIdentity> {
    Arc::new(DeviceIdentity::generate().expect("生成测试设备身份失败"))
}

async fn start_host(device_id: &str, password: &str) -> HostRuntime {
    HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: device_id.to_string(),
        password: password.to_string(),
        name: "文件测试主机".to_string(),
        platform: Platform::Windows,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败")
}

async fn connect_host(
    lan_ws_url: &str,
    device_id: &str,
    password: &str,
) -> mz_lan::ControllerSession {
    timeout(
        Duration::from_secs(15),
        connect_session(ControllerConfig {
            ws_url: lan_ws_url.to_string(),
            device_id: device_id.to_string(),
            password: password.to_string(),
            controller_name: "文件测试主控".to_string(),
            platform: Platform::Linux,
            tls_fingerprint: None,
            identity: Some(test_identity()),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .expect("主控连接超时")
    .expect("主控连接失败")
}

/// 被控端测试驱动：同时轮询 `control` 与 `file` 通道，把 `FileReceiver` 的回复发回控制通道。
async fn drive_receiver(
    session: &mut mz_lan::HostSession,
    mut receiver: FileReceiver,
) -> FileReceiver {
    let control = session.channel.clone();
    let file_channel = timeout(
        Duration::from_secs(10),
        session.wait_file_channel(Duration::from_secs(10)),
    )
    .await
    .expect("等待 file DataChannel 超时")
    .expect("主控端未创建 file DataChannel");
    let mut finished = false;
    while !finished {
        tokio::select! {
            event = control.poll() => {
                match event {
                    Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                        let text = String::from_utf8_lossy(&message.data);
                        if let Ok(msg) = ControlMessage::from_json(&text) {
                            if let Some(reply) = receiver.on_control(msg) {
                                let is_result = matches!(reply, ControlMessage::FileResult { .. });
                                if let Ok(json) = reply.to_json() {
                                    let _ = control.send_text(&json).await;
                                }
                                finished = is_result;
                            }
                        }
                    }
                    Some(DataChannelEvent::OnClose) | None => break,
                    _ => {}
                }
            }
            event = file_channel.poll() => {
                match event {
                    Some(DataChannelEvent::OnMessage(message)) if !message.is_string => {
                        if let Some(reply) = receiver.on_chunk(&message.data) {
                            let is_result = matches!(reply, ControlMessage::FileResult { .. });
                            if let Ok(json) = reply.to_json() {
                                let _ = control.send_text(&json).await;
                            }
                            finished = is_result;
                        }
                    }
                    Some(DataChannelEvent::OnClose) | None => break,
                    _ => {}
                }
            }
        }
    }
    receiver
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sends_file_in_64k_chunks_and_verifies_hash() {
    let host_dir = temp_dir("recv-ok");
    let send_dir = temp_dir("send-ok");
    let data: Vec<u8> = (0..(FILE_CHUNK_SIZE * 3 + 12345))
        .map(|i| ((i * 31 + 7) % 251) as u8)
        .collect();
    let sender_path = send_dir.join("报告 2026.bin");
    fs::write(&sender_path, &data).unwrap();
    let expected_hash = sha256_hex(&data);

    let device_id = "MZ-FILE-OK";
    let password = "123456";
    let mut runtime = start_host(device_id, password).await;
    let ws_url = runtime.info().lan_ws_url.clone();

    let host_dir_clone = host_dir.clone();
    let host_task = tokio::spawn(async move {
        let mut session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待主机接受会话超时")
        .expect("主机接受会话失败");
        let receiver = FileReceiver::new(
            FileReceiveConfig::new(&host_dir_clone).with_max_file_size(16 * 1024 * 1024),
        )
        .expect("创建 FileReceiver 失败");
        let receiver = drive_receiver(&mut session, receiver).await;
        assert!(!receiver.is_active(), "传输结束后不应仍有进行中的接收");
        let session_id = session.session_id.clone();
        tokio::time::sleep(Duration::from_millis(250)).await;
        session.close().await;
        runtime.end_session(&session_id, "file_done").await;
        receiver
    });

    let session = connect_host(&ws_url, device_id, password).await;
    let report = timeout(
        Duration::from_secs(30),
        send_file(
            &session.channel,
            &session.file_channel,
            &sender_path,
            "file-1",
            Duration::from_secs(25),
        ),
    )
    .await
    .expect("send_file 超时")
    .expect("send_file 失败");
    assert_eq!(report.id, "file-1");
    assert_eq!(report.name, "报告 2026.bin");
    assert_eq!(report.size, data.len() as u64);
    assert_eq!(report.sha256, expected_hash);
    assert_eq!(report.resumed_from, 0);
    assert_eq!(report.chunks_sent, 4);

    let _receiver = timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
    let final_path = host_dir.join("报告 2026.bin");
    assert_eq!(fs::read(&final_path).expect("读取接收文件失败"), data);
    assert_eq!(sha256_file(&final_path).unwrap().1, expected_hash);
    let entries: Vec<String> = fs::read_dir(&host_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["报告 2026.bin".to_string()]);
    session.close().await;
    let _ = fs::remove_dir_all(&host_dir);
    let _ = fs::remove_dir_all(&send_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resumes_partial_file_across_sessions() {
    let host_dir = temp_dir("recv-resume");
    let send_dir = temp_dir("send-resume");
    let data: Vec<u8> = (0..(FILE_CHUNK_SIZE * 3 + 777))
        .map(|i| ((i * 17 + 3) % 241) as u8)
        .collect();
    let sender_path = send_dir.join("resume.bin");
    fs::write(&sender_path, &data).unwrap();
    let hash = sha256_hex(&data);

    // 模拟上一次会话中断留下 2 个完整分块 + 99 字节不完整尾块。
    let part_path = host_dir.join(partial_file_name(&hash).unwrap());
    let mut partial = Vec::new();
    partial.extend_from_slice(&data[..FILE_CHUNK_SIZE * 2 + 99]);
    fs::write(&part_path, &partial).unwrap();

    let device_id = "MZ-FILE-RESUME";
    let password = "123456";
    let mut runtime = start_host(device_id, password).await;
    let ws_url = runtime.info().lan_ws_url.clone();

    let host_dir_clone = host_dir.clone();
    let expected_part = part_path.clone();
    let host_task = tokio::spawn(async move {
        let mut session = timeout(
            Duration::from_secs(10),
            runtime.accept_session(Duration::from_secs(10)),
        )
        .await
        .expect("等待主机接受会话超时")
        .expect("主机接受会话失败");
        let receiver = FileReceiver::new(
            FileReceiveConfig::new(&host_dir_clone).with_max_file_size(16 * 1024 * 1024),
        )
        .expect("创建 FileReceiver 失败");
        let receiver = drive_receiver(&mut session, receiver).await;
        assert!(!receiver.is_active());
        assert!(!expected_part.exists(), "续传完成后临时分片应已重命名移除");
        let session_id = session.session_id.clone();
        tokio::time::sleep(Duration::from_millis(250)).await;
        session.close().await;
        runtime.end_session(&session_id, "file_resume_done").await;
        receiver
    });

    let session = connect_host(&ws_url, device_id, password).await;
    let report = timeout(
        Duration::from_secs(30),
        send_file(
            &session.channel,
            &session.file_channel,
            &sender_path,
            "resume-1",
            Duration::from_secs(25),
        ),
    )
    .await
    .expect("send_file 超时")
    .expect("send_file 失败");
    assert_eq!(report.resumed_from, (FILE_CHUNK_SIZE * 2) as u64);
    // 共 4 块（3 个 64KB + 777 字节尾块），从第 3 块（seq=2）续传发送 2 块。
    assert_eq!(report.chunks_sent, 2);
    assert_eq!(report.size, data.len() as u64);
    assert_eq!(report.sha256, hash);

    let _receiver = timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
    let final_path = host_dir.join("resume.bin");
    assert_eq!(fs::read(&final_path).expect("读取接收文件失败"), data);
    session.close().await;
    let _ = fs::remove_dir_all(&host_dir);
    let _ = fs::remove_dir_all(&send_dir);
}
