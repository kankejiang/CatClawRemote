//! 猫爪远程 · Linux 主控端（局域网直连）。
//!
//! 默认打开 minifb 窗口显示被控端画面并转发鼠标/键盘输入；
//! `--headless --seconds N [--save-frame 路径]` 用于无桌面环境的自动化验证。

use anyhow::{anyhow, bail, Context, Result};
use minifb::{Key, MouseButton, MouseMode, Window, WindowOptions};
use mz_linux::{
    decode_jpeg, key_to_keysym, ControllerConnection, InputEvent, LinuxControllerOptions,
    ReceivedFrame,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::timeout;

#[derive(Default)]
struct Cli {
    url: Option<String>,
    host: Option<String>,
    port: u16,
    device_id: String,
    password: Option<String>,
    name: String,
    headless: bool,
    seconds: u64,
    save_frame: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let cli = parse_args()?;
    let ws_url = match (&cli.url, &cli.host) {
        (Some(url), _) => url.clone(),
        (None, Some(host)) => format_ws_url(host, cli.port),
        (None, None) => bail!("需要 --url ws://<IP>:<端口>/ws 或 --host <IP>"),
    };
    let options = LinuxControllerOptions {
        ws_url,
        device_id: cli.device_id.clone(),
        password: cli
            .password
            .clone()
            .ok_or_else(|| anyhow!("缺少 --password"))?,
        controller_name: cli.name.clone(),
    };

    if cli.headless {
        run_headless(options, cli.seconds, cli.save_frame.as_ref()).await
    } else {
        run_gui(options).await
    }
}

fn parse_args() -> Result<Cli> {
    let mut cli = Cli {
        port: 8080,
        device_id: "MZ-LINUX".to_string(),
        name: "Linux 主控端".to_string(),
        seconds: 5,
        ..Default::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = |flag: &str| -> Result<String> {
            args.next()
                .ok_or_else(|| anyhow::anyhow!("参数 {flag} 缺少取值"))
        };
        match arg.as_str() {
            "--url" => cli.url = Some(next("--url")?),
            "--host" => cli.host = Some(next("--host")?),
            "--port" => cli.port = next("--port")?.parse()?,
            "--device-id" => cli.device_id = next("--device-id")?,
            "--password" => cli.password = Some(next("--password")?),
            "--name" => cli.name = next("--name")?,
            "--headless" => cli.headless = true,
            "--seconds" => cli.seconds = next("--seconds")?.parse()?,
            "--save-frame" => cli.save_frame = Some(PathBuf::from(next("--save-frame")?)),
            "-h" | "--help" => {
                println!(
                    "用法: mz-linux-controller --url ws://<IP>:<端口>/ws --device-id MZ-LINUX --password 123456 [--name 名称]"
                );
                println!("      mz-linux-controller --host <IP> [--port 8080] --password 123456 --headless --seconds 5 [--save-frame frame.jpg]");
                println!(
                    "图形界面需要 X11/Xorg 会话（DISPLAY 可用）；主控端按键通过 X11 keysym 发送。"
                );
                std::process::exit(0);
            }
            other => bail!("未知参数: {other}（使用 --help 查看用法）"),
        }
    }
    Ok(cli)
}

fn format_ws_url(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("ws://[{host}]:{port}/ws")
    } else {
        format!("ws://{host}:{port}/ws")
    }
}

async fn run_headless(
    options: LinuxControllerOptions,
    seconds: u64,
    save_frame: Option<&PathBuf>,
) -> Result<()> {
    let connection = ControllerConnection::connect(options).await?;
    println!(
        "已连接被控端: {}（session={}）",
        connection.peer_name, connection.session_id
    );
    let mut frames = connection.frames();
    let _ = frames.borrow_and_update();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds.max(1));
    let mut frame_count: u32 = 0;
    let mut last_seq: Option<u32> = None;
    let mut last_frame: Option<ReceivedFrame> = None;

    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            changed = frames.changed() => {
                if changed.is_err() {
                    break;
                }
                let frame = frames.borrow_and_update().clone();
                if let Some(frame) = frame {
                    if last_seq != Some(frame.seq) {
                        last_seq = Some(frame.seq);
                        frame_count += 1;
                        if frame_count == 1 {
                            let image = decode_jpeg(&frame.jpeg)
                                .context("首帧 JPEG 解码失败")?;
                            println!(
                                "首帧 seq={} 编码尺寸={}x{} 解码尺寸={}x{} JPEG={} 字节",
                                frame.seq,
                                frame.width,
                                frame.height,
                                image.width,
                                image.height,
                                frame.jpeg.len()
                            );
                        }
                        last_frame = Some(frame);
                    }
                }
            }
        }
    }

    connection.close().await;
    if frame_count == 0 {
        bail!("在 {seconds} 秒内未收到任何画面帧");
    }
    println!("headless 验证完成: 共收到 {frame_count} 帧");
    if let Some(path) = save_frame {
        let frame = last_frame.ok_or_else(|| anyhow!("没有可保存的帧"))?;
        std::fs::write(path, frame.jpeg.as_slice())
            .with_context(|| format!("保存帧失败: {}", path.display()))?;
        println!("已保存最后一帧: {}", path.display());
    }
    Ok(())
}

async fn wait_first_frame(
    frames: &mut watch::Receiver<Option<ReceivedFrame>>,
    limit: Duration,
) -> Result<ReceivedFrame> {
    let wait = async {
        loop {
            if let Some(frame) = frames.borrow_and_update().clone() {
                return Ok::<ReceivedFrame, anyhow::Error>(frame);
            }
            if frames.changed().await.is_err() {
                bail!("连接已关闭，未收到画面");
            }
        }
    };
    timeout(limit, wait)
        .await
        .map_err(|_| anyhow!("等待首帧超时"))?
}

async fn run_gui(options: LinuxControllerOptions) -> Result<()> {
    let connection = ControllerConnection::connect(options).await?;
    println!(
        "已连接被控端: {}（session={}），等待首帧...",
        connection.peer_name, connection.session_id
    );
    let mut frames = connection.frames();
    let first = wait_first_frame(&mut frames, Duration::from_secs(15)).await?;
    let first_seq = first.seq;
    let first_jpeg = first.jpeg.clone();
    let first_image = tokio::task::spawn_blocking(move || decode_jpeg(&first_jpeg)).await??;
    let mut remote_dims = (first_image.width as usize, first_image.height as usize);
    let mut remote_buf = rgb_to_u32(&first_image.data);
    let mut current_seq = first_seq;

    let title = format!("猫爪远程 · Linux 主控端 [{}]", connection.peer_name);
    let mut window = Window::new(
        &title,
        remote_dims.0,
        remote_dims.1,
        WindowOptions {
            resize: true,
            ..WindowOptions::default()
        },
    )
    .context("创建窗口失败（需要 X11/Xorg 会话）")?;

    let mut display_buf = vec![0u32; remote_dims.0 * remote_dims.1];
    let mut display_dims = remote_dims;
    let mut last_mouse: Option<(f64, f64)> = None;
    let mut last_buttons = [false; 3];
    let button_codes = [1u8, 2u8, 3u8];
    let mut last_keys: HashSet<Key> = HashSet::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(16));
    let mut last_frame_at = tokio::time::Instant::now();
    let frame_idle_limit = Duration::from_secs(15);

    println!("窗口已打开：移动/点击鼠标或按键即可控制被控端；关闭窗口结束会话。");
    while window.is_open() {
        if !connection.is_alive() {
            eprintln!("与被控端的连接已断开，关闭窗口。");
            break;
        }
        if last_frame_at.elapsed() > frame_idle_limit {
            eprintln!("长时间未收到被控端画面，判定连接已断开，关闭窗口。");
            break;
        }
        ticker.tick().await;

        if frames.has_changed().unwrap_or(false) {
            let incoming = frames.borrow_and_update().clone();
            if let Some(frame) = incoming {
                last_frame_at = tokio::time::Instant::now();
                if frame.seq != current_seq {
                    let seq = frame.seq;
                    let jpeg = frame.jpeg.clone();
                    match tokio::task::spawn_blocking(move || decode_jpeg(&jpeg)).await {
                        Ok(Ok(image)) => {
                            remote_dims = (image.width as usize, image.height as usize);
                            remote_buf = rgb_to_u32(&image.data);
                            current_seq = seq;
                        }
                        Ok(Err(err)) => tracing::warn!(%err, seq, "解码 JPEG 帧失败"),
                        Err(err) => tracing::warn!(%err, "JPEG 解码任务异常"),
                    }
                }
            }
        }

        let win_dims = window.get_size();
        if win_dims.0 == 0 || win_dims.1 == 0 {
            break;
        }
        if win_dims != display_dims {
            display_dims = win_dims;
            display_buf.resize(display_dims.0 * display_dims.1, 0);
        }
        blit_scaled(&remote_buf, remote_dims, &mut display_buf, display_dims);
        window
            .update_with_buffer(&display_buf, display_dims.0, display_dims.1)
            .context("刷新窗口失败")?;

        // 鼠标移动（0..1 归一化坐标）。
        if let Some((mx, my)) = window.get_mouse_pos(MouseMode::Clamp) {
            let nx = (mx as f64 / (display_dims.0.saturating_sub(1).max(1)) as f64).clamp(0.0, 1.0);
            let ny = (my as f64 / (display_dims.1.saturating_sub(1).max(1)) as f64).clamp(0.0, 1.0);
            let moved = last_mouse
                .map(|(px, py)| (nx - px).abs() > 0.001 || (ny - py).abs() > 0.001)
                .unwrap_or(true);
            if moved {
                connection.send_input(InputEvent::MouseMove { x: nx, y: ny });
                last_mouse = Some((nx, ny));
            }
        }
        let buttons = [
            window.get_mouse_down(MouseButton::Left),
            window.get_mouse_down(MouseButton::Middle),
            window.get_mouse_down(MouseButton::Right),
        ];
        for i in 0..3 {
            if buttons[i] != last_buttons[i] {
                connection.send_input(InputEvent::MouseButton {
                    button: button_codes[i],
                    down: buttons[i],
                });
                last_buttons[i] = buttons[i];
            }
        }
        if let Some((dx, dy)) = window.get_scroll_wheel() {
            if dx.abs() > f32::EPSILON || dy.abs() > f32::EPSILON {
                // minifb 的 X11 后端在 Button4/5 的按下与抬起时都会累计，一次滚轮格
                // 会得到 ±2；这里除以 2 还原成 1 格，正值向上与被控端约定一致。
                connection.send_input(InputEvent::Wheel {
                    dx: dx as f64 / 2.0,
                    dy: dy as f64 / 2.0,
                });
            }
        }

        // 键盘：比较当前按下集合与上一帧，得到按下/抬起边沿。
        let mut current_keys: Vec<Key> = window.get_keys();
        current_keys.sort();
        let current_set: HashSet<Key> = current_keys.iter().copied().collect();
        for key in current_keys {
            if !last_keys.contains(&key) {
                if let Some(keysym) = key_to_keysym(key) {
                    connection.send_input(InputEvent::Key { keysym, down: true });
                }
            }
        }
        for key in last_keys.difference(&current_set) {
            if let Some(keysym) = key_to_keysym(*key) {
                connection.send_input(InputEvent::Key {
                    keysym,
                    down: false,
                });
            }
        }
        last_keys = current_set;
    }

    // 窗口关闭前释放仍按下的按键和鼠标键，避免被控端卡键。
    for key in last_keys {
        if let Some(keysym) = key_to_keysym(key) {
            connection.send_input(InputEvent::Key {
                keysym,
                down: false,
            });
        }
    }
    for (i, down) in last_buttons.iter().enumerate() {
        if *down {
            connection.send_input(InputEvent::MouseButton {
                button: button_codes[i],
                down: false,
            });
        }
    }
    connection.close().await;
    Ok(())
}

fn rgb_to_u32(data: &[u8]) -> Vec<u32> {
    data.as_chunks::<3>()
        .0
        .iter()
        .map(|px| ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | px[2] as u32)
        .collect()
}

fn blit_scaled(src: &[u32], src_dims: (usize, usize), dst: &mut [u32], dst_dims: (usize, usize)) {
    let (sw, sh) = src_dims;
    let (dw, dh) = dst_dims;
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return;
    }
    if sw == dw && sh == dh {
        dst.copy_from_slice(src);
        return;
    }
    for y in 0..dh {
        let sy = (y * sh / dh).min(sh - 1);
        let src_row = sy * sw;
        let dst_row = y * dw;
        for x in 0..dw {
            let sx = (x * sw / dw).min(sw - 1);
            dst[dst_row + x] = src[src_row + sx];
        }
    }
}
