# mz-linux · 猫爪远程 Linux PC 端（X11 局域网首版）

Linux 端同时支持 **被控端** 与 **主控端**（与 Windows 双角色定位一致）。当前目标是先不依赖 WinUI 3、不依赖 Cloudflare，在局域网内跑通“看到屏幕 + 控制键鼠”的完整闭环。

## 能力

- **被控端 `mz-linux-host`**：启动本地信令网关并注册（`platform=linux`），持续接受主控会话；使用 `x11rb` 截取根窗口，按 `--max-width` 最近邻缩小后 JPEG 编码，按 24 KB 分片经 `control` DataChannel 发送；`frame_ack` 背压，5 秒没有 ack 判定对端断开并回到等待状态；接收鼠标/键盘输入 JSON，经 XTEST 扩展注入。
- **主控端 `mz-linux-controller`**：`minifb`（X11）创建窗口显示远端画面，支持窗口缩放（保持比例填充）、鼠标移动/左中右键/滚轮与键盘（字母、数字、方向键、F1–F15、修饰键、小键盘等）；输入坐标归一化为 0–1，按键发送 X11 keysym。`--headless` 模式不创建窗口，只收帧并保存 JPEG，便于 CI/服务器验证。
- **复用 `mz-lan`**：本地信令网关、`hello` / 注册 / 会话房间 / SDP 交换、WebRTC PeerConnection（纯 host candidate，无 STUN/TURN）；`HostRuntime` 支持连续会话，`ControllerConnection` 在后台任务中处理信令/帧重组/输入发送。

## 运行

前置条件：Linux + X11 会话（`DISPLAY` 可用），X 服务器启用 XTEST 扩展（Xorg/Xvfb 默认具备）。

```bash
# 被控端
cargo run -p mz-linux --bin mz-linux-host -- \
  --bind 0.0.0.0:8080 --device-id MZ-LINUX --name "Linux 工作站" \
  --fps 10 --max-width 1280 --quality 65

# 主控端（图形窗口）
cargo run -p mz-linux --bin mz-linux-controller -- \
  --host <被控端IP> --port 8080 --device-id MZ-LINUX --password <密码>

# 主控端（无窗口验证/保存帧）
cargo run -p mz-linux --bin mz-linux-controller -- \
  --host <被控端IP> --device-id MZ-LINUX --password <密码> \
  --headless --seconds 5 --save-frame /tmp/mz-frame.jpg
```

被控端参数：`--bind`（默认 `0.0.0.0:8080`）、`--device-id`（`MZ-LINUX`）、`--password`（默认随机 6 位并打印）、`--name`、`--fps`（10）、`--max-width`（1280，0 不缩放）、`--quality`（65）。
主控端参数：`--url` 或 `--host`/`--port`、`--device-id`、`--password`、`--name`、`--headless`、`--seconds`、`--save-frame`。

## DataChannel 应用层协议

文本消息（UTF-8 JSON，`t` 字段区分类型）：

| `t` | 方向 | 字段 | 说明 |
| --- | --- | --- | --- |
| `hello` | 被控 → 主控 | `width, height` | 被控屏幕物理尺寸 |
| `frame` | 被控 → 主控 | `seq, width, height, size, chunks` | 一帧 JPEG 的元数据，紧随 `chunks` 个二进制分片 |
| `frame_ack` | 主控 → 被控 | `seq` | 收齐一帧后确认，用于背压与保活 |
| `input` | 主控 → 被控 | `event: {k, ...}` | 见下表 |

二进制分片（12 字节头 + 载荷，载荷最多 24000 字节）：`[4B "MZ\x01\x01"][4B seq BE][2B index BE][2B total BE][JPEG 字节]`。主控端按 `seq` 重组，乱序/重复分片可容忍，切换 `seq` 时丢弃旧帧。

输入事件 `event`：

| `k` | 字段 | 说明 |
| --- | --- | --- |
| `mouse_move` | `x, y` | 相对被控屏幕的 0–1 归一化坐标 |
| `mouse_button` | `button, down` | X11 按钮号：1 左键、2 中键、3 右键 |
| `wheel` | `dx, dy` | 滚轮格数；`dy>0` 向上，`dx>0` 向右（被控端转成按钮 4/5/6/7） |
| `key` | `keysym, down` | X11 keysym（如 `0x0061` = `a`，`0xffe3` = Control_L）；被控端按当前键盘映射转 keycode |

## Xvfb 端到端验证（2026-12-23）

- 环境：两个独立 Xvfb 显示（被控 `:100` 1280×720 + 测试桌面窗口；主控 `:99` 1920×1080），主机 `172.18.104.185:18081`。
- **收帧**：headless 主控 2 秒收到 9–10 帧（debug 构建约 5 fps）；release 构建 6 秒收到 **60 帧（稳定 10 fps，达到 `--fps 10` 目标，每帧 1280×720 JPEG 约 30 KB）**；保存的 JPEG 经查看确认与被控桌面一致。
- **主控窗口**：`minifb` 窗口 1280×720 正确显示远端画面。
- **输入**：主控窗口内鼠标移动到局部 `(600,360)` → 被控端指针位于 `(600,360)`；按住左键 0.6s → 被控端 Tk 测试窗口记录 `press/release num=1`；按住 `a`、`Ctrl+C` → 被控端记录 `a` 与 `Control_L + c (state=4)`；滚轮按钮 4/5 → 被控端各记录一次按钮 4/5 点击（已修正 X11 按下+抬起重复累计，release GUI 复测通过）。
- **连续会话**：同一被控进程先后接受 2 次 headless 连接均成功（`lan_flow.rs` 中新增 `host_runtime_accepts_two_sessions_in_a_row` 自动化用例守护）；主控进程被 `SIGKILL` 后，被控端在 5 秒 ack 看门狗后结束会话并成功接受新主控连接。

## 当前限制

- 仅支持 X11/Xorg 与 XTEST；Wayland 会话（GNOME/KDE）尚未支持（计划 xdg-desktop-portal ScreenCast + PipeWire + libinput/portal RemoteDesktop）。
- 仍是明文 `ws://` 与自动确认、单会话（同一时刻一个主控），尚未接入 WSS/TLS 与确认弹窗/SAS。
- 画面走 JPEG + DataChannel（便于 PoC），尚未切换到 H.264 视频轨 / 硬件编解码；当前帧率与码率控制较粗（`--fps` + `frame_ack` 背压）。
- 无多显示器选择、剪贴板、文件传输、音频、输入法/Unicode 文本与自动按键重复（按住键依赖主控窗口采集到重复按压）。
- 主控 GUI 基于 `minifb`（X11 位图窗口），后续可替换为 Tauri/egui/GTK4 等更完整的 PC 壳。
