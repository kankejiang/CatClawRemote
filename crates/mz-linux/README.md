# mz-linux · 猫爪远程 Linux PC 端（X11 局域网 + H.264 视频轨）

Linux 端同时支持 **被控端** 与 **主控端**（与 Windows 双角色定位一致）。当前目标是先不依赖 Cloudflare，在局域网内跑通“看到屏幕 + 控制键鼠”的完整闭环；PC 正式前端统一为 Flutter Desktop（ADR-0003），本 crate 提供其后端与 `minifb` 过渡调试壳。

## 能力

- **被控端 `mz-linux-host`**：启动本地信令网关并注册（`platform=linux`），持续接受主控会话；使用 `x11rb` 截取根窗口，按 `--max-width` 最近邻缩小并裁剪到 16 像素对齐；主控 offer 含 `m=video` 时创建 **OpenH264** 编码器（BSD-2-Clause，Baseline + ScreenContentRealTime CBR，初始码率按 quality 档位 600 kbps–6 Mbps）经 WebRTC H.264 视频轨发送，并接入 `mz-lan` GCC/TWCC 带宽估计 + RR 丢包/发送阻塞自适应码率（`ENCODER_OPTION_BITRATE` 在线更新，不重建编码器；响应 PLI/FIR 强制 IDR）；主控 offer 无视频或编码器初始化失败时回退 JPEG over DataChannel（24 KB 分片 + `frame_ack` 背压 + 15 秒看门狗，接受迟到 ack）。接收鼠标/键盘输入 JSON 经 XTEST 注入（T4.4：支持 CapsLock/NumLock/小键盘等 keymap 已映射键位；Unicode keysym 与当前 keymap 未覆盖键位如 F13–F24 通过空闲 keycode 在 X 服务器内存中临时映射并经 XTEST 注入，映射保留至下一次不同键位、连接释放时恢复），响应 `ping/pong` 与 `config`（动态调整 fps/max_width/quality）；指定 `--file-dir <目录>` 时创建 `mz_lan::FileReceiver` 并处理 `file` DataChannel 分块（64KB 分块 + SHA-256 校验 + 断点续传，回发 `file_accept`/`file_result`；未启用时对 `file_offer` 回复 `file_reject{reason:"file_transfer_disabled"}`，T4.8）；会话期间通过 X11 `CLIPBOARD` 选区与主控端双向同步剪贴板纯文本（`X11Clipboard` 后台线程 + 隐藏窗口响应 `TARGETS/UTF8_STRING/TEXT/STRING`、250ms 轮询外部选区、日志仅字符数、不落盘，T3.5/T4.4）；指定 `--privacy-screen` 时在会话期间创建全屏 `override_redirect` 黑色覆盖窗口（`LinuxPrivacyScreen`，可选空白光标隐藏本地指针），使本地显示器与主控端远端画面均为黑色，会话结束/异常自动销毁恢复（L9，默认关闭）；指定 `--file-dir` 时默认在每次接收文件前于终端逐文件确认 y/N（`file_confirm` 默认 `true`，与连接确认一致，`--auto-accept` 时默认关闭、`--file-confirm` 可强制；拒绝回复 `FileReject{reason:"user_rejected"}` 且不创建分片，T4.8/L11）。
- **主控端 `mz-linux-controller`**：默认 offer 携带 `recvonly` H.264 视频 transceiver（`LanOfferer::new_with_video`）→ 收到远端轨后用 `rtc::rtp::codec::h264::H264Packet` 解包、按 RTP marker 组装访问单元、`OpenH264` 解码为 RGB（启动/等待关键帧时发 PLI）；`--no-video` 走 JPEG DataChannel 回退。`minifb`（X11）窗口显示远端画面，左上角 HUD 每秒更新 `H264/JPEG fps/kbps/RTT`；每秒经 DataChannel 发送 `Ping` 并由 `Pong` 计算 RTT。采集鼠标移动/左中右键/滚轮与键盘（字母、数字、方向键、F1–F15、修饰键、小键盘等）发回被控端；后台会话结束或 15 秒无新画面自动关闭窗口退出。`--headless` 不创建窗口，只收帧/解码/保存 JPEG 并输出 HUD 统计，便于 CI/服务器验证。
- **复用 `mz-lan`**：本地信令网关、注册、SDP 交换、WebRTC PeerConnection（纯 host candidate，无 STUN/TURN）、GCC/TWCC 发送端拥塞控制、`AdaptiveBitrate` 共享策略、`VideoSampleSender` 视频轨写入；`HostRuntime` 支持连续会话，`ControllerConnection` 在后台任务中处理信令/帧重组或 H.264 解码/输入发送。

## 运行

前置条件：Linux + X11 会话（`DISPLAY` 可用），X 服务器启用 XTEST 扩展（Xorg/Xvfb 默认具备）。

```bash
# 被控端
cargo run -p mz-linux --bin mz-linux-host -- \
  --bind 0.0.0.0:8080 --device-id MZ-LINUX --name "Linux 工作站" \
  --fps 10 --max-width 1280 --quality 65

# 被控端直连 WSS（TLS 自签证书 + SHA-256 指纹固定，供 Flutter 主控「域名/IP 直连」使用）
cargo run -p mz-linux --bin mz-linux-host -- \
  --direct --direct-bind 0.0.0.0:8443 --device-id MZ-LINUX --password 123456 \
  --tls-cert-dir ~/.config/catclaw-remote/direct-tls --tls-san localhost --auto-accept

# 主控端（图形窗口）
cargo run -p mz-linux --bin mz-linux-controller -- \
  --host <被控端IP> --port 8080 --device-id MZ-LINUX --password <密码>

# 主控端（无窗口验证/保存帧）
cargo run -p mz-linux --bin mz-linux-controller -- \
  --host <被控端IP> --device-id MZ-LINUX --password <密码> \
  --headless --seconds 5 --save-frame /tmp/mz-frame.jpg
```

被控端参数：`--bind`（默认 `0.0.0.0:8080`）、`--device-id`（`MZ-LINUX`）、`--password`（默认随机 6 位并打印）、`--name`、`--fps`（10）、`--max-width`（1280，0 不缩放）、`--quality`（65）、`--identity`（设备身份文件，默认 `~/.config/catclaw-remote/identity/device-identity.key`）、`--pairing`（配对记录文件，默认 `~/.config/catclaw-remote/pairing/paired-devices.json`）、`--file-dir <目录>`（启用文件接收并把主控发送的文件保存到该目录，默认关闭；T4.8）、`--file-confirm`（每次接收文件前在终端提示 y/N 逐文件确认；默认与连接确认一致：启用人工确认时开启，`--auto-accept` 时关闭，可显式强制开启；T4.8/L11）、`--direct`（启用直连 WSS 网关，默认监听 `0.0.0.0:8443`，TLS 自签证书 + 主控端 SHA-256 指纹固定；等价 `HostRuntime::start_direct`）、`--direct-bind`、`--tls-cert-dir`（默认 `$XDG_CONFIG_HOME/catclaw-remote/direct-tls` 或 `~/.config/catclaw-remote/direct-tls`）、`--tls-san`（可重复添加证书 SAN 域名/IP）、`--privacy-screen`（会话期间在本地 X11 屏幕显示全屏黑屏，会话结束自动关闭，默认关闭；L9）、`--auto-accept`（跳过终端 y/N 确认，仅测试/受信环境）。启用 `--direct` 时启动打印 `直连 WSS: wss://<IP>:<端口>/ws` 与 `TLS 证书 SHA-256 指纹: <hex>` 供主控端核对；启用 `--file-dir` 时启动打印 `文件接收已启用（64KB 分块 + SHA-256 校验 + 断点续传） dir=<目录>`。
主控端参数：`--url` 或 `--host`/`--port`、`--device-id`、`--password`、`--name`、`--headless`、`--seconds`、`--save-frame`、`--no-video`（仅用 JPEG DataChannel，不协商 H.264 视频轨）、`--identity`（设备身份文件）、`--pairing`（配对记录文件）。

被控端确认（T6.3）：`mz-linux-host` 默认对每个主控连接请求在终端打印主控名称/平台/公钥短标识与一次性密码校验状态并读取 `[y/N]`（`y`/`yes` 接受，其他/EOF 拒绝 `user_rejected`）；会话进行中由 `reject_new_requests_while_busy` 并行响应新请求为 `busy`；`--auto-accept` 用于自动化测试。一次性密码错误返回 `bad_password`，同一主控连接连续 5 次失败进入指数退避并返回 `rate_limited`。

安全握手（T6.1/T6.2）：两端首次启动生成并持久化 Ed25519 设备身份（32 字节种子 Base64，Unix 0600）；`hello`/`connect_request` 携带真实公钥，`offer`/`answer` 对 SDP DTLS 指纹签名（`ed25519:<Base64>`，消息 `mz-fingerprint-v1|<session_id>|<offer|answer>|<指纹>`），对端用 `session_started.peer.pubkey` 验签，失败发送 `fingerprint_verify_failed` 并拒绝会话；双方按协议 §3 计算 6 位 SAS 并记录日志。配对记录（`mz-core::pairing::PairingStore`，`paired-devices.json`）按对端公钥保存 `first_sas/last_sas/paired_at_ms/last_seen_at_ms`：首次配对成功握手后写入，后续会话标记 `peer_trusted=true`（日志 `已配对设备`）并仅更新 `last_sas`；Linux 实测首轮 SAS `482758` 双端配对记录落盘、第二轮 SAS `770163` 双端 `peer_trusted=true` 且 `first_sas` 保持 `482758`。

安全与防诈骗（T6.4/T6.5）：启动时打印防诈骗提示与明文 `ws://` 安全告警；被控端确认提示包含防诈骗提醒；`LinuxHostOptions` / `LinuxControllerOptions` 的 `Debug` 将 `password` 脱敏为 `<redacted>`；输入事件日志仅记录 `event.kind()`，未知控制消息只记录 `kind`；威胁建模与隐私说明见 `docs/security-review.md`、`docs/privacy.md`。

## 媒体与 DataChannel 应用层协议

默认视频走 WebRTC H.264 视频轨（SDP 协商 H.264 + `transport-cc`，媒体经 DTLS-SRTP）；同一 `control` DataChannel 承载以下 UTF-8 JSON 文本消息（`t` 字段区分类型）：

| `t` | 方向 | 字段 | 说明 |
| --- | --- | --- | --- |
| `hello` | 被控 → 主控 | `width, height` | 被控屏幕物理尺寸 |
| `frame` | 被控 → 主控 | `seq, width, height, size, chunks` | JPEG 回退路径：一帧 JPEG 的元数据，紧随 `chunks` 个二进制分片 |
| `frame_ack` | 主控 → 被控 | `seq` | JPEG 回退路径：收齐一帧后确认，用于背压与保活 |
| `config` | 主控 → 被控 | `fps?, max_width?, quality?` | 动态调整串流参数；H.264 路径重建编码器并重置自适应状态 |
| `ping` / `pong` | 主控 ↔ 被控 | `ts` | 主控每秒发送，被控回显，用于 RTT HUD |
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

## LX-9 H.264 视频轨验证（2026-12-24）

- 单测：`cargo test -p mz-linux --release` 5 passed（`h264` 编码/解码/动态码率/关键帧/尺寸对齐 2 项 + keymap 2 项 + T6.5 `linux_options_debug_redacts_password` 1 项）；`cargo build -p mz-linux --release` 成功；新增依赖 `openh264`/`openh264-sys2` 0.9.10（BSD-2-Clause，源码构建）与 `rtc` 0.21.5。
- 环境：Debian 10.0.0.108，Xvfb `:97` 1280×720（`xsetroot #17304f` + `xclock -digital` + `xeyes` + `xlogo`）作为被控源桌面；Xvfb `:98` 运行主控 GUI。被控端 `mz-linux-host --bind 0.0.0.0:18080 --device-id MZ-LX9 --password 123456 --fps 10 --max-width 1280 --quality 65`。
- H.264 主路径（headless 6 秒）：host 日志 `offer 含视频媒体段，启用 H.264 视频发送轨 initial_bitrate=2600000` → `Linux H.264 视频轨已就绪（OpenH264） width=1280 height=720 fps=10 bitrate=2600000 payload_type=102` → `已发送首帧 Linux H.264 视频（含 SPS/PPS/IDR）bytes=12590` → `收到主控端 RTCP PLI/FIR 关键帧请求` → `收到 TWCC/GCC 带宽估计，启用 Linux H.264 码率自适应 target_bps=2640329 twcc_feedback_packets=1`；主控日志 `收到被控端视频轨，开始 H.264 解码`、`首帧 seq=1 来源=H.264 视频轨 解码尺寸=1280x720 载荷=12590 字节`、`HUD 统计: 模式=H.264 fps≈10.0 kbps≈3 rtt≈0ms 总帧数=50`、`headless 验证完成: 共收到 60 帧`，保存帧与源桌面一致。
- JPEG 回退（`--no-video` 3 秒）：host 日志 `被控端 DataChannel 已打开，开始推送 JPEG 屏幕画面`；主控 `首帧 seq=1 来源=JPEG DataChannel 解码尺寸=1280x720 载荷=32697 字节`、`HUD 统计: 模式=JPEG fps≈10.0 kbps≈2615 rtt≈0ms 总帧数=20`、共 30 帧。
- GUI 与输入：`:98` 主控窗口显示 OpenH264 解码画面，左上角 HUD 截图 `H264 10FPS 104KBPS 0MS`；`xdotool` 移动鼠标并按住左/右键 250ms，host DEBUG 记录 `已应用远端输入事件 MouseMove { x: 0.50039, y: 0.50069 }`、`MouseMove { x: 0.39093, y: 0.41725 }`、`MouseButton { button: 1, down: true/false }`、`MouseButton { button: 3, down: true/false }`。
- 截图与完整日志：`docs/screenshots/linux-h264/`（`linux-x11-source.png`、`linux-h264-decoded-frame.jpg`、`linux-controller-hud.png`、`verification.txt`）。
- 说明：OpenH264 在 `ScreenContentRealTime` 模式下自动关闭 AdaptiveQuant/BackgroundDetection 并打印两条 Warning（预期）；静态测试画面下 P 帧仅 39 B，码率极低，移动鼠标后约 104 kbps。

## Linux 隐私屏验证（L9，2026-12-24）

- 新增 `privacy.rs`（`LinuxPrivacyScreen`，`lib.rs` 导出）：
  * `start()`：连接 `$DISPLAY`，在根窗口创建全屏（屏幕宽高）`override_redirect` 黑色窗口（`background_pixel` 为屏幕黑色像素、`StackMode::ABOVE` 置顶并 `sync()`），尝试 `cursor` 字体 1×1 空白 glyph cursor 隐藏本地指针（失败忽略）；
  * `Drop`：销毁窗口并 `sync()` 恢复桌面，日志 `隐私屏已关闭`；`is_active()`/`window_id()` 供诊断测试；
  * `LinuxHostOptions.privacy_screen: bool`（默认 `false`，`Debug` 输出）；`handle_session` 会话建立时按需创建（失败 warn 降级），会话结束/异常随作用域 `Drop` 关闭；`mz-linux-host --privacy-screen` 开启并在启动横幅打印状态。
- 测试：`privacy::tests::privacy_screen_blanks_capture_and_restores_when_display_available`（X11 可用时铺白色全屏测试窗口，断言开启前非黑、生效期间全部像素 `[0,0,0]`、`Drop` 后恢复非黑）；Debian `DISPLAY=:96 cargo test -p mz-linux --lib` **9 passed**。
- Debian 双 Xvfb 真实端到端：被控 `:97`（1280×720，`xsetroot #17304f` + `xclock`/`xeyes`/`xlogo`），host `--privacy-screen --auto-accept`；主控 Flutter `mz_desktop` 连接后，host 根窗口灰度均值 `0.306063 → 0 → 0.306063`（会话前/会话中/断开后），主控端远端画面全黑且保留 `Rust FFI · RGBA 纹理 #78 · 1280×720` 徽标，host 日志 `隐私屏已开启... width=1280 height=720` → `隐私屏已关闭` → `会话结束，等待下一个主控端连接`；详见 `docs/screenshots/linux-privacy-screen/verification.txt`。
- 限制：仅 X11/Xorg（Wayland 随 LX-8）；覆盖窗口未 grab 本地输入（本地键鼠仍可操作底层桌面）；本地指针隐藏依赖 `cursor` 字体（缺失时仍黑屏但不隐藏）；仅覆盖当前 `$DISPLAY` 默认屏幕；创建失败仅 warn 降级无隐私屏会话。

## 文件传输逐文件确认验证（T4.8/L11，2026-12-24）

- 实现：`LinuxHostOptions.file_confirm`（默认 `true`，`Debug` 输出）与 `mz-linux-host --file-confirm`（默认跟随连接人工确认开关：正常启动开启、`--auto-accept` 默认关闭、`--file-confirm` 可在 `--auto-accept` 下强制开启）；`handle_session` 对 `validate_file_offer` 通过且当前无活动接收的 `FileOffer` 调用 `mz_lan::prompt_file_confirmation(name, size).await`，拒绝时记录 `用户拒绝接收远端文件` 并回复 `ControlMessage::FileReject { id, reason: "user_rejected" }`，不调用 `FileReceiver::on_control`（不创建分片/目标文件）；发送端 `describe_file_reject` 映射为 `接收端用户拒绝接收文件（user_rejected）`。
- 测试：`mz-lan` 新增 `parses_file_confirmation_answers` 与 `user_rejected` 原因映射断言（Windows `mz-lan` **27 passed**）；Debian `mz-linux-host` 与 `flutter build linux --debug` 构建成功。
- Debian 双 Xvfb + Python `pty` 真实端到端：host `--auto-accept --file-confirm --file-dir /tmp/t445_recv`，启动横幅 `文件接收确认: 逐文件终端确认（输入 y 接收，其他拒绝）`；发送 `t445_deny.txt` 终端回答 `n` → `已拒绝文件接收请求：t445_deny.txt`、host 日志 `用户拒绝接收远端文件 kind="file_offer"`、主控端 `失败 / 发送文件失败: 接收端用户拒绝接收文件（user_rejected）`、接收目录为空；发送 `t445_allow.txt` 回答 `y` → `已接受文件接收请求：t445_allow.txt（51 字节）`、主控端 `已完成 51 B · 1 个分块 · SHA-256 d91b01c1…`，接收端 `/tmp/t445_recv/t445_allow.txt` SHA-256 与源一致；详见 `docs/screenshots/desktop-file-confirm/verification.txt`。
- 限制：提示通过 `spawn_blocking` 同步读取终端一行，等待确认期间会话循环暂停（画面与控制消息暂不处理），EOF/空行视为拒绝；仅终端形态被控端确认，GUI 弹窗与文件回传待后续。

## 当前限制

- 仅支持 X11/Xorg 与 XTEST；Wayland 会话（GNOME/KDE）尚未支持（计划 xdg-desktop-portal ScreenCast + PipeWire + libinput/portal RemoteDesktop）。
- 局域网模式仍为明文 `ws://`（仅隔离/受信网络，启动时打印安全警告）与单会话（同一时刻一个主控）；直连模式可通过 `--direct` 启用 WSS/TLS（自签证书 + 主控端 SHA-256 指纹固定，T4.3）；图形确认弹窗尚未接入（当前为终端 `[y/N]` 交互确认，`--auto-accept` 可关闭；Flutter Desktop 图形弹窗待 FFI 接入）；SAS 6 位码计算与配对记录（`--pairing` / `paired-devices.json`）已接入（T6.1/T6.2），Linux 命令行端自动记录（控制台打印 SAS），Android 端首次配对需用户确认；密码错误退避与 `busy` 拒绝已联调（T6.3）。
- 视频使用 OpenH264 **软件**编解码（未接 VAAPI/硬件编码）；JPEG over DataChannel 保留为旧主控/`--no-video` 回退；码率自适应使用共享 `mz-lan::AdaptiveBitrate`（TWCC/GCC + RR 丢包 + 发送阻塞）。
- 无多显示器选择、音频与自动按键重复（按住键依赖主控窗口采集到重复按压）；输入法组合输入未支持，Unicode/扩展键位（CapsLock/NumLock/小键盘/F13–F24）已通过 X11 空闲 keycode 临时映射接入（T4.4）；文件接收需 `--file-dir` 显式启用（T4.8，仅接收、含接收前磁盘空间预检 `insufficient_space` 拒绝、无被控端主动发送/逐文件确认；PC 主控端图形文件选择器已于 10.42 接入；Linux 被控端文件接收经 Debian 双 Xvfb 端到端验证，记录见 `docs/screenshots/desktop-file-transfer/verification.txt` 与 `docs/screenshots/desktop-file-space/verification.txt`）；剪贴板纯文本双向同步已支持 X11 `CLIPBOARD` 选区（T3.5/T4.4，仅请求 `UTF8_STRING`、不支持 `INCR` 大文本，Wayland 未验证；经 Debian 双 Xvfb + xclip 端到端验证，记录见 `docs/screenshots/desktop-clipboard/verification.txt`）；隐私屏（L9）仅支持 X11/Xorg 且默认关闭（`--privacy-screen`）：会话期间全屏黑色覆盖窗口，未 grab 本地输入，本地指针隐藏依赖 `cursor` 字体（best-effort），仅覆盖当前默认屏幕，Wayland/多屏幕待后续（经 Debian 双 Xvfb 端到端验证，记录见 `docs/screenshots/linux-privacy-screen/verification.txt`）；文件传输逐文件确认为终端 y/N（`file_confirm` 默认随连接人工确认开启、`--auto-accept` 默认关闭、`--file-confirm` 可强制），等待确认期间暂停会话循环，GUI 弹窗待后续（记录见 `docs/screenshots/desktop-file-confirm/verification.txt`）。
- 输入状态按帧轮询采样，短于约一帧（~16 ms）的瞬时按下+抬起可能漏采；JPEG 回退路径保活依赖 `frame_ack` 与画面空闲检测，H.264 路径依赖 PeerConnection 状态与 DataChannel `ping/pong`。
- 主控 GUI 目前基于 `minifb`（X11 位图窗口），属于过渡调试壳；正式 PC 壳由 `apps/desktop` 的 Flutter Desktop 前端替代（ADR-0003），`minifb` 保留用于无桌面/CI 验证。
