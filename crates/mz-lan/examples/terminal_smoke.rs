//! 本地终端冒烟：连接一个运行中的 mz-host/mz-linux-host，打开终端并执行命令。
//!
//! 用法：
//! `MZ_E2E_PASSWORD=<连接码> MZ_E2E_WS=ws://127.0.0.1:18080/ws cargo run -p mz-lan --example terminal_smoke`

use base64::Engine as _;
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_core::stream::ControlMessage;
use mz_core::Platform;
use mz_lan::{connect_session, ControllerConfig};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use webrtc::data_channel::DataChannelEvent;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let password = std::env::var("MZ_E2E_PASSWORD")?;
    let ws_url =
        std::env::var("MZ_E2E_WS").unwrap_or_else(|_| "ws://127.0.0.1:18080/ws".to_string());
    let device_id = std::env::var("MZ_E2E_DEVICE").unwrap_or_else(|_| "MZ-E2E".to_string());
    let identity = Arc::new(DeviceIdentity::generate()?);
    let session = timeout(
        Duration::from_secs(20),
        connect_session(ControllerConfig {
            ws_url,
            device_id,
            password,
            controller_name: "terminal-smoke".to_string(),
            platform: Platform::Windows,
            tls_fingerprint: None,
            identity: Some(identity),
            pairing: Some(PairingStore::in_memory()),
        }),
    )
    .await
    .map_err(|_| anyhow::anyhow!("连接超时"))??;
    println!("connected session={}", session.session_id);

    let control = session.channel.clone();
    let terminal = session.terminal_channel.clone();
    // `connect_session` 返回后控制通道通常已打开；给通道事件循环一个短窗口。
    tokio::time::sleep(Duration::from_millis(500)).await;
    control
        .send_text(
            &ControlMessage::TerminalOpen {
                cols: 100,
                rows: 30,
            }
            .to_json()?,
        )
        .await?;

    let mut opened = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut all_output = String::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            anyhow::bail!("等待终端输出超时；已收到: {all_output:?}");
        }
        tokio::select! {
            event = timeout(remaining, terminal.poll()) => {
                let Some(DataChannelEvent::OnMessage(message)) = event? else {
                    continue;
                };
                if !message.is_string {
                    continue;
                }
                let text = String::from_utf8_lossy(&message.data);
                let Ok(control_message) = ControlMessage::from_json(&text) else {
                    continue;
                };
                match control_message {
                    ControlMessage::TerminalOpened { cols, rows, backend } => {
                        println!("terminal opened {cols}x{rows} backend={backend:?}");
                        opened = true;
                        control
                            .send_text(
                                &ControlMessage::TerminalInput {
                                    data: base64::engine::general_purpose::STANDARD
                                        .encode("echo E2E_TERMINAL_OK\r"),
                                }
                                .to_json()?,
                            )
                            .await?;
                    }
                    ControlMessage::TerminalOutput { data } => {
                        let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
                        let chunk = String::from_utf8_lossy(&bytes);
                        print!("{chunk}");
                        all_output.push_str(&chunk);
                        if opened && all_output.contains("E2E_TERMINAL_OK") {
                            println!("\nterminal smoke ok");
                            break;
                        }
                    }
                    ControlMessage::TerminalExit { code, error } => {
                        if std::env::var("MZ_E2E_EXPECT_DISABLED").as_deref() == Ok("1") {
                            println!("terminal disabled ok: code={code:?} error={error:?}");
                            break;
                        }
                        anyhow::bail!("终端退出 code={code:?} error={error:?}");
                    }
                    _ => {}
                }
            }
            event = control.poll() => {
                let Some(DataChannelEvent::OnMessage(message)) = event else {
                    continue;
                };
                if !message.is_string {
                    continue;
                }
                let text = String::from_utf8_lossy(&message.data);
                if let Ok(ControlMessage::Frame { seq, .. }) = ControlMessage::from_json(&text) {
                    let _ = control
                        .send_text(&ControlMessage::FrameAck { seq }.to_json()?)
                        .await;
                }
            }
        }
    }
    session.close().await;
    Ok(())
}
