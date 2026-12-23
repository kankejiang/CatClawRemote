//! 局域网端到端测试：被控端启动本地网关，主控端通过局域网地址连接并完成 WebRTC DataChannel ping/pong。

use mz_lan::{connect_lan, HostConfig, HostHandle};
use std::time::Duration;
use tokio::time::timeout;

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
        connect_lan(&lan_url, device_id, password, "测试主控"),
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
}
