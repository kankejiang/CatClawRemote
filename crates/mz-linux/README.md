# mz-linux · 猫爪远程 Linux PC 端（X11 局域网首版）

Linux 端同时支持 **被控端** 与 **主控端**（与 Windows 双角色定位一致）。当前目标是先不依赖 Cloudflare，在局域网内跑通“看到屏幕 + 控制键鼠”的完整闭环；PC 正式前端统一为 Flutter Desktop（ADR-0003），本 crate 提供其后端与 `minifb` 过渡调试壳。

## 能力

- **被控端 `mz-linux-host`**：启动本地信令网关并注册（`platform=linux`），持续接受主控会话；使用 `x11rb` 截取根窗口，按 `--max-width` 最近邻缩小后 JPEG 编码，按 24 KB 分片经 `control` DataChannel 发送；`frame_ack` 背压，15 秒没有收到新 ack 判定对端断开并回到等待状态；接受 `last_acked < seq <= last_sent` 的迟到 ack，避免丢包时确认序号错位导致误判。接收鼠标/键盘输入 JSON，经 XTEST 扩展注入。
- **主控端 `mz-linux-controller`**：`minifb`（X11）创建窗口显示远端画面，支持窗口缩放（保持比例填充）、鼠标移动/左中右键/滚轮与键盘（字母、数字、方向键、F1–F15、修饰键、小键盘等）；输入坐标归一化为 0–1，按键发送 X11 keysym；后台会话结束或 15 秒无新画面时自动关闭窗口退出，避免对端断线后窗口假死。`--headless` 模式不创建窗口，只收帧并保存 JPEG，便于 CI/服务器验证。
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

## 跨机局域网实测（2026-12-23，10.0.0.108 ↔ 10.0.0.100）

- 环境：`10.0.0.108`（Debian 13 LXC 容器，PVE 宿主即 `10.0.0.100`），两端均为 X11/Xvfb，跨机仅走 IPv4（108 无全局 IPv6 对端）。
- **真实桌面采集**：108 真实 Xorg `:0`（3200×1440）作为被控端 → 100 headless 主控，6 秒收到 **60 帧（10 fps）**，`--max-width 1280` 缩放后 JPEG 约 169 KB，保存帧确认为 108 真实桌面。
- **双向 GUI 互控**：
  - 108 被控（Xvfb `:100`，`xev` 窗口）→ 100 主控（Xvfb `:99`，`minifb` 窗口）：主控 1 秒内出现远端画面（窗口截图确认 960×540 缩放的 `xev` 白窗居中显示）；在 100 向主控窗口注入鼠标移动×2、左键按下/释放、`b` 按下/释放、滚轮 1 格，108 `xev` 记录到 `MotionNotify`、`ButtonPress/Release button 1`、`KeyPress/Release keysym 0x62 (b)`、`ButtonPress/Release button 5`，被控端日志确认全部输入已应用。
  - 100 被控（Xvfb `:98`，`xev` 窗口）→ 108 主控（Xvfb `:101`，`minifb` 窗口）：窗口 1 秒出现；108 注入鼠标移动×2、左键、`c`、滚轮 1 格，100 `xev` 记录到 `MotionNotify`、`button 1`、`keysym 0x63 (c)`、`button 4`。证明两端可互为主控/被控。
- **断线检测**：主控端在远端会话结束或 15 秒无新帧后自动关闭窗口并退出进程（实测日志 `长时间未收到被控端画面，判定连接已断开，关闭窗口。` → 窗口消失）；被控端在 15 秒无新 ack 后结束会话并回到等待状态，可接受下一主控连接。
- **本轮修复的问题**：
  1. `frame_ack` 原先要求严格等于当前 `awaiting_ack` 序号，一帧 ack 迟到后会永久错位并触发 5 秒看门狗误杀；改为记录 `last_sent_seq` / `last_acked_seq`，接受任意更新的迟到 ack。
  2. ack 看门狗由 5 秒放宽至 15 秒，容忍丢包下 SCTP 重传指数退避。
  3. 主控 GUI 增加会话存活信号与 15 秒画面空闲上限，修复对端断开后窗口冻结不退出。
- **测试环境备注**：测试期间 `100 → 108` 方向存在约 12%–20% 丢包（ICMP 实测，反向 0%，疑似 PVE 防火墙网桥端口 `fwpr108p0`），会话偶有重新传导致的帧超时但可继续工作；真实局域网应无此现象。测试用 `xdotool` 注入按键/点击需按住 ≥150 ms（`minifb` 按帧轮询状态，同一帧内按下+抬起会被漏采；真人按键不受影响）。

## 当前限制

- 仅支持 X11/Xorg 与 XTEST；Wayland 会话（GNOME/KDE）尚未支持（计划 xdg-desktop-portal ScreenCast + PipeWire + libinput/portal RemoteDesktop）。
- 仍是明文 `ws://` 与自动确认、单会话（同一时刻一个主控），尚未接入 WSS/TLS 与确认弹窗/SAS。
- 画面走 JPEG + DataChannel（便于 PoC），尚未切换到 H.264 视频轨 / 硬件编解码；当前帧率与码率控制较粗（`--fps` + `frame_ack` 背压）。
- 无多显示器选择、剪贴板、文件传输、音频、输入法/Unicode 文本与自动按键重复（按住键依赖主控窗口采集到重复按压）。
- 输入状态按帧轮询采样，短于约一帧（~16 ms）的瞬时按下+抬起可能漏采；会话保活依赖 `frame_ack` 与画面空闲检测，尚未引入独立应用层心跳。
- 主控 GUI 目前基于 `minifb`（X11 位图窗口），属于过渡调试壳；正式 PC 壳由 `apps/desktop` 的 Flutter Desktop 前端替代（ADR-0003），`minifb` 保留用于无桌面/CI 验证。
