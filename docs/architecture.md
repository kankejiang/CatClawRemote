# 猫爪远程 · 总体架构

> 状态：v0.5（2026-12-24，含 Linux PC 端首版、局域网 PoC、PC 端 Flutter Desktop + Rust 决策、T6.1–T6.5 安全评审/隐私/防诈骗合规、T3.11 DDNS 更新器与 T1.8 ACME 证书签发/续期）· 适用范围：Linux / Windows 双角色 PC + Android 主控 · 许可：MIT

## 1. 目标与边界

### 1.1 目标

- **PC 双角色（Windows / Linux）**：同一个客户端既可被控，也可作为主控端；PC 端统一采用 **Flutter Desktop 前端 + Rust 后端**（ADR-0003）。当前先用 Linux X11 纯 Rust 客户端验证完整闭环（被控 + 主控），Windows 复用同一套 Rust 核心与 LAN 会话层，正式界面由 `apps/desktop` 的 Flutter 工程提供。
- **Android 仅主控**：手机控制 Windows，不做 Android 被控端。
- **无公网 IP 可用**：家庭宽带、公司内网、4G/5G 网络下均可建立连接。
- **IPv4/IPv6 双栈**：同一会话同时收集并尝试 IPv4、IPv6 候选；支持域名访问（A + AAAA）。
- **可选的域名直连与 DDNS**：不依赖 Cloudflare 信令时，主控端可用域名/IP 直连被控端；被控端可选内置 DDNS 更新器。
- **配置简单**：被控端安装后只需把设备码 + 密码/二维码给对方；主控端输入设备码或扫码。
- **低延迟**：优先 UDP P2P 直连；直连失败才走 TURN。
- **端到端加密**：媒体与数据在两端之间加密，信令服务器与 TURN 都无法解密内容。
- **MIT 协议**：仓库内代码与新增依赖均满足 MIT 兼容要求。

### 1.2 MVP 非目标

- Android 被控端、iOS、macOS、Web 客户端（Wayland 桌面捕获在 Linux 端后续任务中补齐）
- 4K/144Hz、游戏级手柄、远程打印、远程摄像头
- 账号云同步、企业设备管理后台（P2 之后）
- 保证任意 NAT 组合都能直连（打洞失败必须接受中继）

## 2. 角色与组件

```
┌──────────────────── PC 客户端（Windows 10/11 / Linux）─────────────────┐
│  Flutter Desktop UI (Dart，apps/desktop)                               │
│   ├─ 主控窗口：设备码/扫码、画面纹理、键鼠/触控、文件面板                │
│   ├─ 被控设置：设备码、一次性密码、确认弹窗、权限                       │
│   └─ Rust Backend（复用 crates，经 flutter_rust_bridge FFI 调用）       │
│        ├─ Windows 捕获：Windows.Graphics.Capture (WGC)                 │
│        ├─ Linux 捕获：X11 (x11rb) / 后续 PipeWire                       │
│        ├─ 编码：Media Foundation H.264 硬编 MFT（Linux 用 OpenH264）  │
│        ├─ 输入：SendInput (windows-rs) / XTEST                          │
│        ├─ WebRTC：webrtc-rs（ICE/DTLS/SRTP/DataChannel）               │
│        └─ 解码/渲染：D3D11VA / 共享纹理 → Flutter 纹理（Linux 回退软件纹理）│
│  被控端形态（P2）：Windows Service (SYSTEM) + 每个登录会话一个 Agent   │
└───────────────────────────────────────────────────────────────────────┘
┌──────────────────────────── Android 8+ ───────────────────────────────┐
│  Kotlin + Jetpack Compose                                             │
│   ├─ 连接页：设备码 / 扫码 / 历史记录                                  │
│   ├─ 控制页：SurfaceView 渲染、触控板/直接触控/手势、虚拟键盘、快捷键栏 │
│   └─ WebRTC Android SDK（ICE/DTLS/SRTP/解码）+ 信令 WebSocket 客户端   │
└───────────────────────────────────────────────────────────────────────┘
┌──────────────────────────── 服务端/基础设施 ──────────────────────────┐
│  Rust 信令服务（axum + WebSocket）← Cloudflare Tunnel（Named Tunnel）  │
│  STUN：stun.cloudflare.com:3478（免费）或自建                          │
│  TURN：Cloudflare Realtime TURN 或自建 coturn（短期凭证由信令下发）     │
└───────────────────────────────────────────────────────────────────────┘
```

## 3. 网络与连接流程

### 3.1 职责边界（重点）

| 步骤 | 协议/组件 | 是否经过 Cloudflare Tunnel | 说明 |
| --- | --- | --- | --- |
| 设备上线与鉴权 | WSS 443 → Tunnel → Rust 信令 | 是 | 设备注册、在线状态、身份校验 |
| 地址发现 | STUN Binding | 否 | 获取本机公网映射 `IP:port`（srflx） |
| 信令交换 | WSS → Tunnel → Rust 信令 | 是 | SDP、ICE candidate、TURN 凭证、配对确认 |
| 媒体/输入 | WebRTC UDP + DTLS-SRTP | **否** | 视频、音频、键鼠、剪贴板、文件 |
| 直连失败兜底 | TURN（UDP/TCP/TLS 443） | **否** | 中继加密后的媒体流 |

> Cloudflare Tunnel 只承载信令，不承载音视频；Tunnel 本身不是 STUN，也不能发现公网地址。

### 3.2 连接时序

1. Windows 被控端启动，生成/读取设备身份密钥（Ed25519），连接 `wss://signal.<domain>` 注册设备码与临时密码。
2. Android/Windows 主控端连接同一信令服务，输入设备码 + 密码（或扫码）。
3. 信令服务向被控端发送 `incoming_connection`；用户确认（或一次性密码校验通过且设置为免确认）后进入协商。
4. 双方各自向 STUN 收集候选地址：`host`（内网）、`srflx`（公网映射）、有 TURN 时 `relay`；IPv6 候选一并交换。
5. 通过信令交换 offer / answer / ICE candidates；双方同时对对方候选发起 STUN Binding 连通性检查。
6. 打洞成功：直接 UDP 建立 DTLS，随后传输 SRTP 媒体与 SCTP DataChannel 数据。
7. 打洞失败：信令服务下发短期 TURN 凭证，双方通过 TURN 中继继续同一会话（无需重新连接）。
8. 会话保持：WebRTC ICE restart / 信令重连；断线 3 秒内自动恢复。

### 3.3 NAT 类型与预期

| 场景 | 预期 | 兜底 |
| --- | --- | --- |
| 同一局域网 | host candidate 直连 | — |
| 家宽 ↔ 家宽（锥形 NAT） | ICE 打洞成功率高 | TURN |
| 家宽 ↔ 4G/5G（CGNAT） | 部分可打洞，取决于运营商 NAT | TURN |
| 公司严格防火墙（只放 443） | UDP 被阻断 | TURN over TLS 443 |

### 3.4 IPv4 / IPv6 双栈

- **候选收集**：ICE 同时收集 `host`、`srflx`（分别通过 IPv4/IPv6 访问 STUN）和 `relay` candidate；IPv6 全局地址与 ULA 参与候选，链路本地地址（`fe80::`）默认不作为候选，避免 scope id 问题。
- **候选交换**：信令消息 `ice_candidate` 原样转发所有 family 的候选；ICE 连通性检查本身会尝试所有候选对并选择 RTT 最优者，不需要手动指定“优先 IPv6”。
- **TCP/TLS 建连**（信令、直连网关的 WSS）：域名同时返回 A 与 AAAA 时，按 RFC 8305 Happy Eyeballs v2 并发建连——AAAA 优先，A 查询紧随；解析延迟 50ms，连接尝试间隔 250ms，先成功者胜出。[RFC 8305]
- **纯 IPv4 ↔ 纯 IPv6**：两端不在同一地址族时不可能直接通信，必须由**双栈 TURN**（同时有 A 与 AAAA 记录、同时监听 IPv4/IPv6 中继地址）或 NAT64/DNS64 网络兜底。因此 TURN 服务必须双栈部署，客户端 ICE 配置同时下发 IPv4/IPv6 的 TURN URL。
- **DDNS 与 IPv6**：家宽 IPv6 前缀变化或隐私地址轮换都会导致 AAAA 失效；被控端 DDNS 更新器使用长期稳定的接口地址（关闭 IPv6 隐私扩展或使用固定后缀），并在网络切换时主动重新探测。

### 3.5 域名直连与 DDNS

**模式 B：域名/IP 直连（不走 Cloudflare）**

1. 被控端在设置中开启“允许直连”，启动内置直连网关：`wss://<域名>:8443/ws`（端口可配置）：默认使用自签名证书 + 客户端 SHA-256 指纹固定（TOFU）；配置 `--acme-config` 时由 `mz-acme` 通过 ACME HTTP-01 自动申请/续期 Let's Encrypt 证书（需域名解析到本机且 80 端口可达），直连网关发送完整证书链并在证书文件变化后热重载（默认 30s 检查），真实 Let's Encrypt 联调需用户域名/账号。
2. 主控端输入域名（或 `域名:端口` / IP）：客户端用 `hickory-resolver` 同时查询 A 与 AAAA（可选 DoH，绕过系统 DNS 缓存；按 TTL 缓存并在连接时强制刷新），得到 IPv4/IPv6 地址列表。
3. 主控端按 Happy Eyeballs 连接直连网关，复用 `docs/protocol.md` 的同一套信令消息（`hello` 中 `mode: "direct"`）完成认证与 SDP/ICE 交换，之后仍走 WebRTC UDP 打洞或中继。
4. 直连模式默认关闭；开启时仅放行指定端口（Windows 防火墙规则由安装器可选创建）。无公网 IPv4 时仍可通过 IPv6 直连（前提：路由器/防火墙放行 IPv6 入站）；否则回退到模式 A。

**DDNS 更新（被控端可选，T3.11 已实现 `mz-ddns`）**

- 配置提供方：Cloudflare DNS API（A/AAAA，自动发现记录、变化才 PUT/创建）、DuckDNS（`domains` + Token）、RFC 2136 动态更新（UDP + TSIG，自建 BIND/Knot 等）；配置文件为 JSON（`--ddns-config` 或 `mz-ddns` CLI），`ttl` 强制 60–120 秒。
- 公网 IPv4/IPv6 通过 RFC 5389 STUN Binding 双栈探测（默认 `stun.cloudflare.com:3478`，可配置/关闭 IPv6）；变化时才调用更新 API/DNS UPDATE，状态文件记录最近成功地址（重启后不重复更新）。
- 触发时机：启动立即检查、默认每 300 秒周期检查、每 15 秒检测默认路由出口地址变化（变化立即触发）；失败指数退避（30s 起翻倍、封顶 15 分钟）；`run_loop` 支持取消退出。
- 凭证保存：配置文件只存 `credential_name` 引用；Windows 使用 DPAPI（当前用户作用域）加密 `secrets.json`，Linux 使用 0600 文件回退；`mz-ddns set-secret` 从 stdin 读取；日志与错误消息不含 Token/TSIG 密钥（HTTP 错误去除 URL）。API Token 仅授予对应 Zone 的 DNS 编辑权限。
- 接入被控端：`mz-host --ddns-config <ddns.json>` / `mz-linux-host --ddns-config <ddns.json>`；Flutter/Android 图形设置界面待后续接入。详见 [crates/mz-ddns/README.md](../crates/mz-ddns/README.md)。

**两种“DDNS 解析”的分工**

| 能力 | 负责端 | 说明 |
| --- | --- | --- |
| 解析域名、拿到最新 A/AAAA | 主控端（Rust/Android） | 连接时实时解析 + TTL 缓存 + Happy Eyeballs |
| 公网 IP 变化时更新 DNS 记录 | 被控端（可选） | 不开启时用户可继续用路由器/第三方 DDNS 客户端 |

### 3.6 局域网直连 PoC（当前已实现，优先于 Cloudflare）

按用户要求先跳过 Cloudflare Tunnel，完成同一局域网内的端到端连接验证：

```
被控端（mz-lan-host）
  ├─ 本地信令网关：ws://0.0.0.0:8080/ws（复用 mz-signaling，STUN/TURN 为空）
  ├─ 本机回环注册 host：设备码 + 一次性密码哈希（明文 WS，PoC）
  └─ WebRTC PeerConnection（webrtc-rs）：0.0.0.0:0 host candidate + DataChannel
主控端（mz-lan-connect）
  └─ 直连 ws://<被控端局域网IP>:8080/ws → hello(mode=direct) → connect_request
       → session_started → offer（非 trickle，SDP 含 IPv4 host candidate）
       → answer → DTLS/SCTP → DataChannel `control` → ping/pong
```

- 优点：不依赖公网 IP、Cloudflare Tunnel、STUN/TURN；同一局域网内 WebSocket 与 WebRTC UDP 均直接走局域网地址。
- 已验证：`crates/mz-lan/tests/lan_flow.rs` 通过容器局域网地址 `172.18.17.168` 完成信令、SDP 交换与 DataChannel `ping/pong`；两个独立 CLI 进程实测通过。
- 已完成：TLS/8443 直连网关与 TOFU 指纹固定（T1.7/T1.8）、Android 与 Linux 客户端接入、Windows/Linux/Android 视频采集编码渲染、设备 Ed25519 身份与 SDP DTLS 指纹签名/验签及 SAS 计算（T6.1）、Windows 被控端多显示器/DPI（T3.4 与 `--privacy-screen` T3.6）、文件传输后端（T3.9：独立 `file` DataChannel 64KB 分块、SHA-256、断点续传，Windows 被控端 `--file-dir` 接收，`mz-lan` 提供 `send_file`/`FileReceiver`）、系统音频后端（T3.7：Windows 被控端 `--audio` WASAPI loopback 采集默认播放设备混音 → 48 kHz 立体声 Opus 20ms 帧 → WebRTC `audio/opus` 音频轨，`mz-core::audio` 提供 PCM 转换与纯 Rust Opus 编解码）、Windows 服务化后端（T3.8：LocalSystem 自动启动服务 `CatClawRemoteHost` + 活动会话 Agent 监督与登录界面 SYSTEM 回退路径，`mz-host --install-service/--uninstall-service/--service-status/--service/--agent`）、PC 前端状态与直连 UI（T4.5–T4.7）、Rust FFI 边界（T4.2：`mz-ffi` + `flutter_rust_bridge 2.13.0` 生成绑定，连接/事件流/帧缓冲区/输入转发与 Dart `NativeBridge` 封装）、PC 前端真实 FFI 直连会话/画面显示与键鼠采集→FFI 注入（T4.3 阶段一/二 + T4.4：`NativeRemoteView` 以 `Image.memory` 显示 JPEG 回退帧、以 `RawImage` 显示 OpenH264 软件解码的 H.264 RGBA 帧，鼠标/键盘映射经 `sendInput`）。
- 尚未完成：Flutter Desktop 图形确认弹窗（当前 Windows/Linux 终端 `[y/N]` 交互确认，`--auto-accept` 可关闭）、局域网自动发现、PC 前端共享内存/平台纹理（Windows D3D11VA 共享纹理、Linux 软件纹理回退）与 Flutter 原生纹理组件、真实 H.264 会话端到端与性能基准、设备码模式真实 FFI 会话与 TOFU 持久化、IME/Unicode/CapsLock/相对指针手势、真实 Cloudflare/DuckDNS 账号联调（DDNS 已实现并以本地模拟 API 验证）、真实 Let's Encrypt 域名/80 端口联调（ACME 已实现并以本地模拟 CA 验证；`mz-linux-host` 直连 WSS 入口待补）、Linux 多显示器/DPI、Android/Flutter 文件面板与 Linux 被控端文件接收、Android/Flutter Desktop/Linux 主控端音频播放与关闭音频 UI、Windows 服务已登录用户会话/登录界面真实主控端验证与 UAC/锁屏安全桌面切换。
- 当前为 PoC 限制：明文 `ws://` 模式单会话；被控端确认默认为终端交互（GUI 弹窗待 Flutter FFI）；正式直连使用 `wss://<host>:8443/ws` 并复用同一 WebRTC 传输层。

### 3.7 Linux PC 端（X11 局域网，当前可用）

按“PC 端统一 Flutter Desktop 前端 + Rust 后端（ADR-0003）”的决策，当前先以纯 Rust 的 Linux 端验证闭环，新增 `crates/mz-linux`；正式 GUI 后续由 `apps/desktop` Flutter 工程替代 `minifb`：

```
Linux 被控端（mz-linux-host）
  ├─ mz-lan::HostRuntime：本地信令网关（0.0.0.0:8080/ws，STUN/TURN 为空）+ 设备注册 + 连续会话
  ├─ X11Screen：x11rb 截取根窗口（BGRA→RGB）→ 最近邻缩放到 --max-width → 16 对齐
  ├─ OpenH264 编码（Baseline + ScreenContentRealTime CBR）+ TWCC/GCC 自适应码率 → WebRTC H.264 视频轨
  └─ control DataChannel：hello / config / ping-pong / input JSON → XTEST 注入；无视频 offer 时回退 JPEG 分片 + frame_ack
Linux 主控端（mz-linux-controller，过渡调试壳）
  ├─ mz-lan::ControllerSession（默认 recvonly H.264 视频 offer）→ ControllerConnection 后台收帧/解码/统计/发输入
  ├─ H.264 RTP 解包（rtc H264Packet）+ OpenH264 解码 → RGB；minifb X11 窗口显示 + 左上角 HUD（fps/kbps/RTT/模式）
  └─ 采集鼠标移动/左中右键/滚轮/键盘边沿 → 归一化坐标 + X11 keysym → input JSON；--no-video 回退 JPEG
```

- 复用：`mz-lan` 暴露 `HostRuntime`（一次注册、连续接受会话，`accept_session_with_video_bitrate` 启用视频轨）、`ControllerSession`（`connect_session_with_video` / `take_video_tracks`）、`AdaptiveBitrate` 共享策略、`VideoSampleSender::bandwidth_stats`）；`Platform` 新增 `linux`。JPEG 回退路径保留 `frame_ack` 15 秒看门狗与 `Failed/Closed` 状态监听，对端崩溃/强杀后可自动回到等待状态并接受新主控。
- 当前取舍：Linux 端视频默认 OpenH264 软件编解码（BSD-2-Clause，不使用 GPL libx264），尚未接 VAAPI 等硬件编解码；仅支持 X11/Xorg + XTEST；仍是明文 `ws://`、单会话；被控端默认终端 `[y/N]` 交互确认（`--auto-accept` 可关闭，图形弹窗待 Flutter FFI）；Windows 与 Linux 被控端均已支持 `--privacy-screen` 隐私屏（Windows：主显示器黑屏 + `WDA_EXCLUDEFROMCAPTURE` 抓屏排除；Linux：X11 全屏 override-redirect 黑色覆盖窗口 + 可选空白光标，会话结束 `Drop` 自动销毁恢复，主控端同样看到黑色画面）；JPEG over DataChannel 保留为兼容回退；DDNS 通过 `--ddns-config` 加载 `mz-ddns` 后台任务（默认每 5 分钟检查、变更才更新、凭证 0600 文件）。
- 已验证：两个独立 Xvfb 显示下（LX-9，2026-12-24），Linux 被控端 OpenH264 1280×720@10fps → WebRTC H.264 视频轨 → Linux 主控端 OpenH264 解码 + HUD `H264 10FPS 104KBPS 0MS`；host 收到 TWCC/GCC 估计 2,640,329 bps 并启用码率自适应；主控鼠标移动/左右键点击经 DataChannel 注入源桌面生效；`--no-video` JPEG 回退 10 fps / 30 帧 3 秒正常。
- 跨机已验证（2026-12-23，JPEG 路径）：`10.0.0.108`（Debian 13 LXC）与 `10.0.0.100`（PVE 宿主）双向互测，被控→主控画面显示与鼠标/左右键/键盘/滚轮输入均到端生效；对端断线后主控窗口 15 秒内自动关闭退出。
- 后续：Wayland（xdg-desktop-portal ScreenCast + PipeWire 捕获，RemoteDesktop portal 注入）、VAAPI 硬件编码、Flutter Desktop FFI 接入、多显示器/剪贴板/文件传输/音频、WSS/TLS、图形确认弹窗。

### 3.8 Windows 服务化（T3.8，`mz-win-core::service` + `mz-host`）

```
Windows SCM
  └─ mz-host.exe --service --service-name CatClawRemoteHost --service-config <service.json>
       （LocalSystem，Session 0；读取 DPAPI 机器作用域加密的一次性密码与 agent_args）
       └─ SupervisorState（每 250ms 枚举 WTS 会话）
            ├─ 活动会话（WTSActive）或活动控制台预登录会话（WTSConnected）
            ├─ 已登录用户（WTSQueryUserToken 成功）→ DuplicateTokenEx → CreateProcessAsUserW on winsta0\default
            ├─ 登录界面/无用户令牌 → 复制 SYSTEM 令牌 + TokenSessionId + CreateProcessAsUserW on winsta0\Winlogon
            └─ mz-host.exe --agent <agent_args>（密码经 MZ_HOST_PASSWORD 环境变量传入）
                 └─ 正常 WindowsHostHandle：WGC/GDI 画面、输入、剪贴板、文件、音频
```

- **安装与配置**：管理员执行 `mz-host --install-service`（需显式 `--auto-accept`）创建自动启动的 LocalSystem 服务；普通参数与 DPAPI 加密密码写入 `%ProgramData%\CatClawRemote\service.json`（`icacls` 限制 SYSTEM/Administrators），`--uninstall-service` 停止并删除服务。
- **监督与恢复**：Agent 异常退出或启动失败按 2–30s 指数退避重启；会话不再活跃或 User↔SystemFallback 身份变化时终止并重建；服务停止时终止全部 Agent。
- **验证与边界**：9 项单测 + 真实 SCM 安装/启动/状态/停止/卸载实测，Session 2 登录界面会话成功以 SYSTEM 回退 Agent 在 `winsta0\Winlogon` 启动、GDI 捕获 1024×768 并注册本地信令/监听端口；端口冲突下 2s/4s 退避恢复；详见 `docs/screenshots/service/verification.txt`。当前环境无已登录用户会话，`User` 路径与登录界面/UAC/锁屏安全桌面真实主控输入未验证（`docs/security-review.md` L13）。

## 4. 媒体管线

### 4.1 被控端（Windows）

1. **捕获**：`Windows.Graphics.Capture` 抓取显示器/窗口，D3D11 Texture2D。
2. **预处理**：缩放/色彩转换（D3D11 Video Processor），按需裁剪到显示器区域；光标单独合成/叠加。
3. **编码**：Media Foundation H.264 硬编 MFT（优先 GPU 硬件 MFT，失败回退软编 `openh264`）。
   - 关键帧间隔 2s；码率自适应 1–8 Mbps；1080p30 默认，1080p60 可选。
   - 后续优化：NVENC/QSV/AMF 直连、4:4:4 文本模式、AV1/HEVC。
4. **打包**：编码输出 Annex-B NAL → 去掉/转换起始码 → 交给 webrtc-rs 的 H.264 Track（RTP 分包、NACK、PLI/FIR、GCC 拥塞控制）。
5. **发送**：SRTP over DTLS；P2P 失败自动走 TURN；带内统计（码率、RTT、丢包、编码耗时）。
6. **音频（可选，T3.7）**：`--audio` 启用后由独立线程以 WASAPI 共享模式 loopback 采集默认播放设备（`eRender/eConsole`）系统混音（16 位 PCM / 32 位浮点，1–8 声道）→ `AudioPcmConverter` 降混/重采样为 48 kHz 立体声 20ms PCM 帧（960 样本/声道）→ `OpusAudioEncoder`（`opus-pure`，默认 96 kbps）→ WebRTC `audio/opus` 轨（`LanAnswerer::new_with_audio` / `new_with_video_and_audio`）；不采集麦克风、不落盘，会话结束取消并回收采集线程。主控端 offer 含 `m=audio` 时协商；当前 Android/Flutter/Linux 播放端待接入。

### 4.2 主控端

- **PC（Windows / Linux，Flutter Desktop + Rust）**：Rust（`webrtc-rs`）接收视频帧/码流 → 解码（Windows：D3D11VA / Media Foundation；Linux：后续硬解或软解回退）→ 共享内存/平台纹理 → Flutter 纹理渲染；输入与 UI 事件经 `flutter_rust_bridge` 发回 Rust。当前 Linux 过渡壳 `minifb` 直接显示解码后的 RGB 帧。
- **Android**：WebRTC Android SDK 接收 → MediaCodec 硬解 → `SurfaceView` 渲染；触摸/键盘事件封装为 DataChannel 消息发送给被控端。

### 4.3 输入与辅助数据（DataChannel）

| 消息 | 方向 | 说明 |
| --- | --- | --- |
| `input.mouse` | 主控 → 被控 | 绝对/相对移动、按键、滚轮 |
| `input.key` | 主控 → 被控 | 虚拟键码（`KeyA`/`ControlLeft` 等）、按下/抬起 |
| `clipboard.text` | 双向 | 文本剪贴板，可开关 |
| `file.offer` / `file.accept` / `file.reject` / `file.complete` / `file.cancel` / `file.result` / `file.chunk` | 双向 | 文件传输（T3.9 后端：`control` 通道 JSON 协商/断点/校验/取消结果，`file` DataChannel 承载 ≤64KB 二进制分块，SHA-256 校验，`.mz-<hash>.part` 跨会话断点续传；Windows/Linux 被控端均需 `--file-dir` 显式启用；T4.8/L11 已接入 PC 主控端文件传输面板（Rust FFI `send_file`/`cancel_file_transfer`/`pause_file_transfer`，进度/暂停/取消并保留分片续传；PC 桌面图形文件选择器经 Linux GTK / Windows 原生文件对话框回填路径；接收端磁盘空间预检不足时 `file_reject{reason:"insufficient_space"}`；终端被控端默认逐文件 y/N 确认、拒绝 `file_reject{reason:"user_rejected"}`）与 Linux 被控端接收，Android 文件面板、GUI 被控端确认弹窗与被控端到主控端文件回传待后续） |
| `ping` / `pong` | 双向 | 延迟测量与保活 |

### 4.4 系统音频轨（T3.7）

- **媒体协商**：主控端通过 `connect_session_with_media(config, enable_video, enable_audio)` / `LanOfferer::new_with_media` 按需添加 recvonly 视频/音频 transceiver；被控端根据 offer 是否含 `m=video`/`m=audio` 选择 `LanAnswerer::new_with_audio` / `new_with_video_and_audio` / `new_with_video_bitrate` / `new`。`audio/opus` 固定 48 kHz 双声道、20ms 帧，可与 H.264 视频轨同时协商。
- **编解码与转换**：`mz-core::audio` 提供 `AudioPcmConverter`（任意字节切分、单/多声道降混、8–192 kHz 流式线性重采样到 48 kHz 立体声、按 960 样本切帧）、`OpusAudioEncoder`/`OpusAudioDecoder`（纯 Rust `opus-pure 0.2.7`，BSD-3-Clause）。主控端经 `ControllerSession::take_media_tracks` 按 `kind() == Audio` 获取远端音频轨并解码。
- **验证**：`mz-lan/tests/audio_flow.rs` 两个真实 WebRTC 会话用例（音频单独 + 视频与音频同时）覆盖 Opus 编码、SRTP 发送、远端音频轨接收与解码非静音，Windows 与 Debian 均通过；详见 `docs/screenshots/audio/verification.txt`。当前限制：Windows 验证环境无默认音频输出端点，真实 WASAPI loopback 采集与端到端播放待带音频设备环境验证（`docs/security-review.md` L12）。

### 4.5 Rust FFI 边界（T4.2）

- Flutter Desktop 经 `flutter_rust_bridge 2.13.0` 调用 `crates/mz-ffi`（cdylib/staticlib/rlib）：
  - `initApp()`：版本/协议/平台/能力；
  - `connectSession(FfiConnectRequest)`：Dart 收到 `Stream<FfiSessionEvent>`（connecting/connected/info/frame/stats/clipboard/file_progress/error/closed）；Rust 在独立 Tokio 运行时中运行真实 `mz_lan::connect_session_with_media`（`tls_fingerprint`、身份/配对路径、视频/音频 transceiver 可选）；
  - `readLatestFrame(sessionId)`：读取最新 JPEG 回退帧或 OpenH264 软件解码后的 RGBA 帧（`handle` 为帧缓冲区序号句柄；平台纹理见下）；
  - `mz_ffi_copy_latest_rgba(session_id, dst, dst_len, info)`（C ABI，`c_api.rs`）：供 Flutter 原生平台纹理回调直接从 Rust 最新帧缓冲区拷贝 RGBA 像素（返回 0/1/-1/-2，校验指针/会话/缓冲区，不跨 FFI panic）；
  - `sendInput(sessionId, FfiInputEvent)`：校验后经控制 DataChannel 发送 `ControlMessage::Input`；
  - `sendFile(sessionId, path, fileId?)`（T4.8/L11）：经会话级命令通道调用 `mz_lan::send_file_controlled`（64KB 分块、SHA-256、断点续传、120 秒超时、暂停/取消控制与进度回调）通过独立加密 `file` DataChannel 发送用户指定路径文件，进度按 120ms 节流以 `FfiSessionEvent { kind: "file_progress", file_id, file_sent_bytes, file_total_bytes, file_chunks_sent }` 上报，返回 `FfiFileSendResult { file_id, name, size, sha256, resumed_from, chunks_sent }`；同会话拒绝并发文件发送；接收端 `FileReceiver` 在写入分片前经 `mz_core::file::available_space`（Unix `statvfs`/Windows `GetDiskFreeSpaceExW`）校验可用空间（`FileReceiveConfig::min_free_bytes` 默认 0），不足时回复 `FileReject{reason:"insufficient_space"}` 且不创建分片，发送端错误映射为 `接收端磁盘空间不足（insufficient_space）`（T4.8/L11）；
  - `cancelFileTransfer(sessionId, fileId)` / `pauseFileTransfer(sessionId, fileId, paused)`（T4.8/L11）：校验会话与当前活动文件 ID 后设置 `FileTransferControl` 取消/暂停标志；取消时发送方尽力发送 `ControlMessage::FileCancel`，接收端 `FileReceiver` 同步并保留 `.mz-<hash>.part` 分片供后续断点续传；
  - `sendClipboard(sessionId, text)`（T3.5/T4.4）：校验会话/控制通道/非空并经 `truncate_clipboard` 截断至 8000 UTF-16 码元后通过控制 DataChannel 发送剪贴板纯文本；收到对端 `Clipboard` 控制消息时以 `FfiSessionEvent { kind: "clipboard", clipboard: text }` 上报（事件与日志不记录内容）；
  - `closeSession(sessionId)`：发送关闭信号、清理会话与事件流。
- Dart 封装 `apps/desktop/lib/state/native_bridge.dart`：`NativeSessionTransport`/`FrbNativeTransport`/`NativeSessionConnection`/`NativeBridge`；动态库按显式路径/`MZ_FFI_LIB_PATH`/可执行文件同目录（非 Windows 优先 `lib/` 子目录）定位；T4.3 阶段一在动态库可用且使用「域名/IP 直连」时由 `AppState` 启动真实 FFI 会话，事件驱动连接遮罩/会话页/真实诊断/历史，`NativeRemoteView` 通过 `read_latest_frame` + `Image.memory` 显示 JPEG 回退帧；T4.3 阶段二在 `mz-ffi` 内用 OpenH264 将 H.264 视频轨解码为 RGBA 帧（`format="rgba"`），Flutter 通过 `ui.decodeImageFromPixels` + `RawImage` 显示（`enableVideo=true` 优先视频轨、JPEG 回退）；T4.3 阶段三新增 `lib/state/native_texture.dart` 平台纹理桥（`catclaw/texture` 通道：registerTexture/markFrame/unregisterTexture），RGBA 帧优先由原生 runner 纹理回调（Linux `FlPixelBufferTexture` / Windows 像素缓冲纹理）经 C ABI 直接拉取像素并以 Flutter `Texture` 合成显示，Dart 不再逐帧读取/解码 RGBA 字节，原生桥不可用时回退 `RawImage`；`linux/CMakeLists.txt` 与 `windows/CMakeLists.txt` 增加 `mz_ffi_build` 自动构建并打包动态库（Linux 已实测，Windows 未实跑）；设备码模式在动态库可用时使用设置页信令服务器地址（`signalingUrl` 仅内存、`ws://`/`wss://` 校验、默认 `ws://127.0.0.1:8080/ws`）启动真实 FFI 会话（未加载动态库仍模拟，直连模式 TOFU 路径不变）；T4.4 采集鼠标移动/按键/滚轮与键盘（X11 keysym，含 CapsLock/NumLock/小键盘/F13–F24 与单码点 Unicode keysym）经 `sendInput` 转发，并支持会话级相对指针模式与快捷键说明弹窗（Windows `SendInput Unicode` / Linux X11 空闲 keycode 临时映射注入 Unicode 与未映射键位）；T4.7 直连 TOFU 信任记录经 `DirectTrustStore`（`main()` 注入 `FileDirectTrustStore`：Windows `%LOCALAPPDATA%\CatClawRemote\direct-trust.json`、Linux `~/.config/catclaw-remote/direct-trust.json`，仅主机键与叶证书 SHA-256，原子写入/损坏 fail-closed）持久化；T4.8 新增文件传输面板（会话工具栏「文件」打开 `widgets/file_transfer_dialog.dart`：本地路径输入 + 图形文件选择器「选择文件」按钮 + 发送/正在发送按钮 + 本次记录状态/大小/分块数/SHA-256 前 8 位/续传偏移，`AppState.fileTransfers` 仅内存并在断开/新会话清空，空路径/非真实会话/并发发送拒绝）；T4.8/L11 文件传输支持进度显示、暂停/继续与取消（`file_progress` 事件更新发送记录 `size/sentBytes/chunksSent` 与进度条百分比；面板显示「暂停发送/继续发送」「取消发送」并调用 `pauseFileTransfer`/`cancelFileTransfer`，取消后记录标记 `cancelled` 并提示接收端保留分片可断点续传）；T4.8/L11 新增图形文件选择器（`state/native_file_picker.dart`：`NativeFilePicker`/`MethodChannelNativeFilePicker` 经 `catclaw/file_dialog` 通道 `pickFile` 返回路径或 `null`；Linux runner `mz_file_dialog.c` 使用 GTK 文件对话框并绑定可见顶层窗口，Windows runner `mz_file_dialog.cpp` 使用 `GetOpenFileNameW`；`AppState.pickLocalFile()` 处理 `MissingPluginException`/`PlatformException` Toast 并保留手动输入，选择结果非空回填输入框、取消保持原值）；T4.5/T5.6 新增真实会话意外断开自动重连（最多 3 次、固定 2 秒间隔，连接请求仅内存保留用于重放并在主动断开/最终失败/退出/新连接清除；会话页显示 `_ReconnectingView` 与 Toast，重连成功恢复平台纹理与会话，3 次失败返回连接页提示 `自动重连失败`；遵循 `autoReconnect` 设置）；T3.5/T4.4 新增剪贴板文本双向同步（真实会话 `connected` 时读取本地剪贴板作基线并 700ms 轮询，本地变化经 `sendClipboard` 发送；收到 `clipboard` 事件且设置开启时写入本地剪贴板并去回声；会话工具栏「剪贴板」/设置页可关闭，关闭后不发送且忽略远端；Linux 被控端 `X11Clipboard` 后台线程以 `CLIPBOARD` 选区双向同步并仅记录字符数）；T4.4 新增文本输入面板（会话工具栏「文本」打开 `widgets/text_input_dialog.dart`：本地系统输入法组合/粘贴后由 `AppState.sendNativeText` 逐 Unicode 标量发送，ASCII 按 US 布局与 Shift 组合、非 ASCII 发送 X11 Unicode keysym、`\n`/`\t` 映射 Return/Tab、单次 4096 字符上限，发送后清空输入框）；Linux 被控端新增 `--direct` WSS 直连网关入口与 `--file-dir` 文件接收（复用 `mz_lan::FileReceiver`）；Windows D3D11VA/GPU 共享纹理与 Linux DMA-BUF 零拷贝纹理、真实被控端 H.264 性能基准、远端画面内联输入法/多指手势、文件传输图形选择器/进度取消/文件回传、OS 全屏与真实多显示器仍待后续。
- 验证：`cargo test -p mz-ffi` 10 项通过（C ABI 帧拷贝、OpenH264 编码→解码 RGBA 单测 + 真实本地 `HostRuntime` JPEG 连接/帧/输入/关闭 + 真实 H.264 视频轨端到端：被控端 OpenH264 编码→`VideoSampleSender::write_h264`→WebRTC RTP/SRTP→FFI RTP 解包/OpenH264 解码 RGBA→`frame`/`read_latest_frame` 校验 + 真实本地主机文件发送：`send_file` 经 `file` DataChannel 发送 135 KB 文件、`FileReceiver` 落盘 SHA-256 校验、`chunks_sent=3` 与 `file_progress` 事件 + 文件暂停/继续/取消/续传：暂停期间无新进度、继续后进度增长、取消返回含「取消」错误并保留 `.part`、新 ID 重发 `resumed_from>0` 完成 + 文件空间不足拒绝：接收端 `FileReceiver::with_min_free_bytes(u64::MAX)` 返回 `insufficient_space`，`send_file` 报错含 `磁盘空间不足` 与 `insufficient_space` 且接收目录为空 + 真实本地主机剪贴板双向交换：`send_clipboard` 与 `clipboard` 事件，Windows/Debian）；`mz-lan` 27 项（含取消保留分片续传、控制标志、空间不足拒绝/原因映射与逐文件确认解析）与 `file_transfer_flow` 2 项；`mz-core` 56 项（含 `available_space` 临时目录容量与缺失路径测试）；`flutter analyze` 无问题、`flutter test` 45 项通过（含真实 `mz_ffi.dll` 加载冒烟与 C ABI 符号、`native_session_test.dart` 真实 FFI 会话流程/JPEG 帧/H.264 RGBA 帧 `RawImage` 显示/平台纹理 `Texture` 切换与回退/键鼠输入/设备码模式真实 FFI 与信令地址校验/设置页编辑/T4.4 扩展键位与 Unicode 映射/相对指针/快捷键弹窗/文本输入面板/T4.8 文件传输面板发送完成、空路径失败与进度/暂停/取消、图形文件选择器回填路径/取消保持原值/不可用 Toast、接收端磁盘空间不足失败记录/T4.5–T5.6 自动重连与取消重试/T3.5–T4.4 剪贴板同步发送与关闭忽略、`DirectTrustStore` 与 TOFU 持久化测试）；Debian `flutter build linux --debug` 与双 Xvfb 真实端到端通过（直连模式远程桌面 `RGBA 纹理` 显示、H.264 视频轨、键鼠注入与断开清理；设备码模式经设置页配置 `ws://127.0.0.1:18080/ws` 连接 `mz-linux-host` 显示 `RGBA 纹理 #87`；T4.4 xev 收到 Caps_Lock/Num_Lock/KP_1/F13/A，相对指针 640,360→659,369；T4.8 文件面板发送 100041 字节 `/tmp/t437_send.txt` 到 `mz-linux-host --file-dir /tmp/t437_recv`，接收文件 SHA-256 一致并显示 `已完成`；T4.8/L11 进度/暂停/取消：384MB 稀疏文件显示 `已发送 75.8 MB / 384.0 MB · 1207 个分块 · 已暂停`、暂停后 `.part` 稳定、继续后增长、取消保留分片与已取消提示，24MB 文件完成 SHA-256 一致与 `断点续传 @ 24.0 MB` 幂等记录；T4.8/L11 图形文件选择器：点击「选择文件」弹出 GTK 文件对话框（`选择要发送的文件`），`xdotool` `Ctrl+L` 输入 `/tmp/t442_picked.txt` 回车后路径回填并点击发送完成 `49 B · 1 个分块 · SHA-256 1c2cbed9…`，接收端 SHA-256 与源一致；T4.8/L11 磁盘空间预检：4 MiB tmpfs 接收目录发送 8 MiB 文件显示 `失败` 与 `发送文件失败: 接收端磁盘空间不足（insufficient_space）`、host 日志 `接收端磁盘空间不足，拒绝 file_offer ... needed=8388608 available=4194304`、目录为空，随后 46 字节文件完成 `46 B · 1 个分块 · SHA-256 d1f109db…` 且接收端 SHA-256 一致；T4.8/L11 逐文件确认（`--auto-accept --file-confirm` + Python PTY）：`t445_deny.txt` 回答 `n` → host 日志 `用户拒绝接收远端文件`、主控端 `失败 / 发送文件失败: 接收端用户拒绝接收文件（user_rejected）`、接收目录为空；`t445_allow.txt` 回答 `y` → 主控端 `已完成 51 B · 1 个分块 · SHA-256 d91b01c1…`、接收端 SHA-256 一致；T4.5/T5.6 宿主重启后自动重连成功 `已重新连接 Linux 工作站 · SAS 462214`、3 次失败退出并提示 `自动重连失败`；T3.5/T4.4 剪贴板双 Xvfb + xclip 主控↔被控双向同步、关闭开关忽略远端与重新开启恢复同步；T4.4 文本输入面板 ASCII/Shift/Return 与中文 Unicode keysym 经 xev 验证到达远端）；详见 `docs/screenshots/ffi/verification.txt`、`docs/screenshots/desktop-ffi-session/verification.txt`、`docs/screenshots/desktop-ffi-h264/verification.txt`、`docs/screenshots/desktop-ffi-e2e-tofu/verification.txt`、`docs/screenshots/desktop-platform-texture/verification.txt`、`docs/screenshots/desktop-device-code/verification.txt`、`docs/screenshots/desktop-input/verification.txt`、`docs/screenshots/desktop-file-transfer/verification.txt`、`docs/screenshots/desktop-file-progress/verification.txt`、`docs/screenshots/desktop-file-picker/verification.txt`、`docs/screenshots/desktop-file-space/verification.txt`、`docs/screenshots/desktop-file-confirm/verification.txt`、`docs/screenshots/desktop-reconnect/verification.txt`、`docs/screenshots/desktop-clipboard/verification.txt` 与 `docs/screenshots/desktop-text-input/verification.txt`。

## 5. 安全设计

- **身份**：每台设备首次启动生成 Ed25519 密钥对并持久化 32 字节种子（`mz-core::identity` / Android `DeviceIdentity.kt`），设备 ID = 公钥哈希前若干位（可读设备码由服务端映射）；`hello/connect_request/session_started.peer.pubkey` 均为真实公钥的标准 Base64（T6.1 已实现）。
- **配对**：一次性密码（默认 6 位，信令服务默认 5 分钟有效，局域网 PoC 为 7 天）+ 被控端人工确认；首次连接在两端显示 6 位 SAS 确认码（由双方身份公钥与 DTLS 指纹派生）。T6.2 已实现 Android 首次配对确认弹层（`PairingSheet`）、“信任此设备”配对记录（Android `SharedPreferences device_pairings` / Rust `paired-devices.json`，按对端公钥索引，保存首次/最近 SAS 与时间）、已配对重连跳过确认但仍验签、取消发送 `user_rejected`、`peer_trusted` 状态与“忘记”管理；T6.3 已实现被控端终端确认提示（默认 `y/N`，`--auto-accept` 仅测试/受信环境）、会话中 `busy` 拒绝与密码错误退避 `rate_limited`；GUI 被控端确认弹窗待 Flutter FFI 接入。
- **传输加密**：WebRTC 强制 DTLS-SRTP；DataChannel 走 DTLS。TURN 只转发密文。直连模式使用 WSS + 自签证书 SHA-256 指纹固定（TOFU）；明文 `ws://` 局域网模式仅限隔离/受信网络（启动时提示安全警告）。
- **防中间人**：`offer`/`answer` 携带 `fingerprint_sig = "ed25519:" + Base64(Sign(privkey, "mz-fingerprint-v1|<session_id>|<offer|answer>|<规范化 DTLS 指纹>"))`，对端使用对方 `pubkey` 验签；验签失败发送 `session_end{reason:"fingerprint_verify_failed"}` 并拒绝会话，信令服务器无法篡改 DTLS 指纹（T6.1 已实现并有篡改/重放/错误身份集成测试）。
- **防滥用**：连接级限流（默认 120 条/分钟）、同一主控连接连续 5 次密码错误指数退避（30s 起、封顶 5 分钟）、被控端默认 `y/N` 人工确认、会话中 `busy` 拒绝；本地日志通过 `REDACTED_SECRET` 脱敏密码/凭证/剪贴板文本/输入详情（详见 [security-review.md](security-review.md)）。
- **隐私与防诈骗**：不采集业务数据、无遥测；身份/配对/TOFU 仅本机保存（Android `allowBackup=false`）；剪贴板同步可关闭且不落盘；Windows 隐私屏（T3.6/T3.4）已通过 `--privacy-screen` 实现（会话期间目标显示器黑色置顶窗口 + `WDA_EXCLUDEFROMCAPTURE` 排除抓屏，`WindowsPrivacyScreen::Drop` 自动关闭；T3.4 起目标显示器可由 `--monitor` 选择）；Linux 隐私屏（L9/10.44）已通过 `--privacy-screen` 实现（`mz-linux::privacy::LinuxPrivacyScreen`：X11 全屏 override-redirect 黑色覆盖窗口 + 可选空白光标，`Drop` 销毁恢复，默认关闭）；DDNS 凭证 Windows 使用 DPAPI 加密、Linux 0600 文件；ACME 账户密钥保存为 `acme-account.json`（0600）且仅在签发/续期期间临时开放 HTTP-01 token；配置/日志不含密钥；Android 首页/设置与各被控端启动/确认提示防诈骗文案，详见 [privacy.md](privacy.md) 与 [security-review.md](security-review.md)。
- **依赖安全**：CI 执行 `cargo deny check licenses advisories bans`（白名单，禁止 GPL/AGPL）与 `cargo audit`；本地 2026-12-24 均为 0 漏洞通过（T4.2 后 401 个依赖，含纯 Rust BSD-3-Clause `opus-pure 0.2.7` 与 MIT `flutter_rust_bridge 2.13.0` 及其 26 个传递依赖）；hickory-resolver 已升级 0.26.4、移除 unmaintained 的 rustls-pemfile；DDNS/ACME 使用 reqwest 0.13.5 + rustls（ring，不启用 aws-lc），DDNS 使用 hickory-proto TSIG（`dnssec-ring`），ACME 使用 x509-parser 0.18；IJG 与 CDLA-Permissive-2.0 例外登记于 `deny.toml` / `THIRD_PARTY_LICENSES.md`。

## 6. 部署形态

### 6.1 官方/自建信令

- Rust 信令服务监听本机 `127.0.0.1:8080`。
- 同一台机器（或可出网的内网机器）运行 `cloudflared tunnel run`，将 `wss://signal.<domain>` 反向代理到本机信令服务，无需公网 IP、无需开放入站端口。
- 示例配置见 `infra/cloudflare/config.example.yml`。

### 6.2 TURN

- **开发/PoC**：Cloudflare Realtime TURN（`turn.cloudflare.com`），STUN 用 `stun.cloudflare.com`。
- **国内商用**：自建 coturn（BSD）在境内或香港 VPS，信令服务用 HMAC 短期凭证；Cloudflare TURN 作为海外备用。
- TURN 只在中继时产生带宽成本；P2P 直连比例越高成本越低。

## 7. 平台注意事项

| 平台 | 约束 | 应对 |
| --- | --- | --- |
| Windows 10/11 | Session 0 无法直接抓桌面/注入输入；UAC 安全桌面隔离 | MVP 先用户态 Agent；P2 增加 SYSTEM Service + 会话内 Agent，单独处理 Winlogon 桌面 |
| Windows 显示 | 多显示器、DPI 缩放、全屏游戏独占 | T3.4 已实现多显示器枚举/选择（`--list-monitors` / `--monitor primary|编号`，默认主显示器）与 Per-Monitor V2 DPI 感知（WGC/GDI 按所选显示器捕获、输入坐标映射到所选显示器、隐私屏覆盖所选显示器）；会话中切换显示器由 T4.6 处理；独占全屏走 WGC 兼容性验证 |
| PC 前端 | Flutter Desktop 跨 Windows/Linux；与 Rust 经 `flutter_rust_bridge` FFI | Dart 写 UI，Rust 负责捕获/编解码/网络；高帧率画面走共享内存/平台纹理，避免逐帧拷贝；`minifb` 仅保留为调试壳 |
| Android | 无被控需求；仅主控 | 省掉 MediaProjection/无障碍权限，只做解码渲染与输入回传 |
| Android 网络 | 切网/后台限制 | 连接页保持前台；监听网络变化，ICE restart；切网后 3 秒内恢复 |
| 国内网络 | UDP 丢包/限速、跨运营商、Cloudflare 绕境外 | 信令可换自建节点；TURN 自建境内；保留 TURN over TLS 443 |
| IPv6 环境 | 路由器/防火墙可能默认拦截 IPv6 入站；前缀与隐私地址会变化 | 直连模式文档明确需放行入站；DDNS 更新器使用稳定接口地址并在网络切换时重探；无法直连时回退模式 A |
| 域名/DDNS | 系统 DNS 缓存陈旧、运营商 DNS 污染、DDNS API 失败 | 客户端自建解析器（TTL + 连接时刷新 + 可选 DoH）；DDNS 变化才更新、指数退避、凭证存 DPAPI |

## 8. 关键指标（MVP 验收）

- 安装到看到第一帧 ≤ 30 秒（输入设备码/扫码流程）。
- 1080p30 默认画质，典型家宽 P2P 端到端延迟 ≤ 80ms，局域网 ≤ 50ms。
- 打洞成功率与 TURN 回落比例有基线数据；回落可用且无需用户干预。
- 双栈：同一域名/设备同时存在 A 与 AAAA 时，IPv4-only、IPv6-only、双栈客户端均能连上（纯 v4 ↔ 纯 v6 通过双栈 TURN 验证）。
- 域名直连：输入域名后按 A/AAAA 建连；DDNS 记录变化后 2 个 TTL 周期内客户端可连到新地址。
- 连续 60 分钟会话不掉线；断线重连 ≤ 3 秒。
- 被控端 1080p30 编码 CPU 占用 ≤ 15%（4 核现代 CPU，硬件编码）。
- 默认模式（设备码 + Cloudflare Tunnel 信令）无入站端口；直连模式仅在用户开启后放行单个配置端口（默认 8443）。
- 媒体全程 DTLS-SRTP；依赖无 GPL/AGPL；双栈 TURN 作为纯 v4 ↔ 纯 v6 的兜底。