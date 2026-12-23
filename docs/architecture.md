# 猫爪远程 · 总体架构

> 状态：v0.1（2026-12-23）· 适用范围：Windows 被控/主控 + Android 主控 · 许可：MIT

## 1. 目标与边界

### 1.1 目标

- **Windows 双角色**：同一个安装包既可被控，也可作为主控端控制其他 Windows。
- **Android 仅主控**：手机控制 Windows，不做 Android 被控端。
- **无公网 IP 可用**：家庭宽带、公司内网、4G/5G 网络下均可建立连接。
- **配置简单**：被控端安装后只需把设备码 + 密码/二维码给对方；主控端输入设备码或扫码。
- **低延迟**：优先 UDP P2P 直连；直连失败才走 TURN。
- **端到端加密**：媒体与数据在两端之间加密，信令服务器与 TURN 都无法解密内容。
- **MIT 协议**：仓库内代码与新增依赖均满足 MIT 兼容要求。

### 1.2 MVP 非目标

- Android 被控端、iOS、macOS、Linux、Web 客户端
- 4K/144Hz、游戏级手柄、远程打印、远程摄像头
- 账号云同步、企业设备管理后台（P2 之后）
- 保证任意 NAT 组合都能直连（打洞失败必须接受中继）

## 2. 角色与组件

```
┌──────────────────────────── Windows 10/11 ────────────────────────────┐
│  WinUI 3 UI (C#)                                                      │
│   ├─ 主控窗口：设备码/扫码、画面、键鼠、文件面板                         │
│   ├─ 被控设置：设备码、一次性密码、确认弹窗、权限                       │
│   └─ Rust Core (cdylib, C ABI)                                        │
│        ├─ 捕获：Windows.Graphics.Capture (WGC)                         │
│        ├─ 编码：Media Foundation H.264 硬编 MFT                        │
│        ├─ 输入：SendInput (windows-rs)                                 │
│        ├─ WebRTC：webrtc-rs（ICE/DTLS/SRTP/DataChannel）               │
│        └─ 解码/渲染：D3D11VA / 共享纹理 → SwapChainPanel               │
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

- **Windows**：webrtc-rs 接收 H.264 → 硬解（D3D11VA / Media Foundation）→ 共享纹理 → WinUI 3 `SwapChainPanel` 渲染。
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
| WinUI 3 | 无官方 Rust 绑定 | C# 写 UI；Rust 编译为 `cdylib`，C ABI + P/Invoke |
| Android | 无被控需求；仅主控 | 省掉 MediaProjection/无障碍权限，只做解码渲染与输入回传 |
| Android 网络 | 切网/后台限制 | 连接页保持前台；监听网络变化，ICE restart；切网后 3 秒内恢复 |
| 国内网络 | UDP 丢包/限速、跨运营商、Cloudflare 绕境外 | 信令可换自建节点；TURN 自建境内；保留 TURN over TLS 443 |

## 8. 关键指标（MVP 验收）

- 安装到看到第一帧 ≤ 30 秒（输入设备码/扫码流程）。
- 1080p30 默认画质，典型家宽 P2P 端到端延迟 ≤ 80ms，局域网 ≤ 50ms。
- 打洞成功率与 TURN 回落比例有基线数据；回落可用且无需用户干预。
- 连续 60 分钟会话不掉线；断线重连 ≤ 3 秒。
- 被控端 1080p30 编码 CPU 占用 ≤ 15%（4 核现代 CPU，硬件编码）。
- 无入站端口；媒体全程 DTLS-SRTP；依赖无 GPL/AGPL。