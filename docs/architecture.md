# 猫爪远程 · 总体架构

> 状态：v0.2（2026-12-23，含 Linux PC 端首版、局域网 PoC 与 PC 端 Flutter Desktop + Rust 决策）· 适用范围：Linux / Windows 双角色 PC + Android 主控 · 许可：MIT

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
│        ├─ 编码：Media Foundation H.264 硬编 MFT（Linux 后续 H.264）     │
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

1. 被控端在设置中开启“允许直连”，启动内置直连网关：`wss://<域名>:8443/signal`（端口可配置），TLS 证书由 Let's Encrypt/ACME 自动申请，或使用自签名证书 + 设备公钥固定（证书指纹通过设备码/配对码校验）。
2. 主控端输入域名（或 `域名:端口` / IP）：客户端用 `hickory-resolver` 同时查询 A 与 AAAA（可选 DoH，绕过系统 DNS 缓存；按 TTL 缓存并在连接时强制刷新），得到 IPv4/IPv6 地址列表。
3. 主控端按 Happy Eyeballs 连接直连网关，复用 `docs/protocol.md` 的同一套信令消息（`hello` 中 `mode: "direct"`）完成认证与 SDP/ICE 交换，之后仍走 WebRTC UDP 打洞或中继。
4. 直连模式默认关闭；开启时仅放行指定端口（Windows 防火墙规则由安装器可选创建）。无公网 IPv4 时仍可通过 IPv6 直连（前提：路由器/防火墙放行 IPv6 入站）；否则回退到模式 A。

**DDNS 更新（被控端可选）**

- 在“设置 → 直连与 DDNS”中配置提供方：Cloudflare DNS API（A/AAAA）、DuckDNS、RFC 2136 动态更新（自建 DNS）。
- 公网 IPv4 通过 STUN 探测；公网 IPv6 通过 STUN/HTTP 回声探测（只接受全局单播地址），变化时才调用更新 API。
- 触发时机：网络切换、启动、每 5 分钟检查；TTL 建议 60–120 秒；失败指数退避，不频繁打 API。
- 凭证保存：Windows Credential Manager（DPAPI）；日志脱敏；API Token 仅授予对应 Zone 的 DNS 编辑权限。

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
- 尚未完成：TLS/8443 直连网关（T1.7/T1.8）、局域网自动发现、Flutter Desktop / Android 客户端接入、正式确认弹窗与 SAS 校验、视频采集/编码/渲染。
- 当前为 PoC：使用明文 `ws://`、主机自动确认、单会话；后续接入正式直连网关时改为 `wss://<host>:8443/signal` 并复用同一 WebRTC 传输层。

### 3.7 Linux PC 端（X11 局域网首版，当前可用）

按“PC 端统一 Flutter Desktop 前端 + Rust 后端（ADR-0003）”的决策，当前先以纯 Rust 的 Linux 端验证闭环，新增 `crates/mz-linux`；正式 GUI 后续由 `apps/desktop` Flutter 工程替代 `minifb`：

```
Linux 被控端（mz-linux-host）
  ├─ mz-lan::HostRuntime：本地信令网关（0.0.0.0:8080/ws，STUN/TURN 为空）+ 设备注册 + 连续会话
  ├─ X11Screen：x11rb 截取根窗口（BGRA→RGB）→ 最近邻缩放到 --max-width → JPEG 编码
  └─ control DataChannel：hello / frame 元数据 + 24KB 分片；收 frame_ack 背压；收 input JSON → XTEST 注入
Linux 主控端（mz-linux-controller，过渡调试壳）
  ├─ mz-lan::ControllerSession → mz_linux::ControllerConnection（后台收帧/重组/回 ack/发输入）
  ├─ minifb X11 窗口：显示 JPEG 解码后的 RGB 帧，窗口缩放时最近邻 blit（正式壳由 Flutter Desktop 替代）
  └─ 采集鼠标移动/左中右键/滚轮/键盘边沿 → 归一化坐标 + X11 keysym → input JSON
```

- 复用：`mz-lan` 暴露 `HostRuntime`（一次注册、连续接受会话）、`ControllerSession`、原始 `control` DataChannel 与 PeerConnection 状态流；`Platform` 新增 `linux`。主机会话加入 `frame_ack` 15 秒看门狗（接受 `seq` 更新且不晚于已发送帧的任意迟到 ack，避免丢包导致序号错位）与 `Failed/Closed` 状态监听，对端崩溃/强杀后可自动回到等待状态并接受新主控；主控端会话结束或 15 秒无新帧自动关窗退出。
- 当前取舍：先以 JPEG + DataChannel 打通“画面 + 输入”闭环，尚未切换 H.264 视频轨 / 硬件编解码；仅支持 X11/Xorg + XTEST；仍是明文 `ws://`、自动确认、单会话。
- 已验证：两个独立 Xvfb 显示下，被控 1280×720 测试桌面 → 主控 minifb 窗口正确显示；主控鼠标移动/点击/滚轮、`a`、`Ctrl+C` 经 DataChannel 注入被控端 Tk 测试窗口；主控被 `SIGKILL` 后看门狗结束会话并可接受新连接。
- 跨机已验证（2026-12-23）：`10.0.0.108`（Debian 13 LXC）与 `10.0.0.100`（PVE 宿主）双向互测，被控→主控画面显示与鼠标/左右键/键盘/滚轮输入均到端生效；对端断线后主控窗口 15 秒内自动关闭退出。测试链路曾出现 100→108 方向 12–20% ICMP 丢包，SCTP 重传 + 迟到 ack 容忍下会话仍可继续工作。
- 后续：Wayland（xdg-desktop-portal ScreenCast + PipeWire 捕获，RemoteDesktop portal 注入）、H.264 硬件编码 + WebRTC 视频轨、多显示器/剪贴板/文件传输/音频、WSS/TLS、确认弹窗与 SAS。

## 4. 媒体管线

### 4.1 被控端（Windows）

1. **捕获**：`Windows.Graphics.Capture` 抓取显示器/窗口，D3D11 Texture2D。
2. **预处理**：缩放/色彩转换（D3D11 Video Processor），按需裁剪到显示器区域；光标单独合成/叠加。
3. **编码**：Media Foundation H.264 硬编 MFT（优先 GPU 硬件 MFT，失败回退软编 `openh264`）。
   - 关键帧间隔 2s；码率自适应 1–8 Mbps；1080p30 默认，1080p60 可选。
   - 后续优化：NVENC/QSV/AMF 直连、4:4:4 文本模式、AV1/HEVC。
4. **打包**：编码输出 Annex-B NAL → 去掉/转换起始码 → 交给 webrtc-rs 的 H.264 Track（RTP 分包、NACK、PLI/FIR、GCC 拥塞控制）。
5. **发送**：SRTP over DTLS；P2P 失败自动走 TURN；带内统计（码率、RTT、丢包、编码耗时）。

### 4.2 主控端

- **PC（Windows / Linux，Flutter Desktop + Rust）**：Rust（`webrtc-rs`）接收视频帧/码流 → 解码（Windows：D3D11VA / Media Foundation；Linux：后续硬解或软解回退）→ 共享内存/平台纹理 → Flutter 纹理渲染；输入与 UI 事件经 `flutter_rust_bridge` 发回 Rust。当前 Linux 过渡壳 `minifb` 直接显示解码后的 RGB 帧。
- **Android**：WebRTC Android SDK 接收 → MediaCodec 硬解 → `SurfaceView` 渲染；触摸/键盘事件封装为 DataChannel 消息发送给被控端。

### 4.3 输入与辅助数据（DataChannel）

| 消息 | 方向 | 说明 |
| --- | --- | --- |
| `input.mouse` | 主控 → 被控 | 绝对/相对移动、按键、滚轮 |
| `input.key` | 主控 → 被控 | 虚拟键码（`KeyA`/`ControlLeft` 等）、按下/抬起 |
| `clipboard.text` | 双向 | 文本剪贴板，可开关 |
| `file.offer` / `file.chunk` / `file.complete` | 双向 | 文件传输（P2 实现，二进制分块） |
| `ping` / `pong` | 双向 | 延迟测量与保活 |

## 5. 安全设计

- **身份**：每台设备首次启动生成 Ed25519 密钥对，设备 ID = 公钥哈希前若干位（可读设备码由服务端映射）。
- **配对**：一次性密码（默认 6 位，5 分钟有效）+ 被控端确认弹窗；首次连接在两端显示 6 位 SAS 确认码（由双方身份公钥与 DTLS 指纹派生）。
- **传输加密**：WebRTC 强制 DTLS-SRTP；DataChannel 走 DTLS。TURN 只转发密文。
- **防中间人**：信令转发的是经过设备身份密钥签名的 SDP 指纹，对端验证签名；信令服务器无法伪造。
- **防滥用**：连接请求限流、密码错误退避、被控端确认、黑名单、操作审计（本地日志）；界面提示防诈骗。
- **隐私**：被控端可开启隐私屏（黑屏/隐藏桌面）与禁用剪贴板；不采集与业务无关的数据。
- **依赖安全**：CI 使用 `cargo-deny` 禁止 GPL/AGPL 许可；定期 `cargo audit`。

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
| Windows 显示 | 多显示器、DPI 缩放、全屏游戏独占 | MVP 主显示器；P2 多屏与 DPI 适配；独占全屏走 WGC 兼容性验证 |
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