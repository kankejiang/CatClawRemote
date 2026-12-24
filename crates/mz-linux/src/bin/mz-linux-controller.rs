//! 猫爪远程 · Linux 主控端（局域网直连）。
//!
//! 默认打开 minifb 窗口显示被控端画面并转发鼠标/键盘输入；
//! `--headless --seconds N [--save-frame 路径]` 用于无桌面环境的自动化验证。

use anyhow::{anyhow, bail, Context, Result};
use minifb::{Key, MouseButton, MouseMode, Window, WindowOptions};
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_linux::{
    key_to_keysym, ControllerConnection, ControllerStats, InputEvent, LinuxControllerOptions,
    ReceivedFrame,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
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
    video: bool,
    identity_path: Option<PathBuf>,
    pairing_path: Option<PathBuf>,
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
    let identity = match &cli.identity_path {
        Some(path) => Some(Arc::new(
            DeviceIdentity::load_or_create(path).context("加载或创建主控端设备身份失败")?,
        )),
        None => None,
    };
    let pairing = match &cli.pairing_path {
        Some(path) => Some(PairingStore::open(path).context("加载主控端配对记录失败")?),
        None => None,
    };
    let options = LinuxControllerOptions {
        ws_url,
        device_id: cli.device_id.clone(),
        password: cli
            .password
            .clone()
            .ok_or_else(|| anyhow!("缺少 --code（连接码）"))?,
        controller_name: cli.name.clone(),
        video: cli.video,
        identity,
        pairing,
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
        name: "Linux 主控端".to_string(),
        seconds: 5,
        video: true,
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
            "--host" | "--ip" => cli.host = Some(next("--host")?),
            "--port" => cli.port = next("--port")?.parse()?,
            "--device-id" => cli.device_id = next("--device-id")?,
            "--password" | "--code" => cli.password = Some(next("--code")?),
            "--name" => cli.name = next("--name")?,
            "--headless" => cli.headless = true,
            "--seconds" => cli.seconds = next("--seconds")?.parse()?,
            "--save-frame" => cli.save_frame = Some(PathBuf::from(next("--save-frame")?)),
            "--no-video" => cli.video = false,
            "--identity" => cli.identity_path = Some(PathBuf::from(next("--identity")?)),
            "--pairing" => cli.pairing_path = Some(PathBuf::from(next("--pairing")?)),
            "-h" | "--help" => {
                println!(
                    "用法: mz-linux-controller --host <IP> [--port 8080] --code 123456 [--name 名称] [--no-video] [--identity 身份文件] [--pairing 配对记录文件]"
                );
                println!("      mz-linux-controller --url ws://<IP>:<端口>/ws --code 123456 [--device-id 可选设备码]");
                println!("      mz-linux-controller --host <IP> [--port 8080] --code 123456 --headless --seconds 5 [--save-frame frame.jpg] [--no-video]");
                println!(
                    "图形界面需要 X11/Xorg 会话（DISPLAY 可用）；主控端按键通过 X11 keysym 发送。"
                );
                println!("默认 offer 携带 recvonly 视频段，优先接收 H.264 视频轨（OpenH264 解码）并回退 JPEG；--no-video 仅用 JPEG DataChannel。");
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
    let mut stats_rx = connection.stats();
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
                            let source = if frame.is_video() { "H.264 视频轨" } else { "JPEG DataChannel" };
                            let image = frame.to_rgb().context("首帧解码失败")?;
                            println!(
                                "首帧 seq={} 来源={} 解码尺寸={}x{} 载荷={} 字节",
                                frame.seq,
                                source,
                                image.width,
                                image.height,
                                frame.encoded_size()
                            );
                        }
                        last_frame = Some(frame);
                    }
                }
            }
            changed = stats_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let _ = stats_rx.borrow_and_update();
            }
        }
    }

    let stats = *stats_rx.borrow();
    println!(
        "HUD 统计: 模式={} fps≈{:.1} kbps≈{} rtt≈{}ms 总帧数={}",
        if stats.video { "H.264" } else { "JPEG" },
        stats.fps,
        stats.kbps,
        stats.rtt_ms,
        stats.frames
    );
    connection.close().await;
    if frame_count == 0 {
        bail!("在 {seconds} 秒内未收到任何画面帧");
    }
    println!("headless 验证完成: 共收到 {frame_count} 帧");
    if let Some(path) = save_frame {
        let frame = last_frame.ok_or_else(|| anyhow!("没有可保存的帧"))?;
        let jpeg = frame.encode_jpeg(85)?;
        std::fs::write(path, jpeg).context("保存帧失败")?;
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
    let mut stats_rx = connection.stats();
    let first = wait_first_frame(&mut frames, Duration::from_secs(15)).await?;
    let first_seq = first.seq;
    let first_is_video = first.is_video();
    let first_source = if first_is_video {
        "H.264 视频轨"
    } else {
        "JPEG DataChannel"
    };
    let first_image = tokio::task::spawn_blocking(move || first.to_rgb()).await??;
    println!(
        "首帧已解码: 来源={} {}x{}",
        first_source, first_image.width, first_image.height
    );
    let mut remote_dims = (first_image.width as usize, first_image.height as usize);
    let mut remote_buf = rgb_to_u32(&first_image.data);
    let mut current_seq = first_seq;
    let mut current_stats = ControllerStats {
        video: first_is_video,
        ..ControllerStats::default()
    };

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
                    let frame_clone = frame.clone();
                    match tokio::task::spawn_blocking(move || frame_clone.to_rgb()).await {
                        Ok(Ok(image)) => {
                            remote_dims = (image.width as usize, image.height as usize);
                            remote_buf = rgb_to_u32(&image.data);
                            current_seq = seq;
                        }
                        Ok(Err(err)) => tracing::warn!(%err, seq, "解码远端帧失败"),
                        Err(err) => tracing::warn!(%err, "远端帧解码任务异常"),
                    }
                }
            }
        }
        if stats_rx.has_changed().unwrap_or(false) {
            current_stats = *stats_rx.borrow_and_update();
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
        draw_hud(&mut display_buf, display_dims, current_stats);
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

/// 在显示缓冲左上角绘制 HUD 文本（`H264 10FPS 726KBPS 2MS`）。
fn draw_hud(buf: &mut [u32], dims: (usize, usize), stats: ControllerStats) {
    let (dw, dh) = dims;
    if dw < 16 || dh < 16 {
        return;
    }
    let text = format!(
        "{} {:.0}FPS {}KBPS {}MS",
        if stats.video { "H264" } else { "JPEG" },
        stats.fps,
        stats.kbps,
        stats.rtt_ms
    );
    let scale = 2usize;
    let char_w = 6 * scale;
    let padding = 5usize;
    let bar_w = (text.chars().count() * char_w + padding * 2).min(dw);
    let bar_h = (7 * scale + padding * 2).min(dh);
    for y in 0..bar_h {
        for x in 0..bar_w {
            let idx = y * dw + x;
            let p = buf[idx];
            let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
            let nr = (r * 30) / 100;
            let ng = (g * 30) / 100;
            let nb = (b * 30) / 100;
            buf[idx] = (nr << 16) | (ng << 8) | nb;
        }
    }
    let mut pen_x = padding;
    let pen_y = padding;
    for ch in text.chars() {
        if let Some(rows) = glyph5x7(ch) {
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..5 {
                    if bits & (1 << (4 - col)) != 0 {
                        for sy in 0..scale {
                            for sx in 0..scale {
                                let x = pen_x + col * scale + sx;
                                let y = pen_y + row * scale + sy;
                                if x < bar_w && y < bar_h {
                                    buf[y * dw + x] = 0x00F2F6FF;
                                }
                            }
                        }
                    }
                }
            }
        }
        pen_x += char_w;
        if pen_x >= bar_w {
            break;
        }
    }
}

/// 5×7 点阵字体（仅包含 HUD 所需大写字母与数字）。
fn glyph5x7(ch: char) -> Option<[u8; 7]> {
    let rows = match ch {
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        ' ' => [0; 7],
        _ => return None,
    };
    Some(rows)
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
