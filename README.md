# 猫爪远程

开源、免公网 IP、配置简单的远程桌面：**Windows / Linux 双角色 PC + Android 主控**。

- 项目代号：猫爪远程（Maozhua Remote）
- 许可证：[MIT](LICENSE)
- 当前阶段：**v0.1.0 技术预览版（局域网直连）**——信令服务、Windows / Linux 被控端、PC Flutter Desktop 真实 FFI 会话与 Android 主控均已实现并经局域网实测；Cloudflare 公网穿透与真实 DDNS/ACME 账号联调暂缓，留待后续版本
- 下载：[GitHub Releases](https://github.com/kankejiang/CatClawRemote/releases)

## Airhand 移植能力（Windows 被控端 + Android 主控）

在保持现有 WebRTC 传输不变的前提下，已按 P0–P5 路线补齐：

- **P0**：Android 本地光标真实形状/位置绘制；
- **P1**：Windows MFT 枚举/诊断与 `--encoder software`；Linux `--encoder vaapi` 接入 Intel 核显 H.264；
- **P2**：仅观看、文件/文件夹队列发送（Android 多选、桌面拖拽、进度/速度/剩余时间）、剪贴板图片、桌面本地光标、前台保活、灵敏度/滚动速度、HUD 折叠、显示器快速切换、被控端离线持续重连；
- **P3**：Android/Windows PC 主控端接收 Opus 系统音频（Windows 经 FFI 自适应抖动缓冲 + cpal 播放）、静音/恢复与音量；保留诊断用 440Hz 测试音；
- **P4**：Windows ConPTY / Linux Unix pty 远程终端（ANSI/VT 输出、resize、管道回退）、终端输入/输出独立 DataChannel、Flutter Desktop/Android 终端面板、断线重连保留、命令历史；
- **P5**：远程应用窗口（PrintWindow/WGC）捕获与移动坐标跟随、窗口滚轮/侧键/非前台键盘输入、窗口关闭自动回退桌面、`--keep-awake` 保持唤醒。

已验证项、未完成项与环境限制见
[`docs/airhand-verification-status.md`](docs/airhand-verification-status.md)，
分阶段实现计划见 [`docs/airhand-porting-plan.md`](docs/airhand-porting-plan.md)。

## 为什么是猫爪远程

| 痛点 | 猫爪远程的做法 |
| --- | --- |
| 家里/公司没有公网 IP | 信令走 Cloudflare Tunnel（仅 `wss://` 信令，不经过任何音视频流） |
| 配置复杂 | 被控端装好即出设备码；主控端输入设备码或扫码连接 |
| 远程桌面延迟高 | WebRTC ICE 打洞 UDP 直连，失败自动 TURN 兜底 |
| 双栈网络互通 | 同时收集 IPv4/IPv6 candidate；域名解析 A + AAAA，Happy Eyeballs 并发建连 |
| 已有域名/DDNS | 支持域名或 IP 直连；被控端可选内置 DDNS 更新（IPv4 A + IPv6 AAAA） |
| 闭源/私有化困难 | MIT 协议，客户端、核心与信令服务全部开源 |

## 架构（定稿）

```
Android 主控端 ┐
               ├─ WSS(443) 信令 ─► Cloudflare 边缘 ─Tunnel─► Rust 信令服务
PC 主控端（Flutter）┘                     │
                                         └─ 交换 SDP / ICE candidates / TURN 凭证

主控端 ◄──── WebRTC ICE 打洞成功：UDP 直连 ────► PC 被控端（Windows / Linux）
   └──────── 打洞失败：TURN 中继（兜底）──────────┘
```

职责边界：

- **Cloudflare Tunnel**：只承载信令（WebSocket），转发 SDP、ICE candidates、TURN 短期凭证，不承载音视频。
- **STUN**：采集公网映射地址（`srflx` candidate）。
- **ICE**：UDP 打洞；直连时数据不经过任何服务器。
- **TURN**：打洞失败时中继，候选为 Cloudflare Realtime TURN 或自建 coturn。
- **WebRTC**：DTLS-SRTP 端到端媒体加密；输入、剪贴板、文件走 DataChannel。
- **双栈**：ICE 同时收集 host/srflx 的 IPv4 与 IPv6 candidate；纯 IPv6 ↔ 纯 IPv4 无法直连时由双栈 TURN 兜底。
- **域名直连**：主控端可输入域名（同时查 A/AAAA）或 IP，直连被控端内置的 WSS 信令网关，不依赖 Cloudflare；被控端可选 DDNS 自动更新 A/AAAA 记录。

## 技术栈

| 模块 | 技术 |
| --- | --- |
| PC 前端（Windows / Linux） | Flutter Desktop（Dart + Flutter）+ Rust FFI，`apps/desktop/` 已接入真实会话、H.264 软件解码/平台纹理、键鼠输入、剪贴板、文本输入、文件传输与自动重连（见 ADR-0003） |
| PC 后端（当前优先 Linux） | Rust：X11 截屏 + XTEST 输入注入（`mz-linux`）；`minifb` 主控窗口降级为调试/验证工具 |
| Windows 核心/被控端 | Rust：`Windows.Graphics.Capture`（WGC，失败回退 GDI BitBlt）+ Media Foundation H.264 编码（硬件 MFT 优先、TWCC/GCC 自适应码率）+ SendInput 键鼠注入 + 剪贴板同步（`mz-win-core` / `mz-host`）；视频走 WebRTC H.264 视频轨，JPEG over DataChannel 回退 |
| Android 主控端 | Kotlin + Jetpack Compose + WebRTC Android SDK |
| 信令服务 | Rust（axum + WebSocket） |
| 前后端桥接 | `flutter_rust_bridge`（Flutter ↔ Rust FFI） |
| 媒体与传输 | WebRTC（Windows→Android、Linux→Linux 主控：H.264 视频轨 + `control` DataChannel；Linux 保留 JPEG over DataChannel 回退） |
| 信令入口 | Cloudflare Tunnel |
| 中继兜底 | Cloudflare Realtime TURN / 自建 coturn |

## 仓库结构

```
猫爪远程/
  LICENSE                         # MIT
  README.md
  Cargo.toml                      # Rust workspace
  docs/
    architecture.md               # 总体架构与数据流
    protocol.md                   # 信令协议与 DataChannel 协议 v0.1
    development-plan.md           # 开发计划（里程碑、WBS、验收指标、风险）
    security-review.md            # 威胁建模与安全评审报告（T6.4）
    privacy.md                    # 隐私说明（T6.4/T6.5）
    adr/0001-architecture-decisions.md
    adr/0002-dual-stack-domain-ddns.md
    adr/0003-pc-flutter-rust.md   # PC 端 Flutter Desktop + Rust
  crates/
    mz-acme/                      # 直连证书 ACME/Let's Encrypt HTTP-01 签发与续期
    mz-core/                      # 协议、信令客户端、会话状态
    mz-ddns/                      # 被控端 DDNS 更新器（STUN 双栈探测 + Cloudflare/DuckDNS/RFC 2136）
    mz-lan/                       # 局域网直连：本地信令网关 + WebRTC 会话 + DataChannel
    mz-linux/                     # Linux PC 端：X11 截屏/XTEST 注入/JPEG 帧/主控窗口
    mz-win-core/                  # Windows 被控：WGC/GDI 截屏、H.264 编码、SendInput 注入与局域网会话
    mz-host/                      # Windows 被控端 CLI 入口（打印设备码/密码/局域网地址）
  server/
    signaling/                    # Rust 信令服务
  apps/
    desktop/                      # Flutter Desktop 前端（Windows / Linux，界面首版，模拟数据）
    linux/                        # Linux PC 端后端说明（实现位于 crates/mz-linux）
    windows/                      # 旧 WinUI 3 占位说明（已被 apps/desktop 取代）
    android/                      # Kotlin 工程（Android Studio）
  infra/
    cloudflare/                   # 部署指南（Cloudflare Tunnel 配置/边界）+ config.example.yml
    docker/                       # 信令服务 Dockerfile 与 docker-compose.yml
    systemd/                      # mz-signaling.service / cloudflared-mz.service
    scripts/                      # healthcheck.sh（/healthz 巡检）
```

## 本地局域网 / 直连 WSS（已可用，不依赖 Cloudflare）

被控端可启动本地信令网关：默认明文 `ws://0.0.0.0:8080/ws`（PoC/隔离测试网）；开启直连模式 `--direct` 时使用 `wss://0.0.0.0:8443/ws`（TLS 自签名证书持久化 + 客户端 SHA-256 证书指纹固定校验 TOFU），并尝试自动添加 Windows 防火墙 TCP 入站规则。双方用 WebRTC host candidate 建立 DTLS + DataChannel（`control`），并完成 `ping/pong` 验证。

```bash
# 终端 1：明文 PoC 被控端（打印局域网地址、设备码、随机密码）
cargo run -p mz-lan --bin mz-lan-host -- --bind 0.0.0.0:8080
# 终端 2：明文主控端
cargo run -p mz-lan --bin mz-lan-connect -- \
  --url ws://<主机局域网IP>:8080/ws --device-id MZ-LAN --password <主机打印的密码>

# 直连 WSS（TLS + 指纹固定，默认 :8443；证书持久化在 --tls-cert-dir）
cargo run -p mz-lan --bin mz-lan-host -- --direct --tls-san pc.example.com
cargo run -p mz-lan --bin mz-lan-connect -- --url wss://<IP或域名>:8443/ws \
  --tls-fingerprint <主机打印的64位SHA-256指纹> --device-id MZ-LAN --password <密码>

# Windows 被控端直连模式（打印 wss 地址与证书指纹；Android 可直接输入 wss:// 并在首次连接确认指纹）
mz-host --direct --tls-cert-dir <证书目录> --tls-san pc.example.com
```

当前限制：直连模式已完成主机侧 WSS/TLS、自签名证书持久化与客户端指纹固定校验（`ControllerConfig.tls_fingerprint` / `SignalClient::connect_pinned`），Rust 信令客户端已接入 `mz-core::resolver` 双栈解析（hickory 并发 A+AAAA、TTL 缓存、失败强制刷新、可选 DoH）与 RFC 8305 Happy Eyeballs v2，以及 Android 域名直连入口（`wss://` 输入、A/AAAA 解析、首次证书指纹确认与 TOFU 持久化）；设备身份已升级为持久化 Ed25519（Windows/Linux/Android 三端互通），`hello/connect_request` 携带真实公钥，`offer/answer` 对 DTLS 指纹签名并在对端验签，双方计算 6 位 SAS 确认码；首次配对在 Android 弹出 SAS 确认弹层，“信任此设备”后保存配对记录（主机公钥/名称/SAS），已配对主机重连跳过确认但仍执行签名验签，Rust 端 CLI 打印 SAS 并持久化 `paired-devices.json`（`--pairing` 可指定文件）；被控端确认（T6.3）默认在终端提示主控信息并等待 `y/N`（`--auto-accept` 可关闭，仅测试/受信环境），会话进行中收到新请求回复 `busy`，一次性密码错误返回 `bad_password`、连续 5 次错误进入指数退避并返回 `rate_limited`；ACME 自动证书已实现（`mz-acme`：RFC 8555 HTTP-01 签发/续期、证书链发送与直连网关热重载，`--acme-config`；本地模拟 ACME CA 验证通过，真实 Let's Encrypt 需域名与 80 端口待联调，见 [crates/mz-acme/README.md](crates/mz-acme/README.md)）；DDNS 更新器已实现（`mz-ddns`：STUN 双栈探测 + Cloudflare/DuckDNS/RFC 2136、变更才更新、Windows DPAPI 凭证、`--ddns-config`，见 [crates/mz-ddns/README.md](crates/mz-ddns/README.md)）；单会话、Flutter Desktop 图形确认弹窗仍为当前限制。防诈骗提示（Android 首页/「我的」+ 各被控端启动/确认提示）、日志脱敏、威胁建模与隐私说明已完成，详见 [docs/security-review.md](docs/security-review.md)、[docs/privacy.md](docs/privacy.md) 与 [crates/mz-lan/README.md](crates/mz-lan/README.md)。

## Linux PC 端（X11，局域网远程桌面，当前可用）

PC 端正式前端已确定为 **Flutter Desktop**，后端继续用 Rust（ADR-0003）。当前先用 Linux 端跑通完整远程桌面闭环，Windows/Linux 共用同一套 Flutter UI 与 Rust 核心：

- **被控端**（`mz-linux-host`）：X11 根窗口截屏 → 按比例缩小并 16 像素对齐 → **OpenH264 H.264 编码**（Baseline + ScreenContentRealTime CBR，初始码率按质量档位 600 kbps–6 Mbps，GCC/TWCC 带宽估计 + RR 丢包/发送阻塞自适应在线更新码率）→ WebRTC H.264 视频轨；主控 offer 无视频段或编码器初始化失败时回退 JPEG over DataChannel（分片 + `frame_ack` 背压 + 15 秒看门狗）→ 接收主控键鼠 JSON 并调用 XTEST 注入，响应 `ping/pong` 与 `config`（动态调整 fps/max_width/quality 并重建编码器）；指定 `--file-dir <目录>` 时复用 `mz_lan::FileReceiver` 接收主控端发送的文件（独立 `file` DataChannel、64KB 分块、SHA-256 校验与断点续传；未启用时回复 `file_transfer_disabled`）；会话期间在主控端与本机 X11 `CLIPBOARD` 选区之间双向同步剪贴板纯文本（T3.5/T4.4，仅内存、连接基线不主动发送、可关闭）。编解码使用 BSD-2-Clause 的 OpenH264，不使用 GPL 的 libx264。
- **主控端**（`mz-linux-controller`，过渡调试壳）：连接局域网网关，默认 offer 携带 `recvonly` H.264 视频 transceiver → RTP 解包 + OpenH264 解码为 RGB → `minifb` 窗口显示（`--no-video` 回退 JPEG）；左上角 HUD 每秒显示 `H264/JPEG fps/kbps/RTT`，DataChannel 每秒 `ping/pong` 统计 RTT；采集鼠标移动/左中右键/滚轮与键盘边沿 → 归一化坐标与 X11 keysym 发回被控端；对端断开或 15 秒无画面时自动关闭窗口退出。支持 `--headless` 无界面收帧验证（保存解码帧并输出 HUD 统计）。正式 PC 界面由 `apps/desktop` 的 Flutter Desktop 前端替代。

```bash
# 终端 1：被控端（需要 X11/Xorg 会话与 XTEST 扩展，桌面会话或 Xvfb 均可）
cargo run -p mz-linux --bin mz-linux-host -- --bind 0.0.0.0:8080

# 终端 2：主控端（图形窗口，需要 X11 会话）
cargo run -p mz-linux --bin mz-linux-controller -- \
  --host <被控端IP> --port 8080 --device-id MZ-LINUX --password <被控端打印的密码>

# 无桌面环境验证收帧（H.264 解码/JPEG 回退均可；保存最后一帧 JPEG 并输出 HUD 统计）
cargo run -p mz-linux --bin mz-linux-controller -- \
  --host <被控端IP> --device-id MZ-LINUX --password <密码> --headless --seconds 5 --save-frame frame.jpg

# 仅使用 JPEG over DataChannel（不协商视频轨）
cargo run -p mz-linux --bin mz-linux-controller -- \
  --host <被控端IP> --device-id MZ-LINUX --password <密码> --no-video --headless --seconds 3
```

当前 Linux 版边界：仅 X11/Xorg（Wayland 待接入 xdg-desktop-portal + PipeWire）；明文 `ws://`、自动确认、单会话；视频默认 H.264 视频轨（OpenH264 软件编解码 + TWCC/GCC 码率自适应，未接 VAAPI 硬编），旧主控/`--no-video` 回退 JPEG；不支持多显示器与音频；文件接收需 `--file-dir <目录>` 显式启用（主控发送端为 PC Flutter 桌面文件面板，T4.8）；剪贴板纯文本双向同步已支持（X11 `CLIPBOARD` 选区，T3.5/T4.4）；主控快捷键/组合键通过 X11 keysym 注入。详见 [crates/mz-linux/README.md](crates/mz-linux/README.md) 与 [apps/linux/README.md](apps/linux/README.md)。

## Android 控 Windows（局域网真实会话，当前可用）

Android 主控端与 Windows 被控端已打通真实链路：OkHttp WebSocket 完成局域网信令（hello → connect_request → session_started → offer/answer），Android WebRTC SDK 与 `webrtc-rs` 建立 host candidate 直连的 DTLS 连接。画面默认经 **WebRTC H.264 视频轨**传输：Windows 端用 `Windows.Graphics.Capture`（WGC，D3D11 帧池 + 暂存纹理回读，含光标，初始化失败自动回退 GDI BitBlt）截取主屏幕 → 缩放/16 像素对齐 → Media Foundation H.264 编码（低延迟 CBR，默认 1280×592 @ 10 fps）→ `TrackLocalStaticSample` 打包 RTP；Android 端 offer 携带 recvonly 视频 transceiver，通过 `DefaultVideoDecoderFactory`/MediaCodec 解码并用 `SurfaceViewRenderer` 渲染（与解码工厂共享同一 `EGL` 上下文），HUD 通过 `getStats()` 的 `inbound-rtp` 统计 fps/kbps 并显示「H.264 视频」。当主控 offer 不含视频或编码器初始化失败时，自动回退为原 JPEG over DataChannel 分片（`frame_ack` 背压）路径；输入、画质 `config`、剪贴板 `clipboard`、`ping/pong` 仍走 `control` DataChannel。连接后 Android 自动切换**横屏 + 沉浸式全屏**，整个远端画面即触控区（直接映射坐标，不再使用触控板）：单击左键、双击左键双击、长按震动后直接松开为右键、长按震动后滑动为左键拖拽（超过 touch slop 才进入拖拽，微小抖动仍判定为右键）、双指上下滑动为滚轮、双指捏合为本地缩放（1×–4×，放大后双指拖动平移，点击坐标仍映射到正确远端位置）；虚拟键盘/修饰键/断开在底部悬浮控制栏（底栏也保留左键/右键按钮作为备用），虚拟键盘支持 Fn 切换 F1–F12、123 切换数字符号层，发送归一化鼠标、滚轮与 X11 keysym 事件，Windows 端用 `SendInput` 注入。点击左上角 HUD 可循环切换画质档位：自动（1280×592 · 10 fps · 2.6 Mbps）/ 高清（1600×736 · 12 fps · 3.12 Mbps）/ 流畅（960×448 · 8 fps · 2.0 Mbps），通过 `config` 控制消息动态调整被控端并重建 H.264 编码器；被控端通过 `ping/pong` 回显用于 RTT 统计。剪贴板纯文本双向同步（`clipboard` 消息，单条上限 8000 字、去回声，可在「我的」关闭）。支持外接鼠标：悬停移动远端光标、左/右/中键（含按下拖拽）、纵向/横向滚轮；按键协议 1 左键/2 中键/3 右键/4 后退/5 前进（Windows 端映射 XBUTTON1/2、Linux X11 映射按钮 8/9；Android 14 鼠标后退侧键会被系统当作返回键，前进侧键被系统丢弃）。会话异常断开时保持会话页并自动重连（最多 3 次，居中提示「连接中断，正在重连（n/3）…」），支持网络回调与前后台生命周期。支持域名/IP 直连：首页可填 `wss://域名或IP:8443/ws`，先解析 A/AAAA（系统 DNS，可用可替换 `Dns`）并展示解析结果；首次连接以只读 TLS 探测捕获叶证书 SHA-256 指纹并弹出确认弹层，用户核对主机终端打印的指纹后信任并持久化（TOFU，按 `host:port`）；后续连接与自动重连使用自定义 `PinnedTrustManager`/`HostnameVerifier` 严格校验叶证书指纹，指纹变化直接拒绝并提示（仅允许明确清除信任记录后重新确认）。Windows 被控端还接入基于 RTCP TWCC/GCC 与 RR 丢包的 H.264 码率自适应：网络拥塞时在线下调目标码率、恢复后逐步回升至当前画质档位目标（不重建编码器，HUD 实时 kbps 随之下调/回升）。T6.1 起 Android 使用持久化 Ed25519 设备身份（`DeviceIdentity.kt` + 纯 Kotlin `Ed25519.kt`，无新增第三方依赖）：`hello/connect_request` 携带真实公钥，对 offer 的 DTLS 指纹签名，校验主机 answer 签名失败时发送 `fingerprint_verify_failed` 并断开，校验通过后计算 6 位 SAS 确认码并记录日志。T6.2 起首次连接未配对主机时弹出「首次配对 · 核对确认码」底部弹层（显示主机名、格式化 SAS 与主机公钥标识），核对后点击「信任此设备」将主机公钥写入 `SharedPreferences`（`device_pairings`）并继续建连，取消则发送 `user_rejected` 并返回首页；已配对主机重连自动跳过 SAS 弹层（`已配对主机，跳过 SAS 确认`）但仍执行签名验签；「我的」页新增已配对设备列表，可查看配对 SAS/公钥并「忘记」。T6.3 起连接失败原因映射为中文提示：临时密码错误 / 临时密码已过期 / 主机拒绝了连接 / 主机正忙 / 尝试过于频繁请稍后再试，并配合被控端终端确认与 `busy` 拒绝、密码错误退避联调。T6.5 起首页常驻「防诈骗提示」横幅、「我的」页新增防诈骗卡片与「隐私与安全」说明（端到端加密 · 本地保存身份/配对 · 不采集业务数据）；Android 清单设置 `allowBackup=false`，身份/配对/TOFU 不进入系统云备份。

```powershell
# Windows 被控端（需要交互式桌面会话；首次运行需允许防火墙入站）
# --permanent-code 为 MZP1. 开头的加密永久连接码（旧 --password 作为别名，不指定时自动生成并持久化）
cargo run -p mz-host --release -- --bind 0.0.0.0:8080
# 启动后打印示例：
# 局域网信令: ws://10.0.0.110:8080/ws
# 永久连接码: MZP1.<经过 AES-256-GCM 加密的长令牌，内含设备码/设备名/签发时间>
# 临时连接码: 482913（6 位数字，仅本次会话有效，会话结束后立即失效）
# 本机实时状态同时写入 host-state.json，PC 桌面端「本机被控」页读取展示，点击连接码可弹窗查看并复制
```

```powershell
# Windows 被控端直连模式（WSS + 自签名证书 + 指纹固定；默认监听 0.0.0.0:8443）
cargo run -p mz-host --release -- --direct --tls-cert-dir <证书目录> --tls-san pc.example.com
# 启动后打印示例：
# 直连 WSS 信令: wss://10.0.0.110:8443/ws
# 证书指纹 (SHA-256): fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229
```

Windows 服务模式（管理员终端；LocalSystem 开机自启，按活动登录会话监督交互 Agent，默认服务名 `CatClawRemoteHost`）：

```powershell
# 安装并启动服务（后台无终端确认，必须显式 --auto-accept；未给 --permanent-code 时会由服务配置持久化保存永久连接码）
cargo run -p mz-host --release -- --install-service --auto-accept --bind 0.0.0.0:8080
cargo run -p mz-host --release -- --service-status
cargo run -p mz-host --release -- --uninstall-service
```

服务配置（普通 Agent 参数 + DPAPI 机器作用域加密的一次性密码，密码不进 Agent 命令行）位于 `%ProgramData%\CatClawRemote\service.json`，服务日志位于 `%ProgramData%\CatClawRemote\logs\service.log`，Agent 日志位于 `%LOCALAPPDATA%\CatClawRemote\logs\agent.log`；服务部署建议显式传入共享的 `--identity`、`--pairing`、`--tls-cert-dir` 路径。当前已实测服务安装/自动启动/退出退避重启/停止卸载与登录界面 SYSTEM 回退 Agent 拉起；已登录用户会话、登录界面真实主控连接及 UAC/锁屏安全桌面输入待后续验证（见 [docs/screenshots/service/verification.txt](docs/screenshots/service/verification.txt)）。

Android 端（`apps/android` 构建并安装 `app-debug.apk`）打开首页，填写被控电脑 IP 或域名（如 `10.0.0.110` 或 `pc.example.com`，支持 IPv4 / IPv6 / DDNS 域名）与连接码（`MZP1.` 加密永久长令牌或 6 位临时连接码），点击「连接电脑」：连接成功后自动进入横屏全屏会话。公网 WSS 直连可填写 `wss://域名或IP:8443/ws`，首次连接需核对并信任证书指纹；临时连接码在本次会话结束后失效，客户端会停止自动重连并提示。手势：**单击**=左键单击，**双击**=左键双击，**长按震动后直接松开**=右键单击，**长按震动后滑动**=按住左键拖拽，**双指上下滑动**=滚轮，**双指捏合**=本地缩放（放大后双指拖动平移）；底栏提供左键/右键/ Ctrl/Alt/Del/Win/Tab/Esc/键盘/断开；键盘内 Fn 切 F1–F12、123 切数字符号层；点击左上角 HUD 切换画质档位；剪贴板文本自动双向同步（「我的」可关闭），断线后自动重连并显示重连进度。也可用 Windows 端启动参数自定义 `--device-id`、`--password`、`--fps`、`--max-width`、`--quality`、`--direct`、`--tls-cert-dir`、`--tls-san`；Android 默认 `usesCleartextTraffic=true` 仅用于局域网 `ws://` PoC，`wss://` 直连使用 TOFU 证书指纹校验。

当前边界：局域网 `ws://`（仅隔离/受信网络，启动时提示安全警告）与直连 `wss://`（自签 + TOFU）均可用、单主控会话；被控端默认终端 `[y/N]` 确认（`--auto-accept` 仅测试/受信环境）；画面默认 H.264 视频轨（WGC 捕获、初始化失败回退 GDI，Media Foundation H.264 编码：硬件 MFT 优先并解锁异步 MFT、不可用/失败时回退软件 MFT，响应 RTCP PLI/FIR 按需输出 IDR），JPEG 帧保留为回退（960/1280/1600 宽档位）；默认抓主显示器，可用 `--monitor primary|编号` 选择其他显示器（`--list-monitors` 列出编号/名称/分辨率/位置/主显示器标记与 DPI 缩放；WGC 画面含光标，GDI 回退不含光标）；剪贴板同步纯文本（单条最多 8000 字）与图片（JPEG ≤160KB，Windows/Android）；断线后快速重连 3 次，仍失败则进入离线退避等待；Windows 被控端支持多显示器枚举/选择与 Per-Monitor V2 DPI 感知（`--list-monitors` / `--monitor primary|编号`，捕获、输入坐标与 `--privacy-screen` 均作用于所选显示器；Linux 多显示器待补；当前验证环境为单虚拟显示器，真实多屏人工验证待补）；Windows 与 Linux 被控端已支持文件接收（`mz-host`/`mz-linux-host --file-dir <目录>` 显式启用，默认关闭；`mz-lan` 提供 `send_file`/`FileReceiver`：独立 `file` DataChannel、64KB 分块、SHA-256 校验、跨会话断点续传、文件名安全校验与不覆盖冲突；PC 桌面主控端在会话工具栏「文件」打开文件传输面板，输入本地路径经 Rust FFI `send_file` 发送并展示本次发送记录/状态/Toast，已在 Linux 真实端到端验证；PC 桌面图形文件选择器（Linux GTK / Windows `GetOpenFileNameW` 原生文件对话框，仅返回所选路径）、进度/暂停/取消与接收端磁盘空间预检（`insufficient_space` 拒绝并中文提示）已完成并在 Linux 真实端到端验证；终端被控端默认逐文件 y/N 确认（`file_confirm` 随人工确认开启、`--auto-accept` 默认关闭、`--file-confirm` 可强制；拒绝回复 `user_rejected` 并中文提示，Windows 服务/Agent 禁止强制确认）已完成并在 Linux PTY 真实端到端验证；GUI 被控端确认弹窗与被控端到主控端文件回传待后续；Android 文件面板已支持多文件/文件夹队列，桌面端已支持拖拽）；Windows 被控端支持系统声音采集（`mz-host --audio` 显式启用，默认关闭：WASAPI loopback 采集默认播放设备混音 → 48 kHz 立体声 Opus 20ms 帧/96 kbps → WebRTC `audio/opus` 音频轨；不采集麦克风、不落盘，需主控 offer 含 `m=audio`；Android/Flutter Desktop/Linux 主控端音频播放与开关 UI 待后续）；不支持麦克风与 GUI 被控端确认弹窗；直连模式支持自签 + 指纹固定或 ACME HTTP-01 自动申请/续期（`--acme-config`，真实域名/80 端口联调待补）；Windows 被控端支持 `--privacy-screen` 隐私屏（远端会话期间本地显示器黑屏并排除抓屏、会话结束自动关闭）；Linux 被控端支持 `--privacy-screen` 隐私屏（X11 全屏黑色覆盖窗口 + 可选空白光标，本地显示器与主控端远端画面均为黑色，会话结束自动恢复，已在 Debian 双 Xvfb 真实端到端验证）；被控端支持 `--ddns-config` 启用 DDNS 更新（Cloudflare/DuckDNS/RFC 2136，Cloudflare/DuckDNS 以本地模拟 API 验证，真实账号联调待 Token）；Android 最近连接与已配对电脑均为本机真实持久化记录（不含演示数据），真实扫码/自动发现/应用内允许或拒绝连接请求尚未实现（对应演示入口已移除）；PC Flutter 前端在加载到 `mz_ffi` 动态库并使用「域名/IP 直连」时已接入真实 Rust FFI 会话：优先协商 H.264 视频轨并由 Rust OpenH264 软件解码为 RGBA 帧经 `RawImage` 显示（不支持视频时显示 JPEG 回退帧 `Image.memory`）、真实诊断/历史与鼠标/键盘输入转发，直连 TOFU 信任记录持久化到本机用户目录 `direct-trust.json`（仅主机键与叶证书 SHA-256）；真实 H.264 视频轨端到端已有本地 HostRuntime 集成测试覆盖；设备码模式在动态库可用时使用设置页配置的信令服务器地址（默认 `ws://127.0.0.1:8080/ws`，仅内存）启动真实会话（未加载动态库时仍为模拟界面）；H.264 视频轨解码后的 RGBA 帧优先经 Flutter 原生平台纹理（Linux `FlPixelBufferTexture` 已实测，Windows 软件像素缓冲纹理桥已实现并语法检查）由 Rust C ABI `mz_ffi_copy_latest_rgba` 直接拉取显示，原生桥不可用时回退 `RawImage`；Linux runner 已通过 CMake 自动构建并打包 `libmz_ffi.so`；T4.4 键盘支持 CapsLock/NumLock/小键盘/F13–F24 与单码点 Unicode（Windows `SendInput Unicode`/Linux X11 空闲 keycode 临时映射）、相对指针模式与快捷键说明弹窗已在 Linux 真实端到端验证；T4.8 文件传输面板（路径输入、Rust FFI `send_file`、发送记录、进度/暂停/取消并保留断点续传）与 Linux 被控端 `--file-dir` 文件接收已在 Linux 真实端到端验证；T4.5/T5.6 真实会话意外断开自动重连（最多 3 次、重连界面与失败提示、遵循 `autoReconnect`、手动断开取消）已在 Linux 真实端到端验证；T3.5/T4.4 剪贴板文本双向同步（主控端 700ms 轮询、基线不发送、去回声、工具栏「剪贴板」开关与 Linux 被控端 X11 `CLIPBOARD` 选区）已在 Linux 双 Xvfb + xclip 真实端到端验证；T4.4 文本输入面板（本地输入法组合后整段发送，ASCII US 布局/Shift、中文全角标点与 Unicode keysym、换行/制表符、4096 字符上限）已在 Linux 双 Xvfb + xev 真实端到端验证；Windows D3D11VA/GPU 共享纹理与实机运行验证、真实被控端长时 H.264 性能基准、远端画面内联输入法/多指手势、文件回传与 Windows 自动打包实跑待后续；Windows 主控端与安卓被控端尚未实现。安全评审/隐私说明见 [docs/security-review.md](docs/security-review.md)、[docs/privacy.md](docs/privacy.md)；实测截图与日志见 [docs/screenshots/android-windows/](docs/screenshots/android-windows/verification.txt)。

## 本地运行信令服务（设备码模式 / 开发用）

```bash
cargo run -p mz-signaling
# 默认监听 127.0.0.1:8080；健康检查：curl http://127.0.0.1:8080/healthz
```

协议与配置（TURN、限流、TTL 等环境变量）见 [docs/protocol.md](docs/protocol.md)。

## 文档

- [总体架构](docs/architecture.md)
- [协议草案 v0.1](docs/protocol.md)
- [开发计划](docs/development-plan.md)
- [部署指南（Cloudflare Tunnel + systemd / Docker + 健康检查）](infra/cloudflare/README.md)
- [开发环境搭建](docs/dev-setup.md)
- [安全评审报告（T6.4）](docs/security-review.md)
- [隐私说明](docs/privacy.md)
- [PC 前端（Flutter Desktop，apps/desktop）](apps/desktop/README.md)
- [ACME 证书签发与续期（T1.8）](crates/mz-acme/README.md)
- [被控端 DDNS 更新器（T3.11）](crates/mz-ddns/README.md)
- [文件传输后端验证记录（T3.9）](docs/screenshots/file-transfer/verification.txt)
- [系统音频后端验证记录（T3.7）](docs/screenshots/audio/verification.txt)
- [当前开发状态与 RC 审计](docs/airhand-release-candidate.md)
- [Windows 服务（SYSTEM + 会话内 Agent）验证记录（T3.8）](docs/screenshots/service/verification.txt)
- [PC 前端多显示器与域名直连验证记录（T4.6/T4.7）](docs/screenshots/desktop-t4-6-7/verification.txt)
- [Rust FFI 边界验证记录（T4.2，flutter_rust_bridge + mz-ffi）](docs/screenshots/ffi/verification.txt)
- [PC 前端真实 FFI 会话与键鼠采集验证记录（T4.3 阶段一 / T4.4）](docs/screenshots/desktop-ffi-session/verification.txt)
- [PC 主控端 H.264 软件解码与 RGBA 帧显示验证记录（T4.3 阶段二）](docs/screenshots/desktop-ffi-h264/verification.txt)
- [PC 主控端真实 H.264 视频轨端到端与直连 TOFU 持久化验证记录（T4.3/T4.7）](docs/screenshots/desktop-ffi-e2e-tofu/verification.txt)
- [PC 主控端平台纹理渲染、runner 自动构建与 Linux 被控端直连验证记录（T4.3 阶段三/FD-6）](docs/screenshots/desktop-platform-texture/verification.txt)
- [PC 主控端设备码模式真实 FFI 会话与信令服务器配置验证记录（T4.5/T4.3）](docs/screenshots/desktop-device-code/verification.txt)
- [PC 主控端键鼠输入完善（扩展键位/Unicode/相对指针/快捷键说明）验证记录（T4.4）](docs/screenshots/desktop-input/verification.txt)
- [PC 主控端文件传输面板与 Linux 被控端文件接收验证记录（T4.8/L11）](docs/screenshots/desktop-file-transfer/verification.txt)
- [PC 主控端真实会话自动重连验证记录（T4.5/T5.6）](docs/screenshots/desktop-reconnect/verification.txt)
- [PC 主控端与 Linux 被控端剪贴板文本双向同步验证记录（T3.5/T4.4）](docs/screenshots/desktop-clipboard/verification.txt)
- [PC 主控端文本输入面板验证记录（T4.4）](docs/screenshots/desktop-text-input/verification.txt)
- [PC 主控端文件传输进度、暂停/继续与取消验证记录（T4.8/L11）](docs/screenshots/desktop-file-progress/verification.txt)
- [PC 主控端文件传输图形文件选择器验证记录（T4.8/L11）](docs/screenshots/desktop-file-picker/verification.txt)
- [PC 主控端文件传输接收端磁盘空间预检验证记录（T4.8/L11）](docs/screenshots/desktop-file-space/verification.txt)
- [被控端文件传输逐文件确认验证记录（T4.8/L11）](docs/screenshots/desktop-file-confirm/verification.txt)
- [Linux 被控端隐私屏验证记录（L9）](docs/screenshots/linux-privacy-screen/verification.txt)
- [第三方依赖许可清单](THIRD_PARTY_LICENSES.md)
- [借鉴 Airhand 的主机侧送帧优化（2026-12-24）](docs/airhand-inspired-optimizations.md)
- [架构决策记录 ADR-0001](docs/adr/0001-architecture-decisions.md)
- [架构决策记录 ADR-0002：IPv4/IPv6 双栈、域名直连与 DDNS](docs/adr/0002-dual-stack-domain-ddns.md)
- [架构决策记录 ADR-0003：PC 端统一采用 Flutter Desktop 前端 + Rust 后端](docs/adr/0003-pc-flutter-rust.md)

## 开发状态

- [x] 仓库骨架、MIT LICENSE、README
- [x] 架构文档、协议草案、开发计划
- [x] ADR-0002：IPv4/IPv6 双栈、域名直连与客户端 DDNS 方案
- [x] ADR-0003：PC 端统一采用 Flutter Desktop 前端 + Rust 后端
- [x] 信令服务 T1.1–T1.5：hello/心跳、设备注册与一次性密码、会话房间与 SDP/ICE 转发、TURN 短期凭证、限流与密码退避
- [x] 局域网直连 PoC：本地信令网关 + WebRTC host candidate + DataChannel `ping/pong`（两个独立进程通过局域网 IP 验证通过）
- [ ] T0.4：用真实域名/账号验证 Cloudflare Named Tunnel（已按用户要求暂缓）
- [x] Linux PC 端首版（X11 LAN）：被控截屏/JPEG 推流 + XTEST 键鼠注入，主控 minifb 窗口 + 输入采集；Xvfb 双显示端到端实测通过
- [x] LX-9 Linux H.264 视频轨：被控端 X11 → OpenH264 编码 + TWCC/GCC 码率自适应 → WebRTC H.264 视频轨（JPEG 回退），主控端 RTP 解包 + OpenH264 解码 + HUD（fps/kbps/RTT）+ `--no-video` 回退；双 Xvfb 实测 1280×720@10fps、鼠标/左右键注入、HUD `H264 10FPS 104KBPS 0MS`
- [ ] Linux PC 端完善：Wayland（portal + PipeWire）、多显示器/音频、TLS 直连网关、硬件编解码与 Flutter FFI 接入（文件传输已由 T4.8 PC 桌面文件面板 + Linux 被控端 `--file-dir` 接收接入；剪贴板文本同步已于 10.39 接入 PC 桌面与 Linux 被控端）
- [x] PC 前端界面首版（`apps/desktop`，Flutter Desktop，按 `design/maozhua-ui-demo.html` 实现连接/被控/历史/设置/远程会话与弹窗交互，当前为模拟数据）
- [x] T4.5 PC 连接体验与诊断页（Flutter 前端）：设备码/临时密码格式校验与内联错误提示、断开后自动写入会话历史（设备/时长/延迟，内存上限 20 条）、会话诊断面板与连接页诊断弹窗（路径/RTT/码率/fps/丢包/编解码/IP 族/候选/NAT/重连/加密 + 6 条排查建议）；`flutter analyze` 无问题、`flutter test` 4 项通过；诊断与历史当前为前端模拟，真实统计待 T4.2 Rust FFI，`flutter build windows` 受本机 VS 工具链识别限制未验证（见 [apps/desktop/README.md](apps/desktop/README.md) 与 [docs/screenshots/desktop/verification.txt](docs/screenshots/desktop/verification.txt)）
- [x] T4.6/T4.7 PC 前端多显示器与域名直连：会话顶部显示器徽标切换（主显示器 1920×1080 ↔ 扩展显示器 2560×1440，同步诊断分辨率与坐标读数）、工具栏「适配」（适应窗口保持比例/铺满窗口拉伸）与「全屏/退出全屏」（沉浸布局隐藏顶部状态条）；连接页新增「设备码 / 域名/IP 直连」模式，直连支持 `wss://域名:端口/路径`（默认 8443/`/ws`、IPv4/方括号 IPv6）解析 A/AAAA（过滤 link-local、去重、解析结果条）、只读 TLS 探测叶证书 SHA-256（纯 Dart 实现，无新增依赖）、首次指纹确认弹窗、TOFU 命中直接连接、指纹变化拒绝并可清除信任记录；`flutter analyze` 无问题、`flutter test` 14 项通过（7 单测 + 7 widget）；确认信任后的握手/会话仍为前端模拟，真实 WSS 固定指纹连接/显示器/OS 全屏与 TOFU 持久化待 T4.2 Rust FFI 接入（见 [docs/screenshots/desktop-t4-6-7/verification.txt](docs/screenshots/desktop-t4-6-7/verification.txt)）
- [x] T4.2 Rust FFI 边界：新增 `crates/mz-ffi`（cdylib/staticlib/rlib，`flutter_rust_bridge 2.13.0`）并通过 `flutter_rust_bridge_codegen` 生成 Rust/Dart 绑定（`initApp`/`connectSession` 事件流/`readLatestFrame` 帧缓冲区句柄/`sendInput`/`closeSession`）；真实主控会话引擎复用 `mz-lan::connect_session_with_media`，支持身份/配对路径、直连 `tls_fingerprint`、JPEG 回退帧组装与 FrameAck、H.264 访问单元原始帧边界、每秒统计、输入校验转发、关闭清理；Dart 封装 `lib/state/native_bridge.dart`（`NativeSessionTransport`/`FrbNativeTransport`/`NativeSessionConnection`/`NativeBridge`，动态库定位显式路径/`MZ_FFI_LIB_PATH`/可执行文件同目录）；Rust `cargo test -p mz-ffi` 3 项通过（含真实本地 `HostRuntime` 连接/帧/输入/关闭；Windows 与 Debian 均通过）与 clippy 通过；Flutter `flutter analyze` 无问题、`flutter test` 17 项通过（含真实 `mz_ffi.dll` 加载冒烟 `FFI_BRIDGE_OK`）；`cargo audit` 401 依赖 0 漏洞；`AppState` 仍未替换模拟会话、H.264 解码/Flutter 纹理与键鼠采集接线属 T4.3/T4.4（见 [docs/screenshots/ffi/verification.txt](docs/screenshots/ffi/verification.txt)）
- [x] T4.3 阶段一 / T4.4 PC 前端接入真实 FFI 会话与键鼠采集：`main()` 在动态库可用时注入 `NativeBridge`；「域名/IP 直连」新增被控端设备码字段，TOFU 确认后以 `FfiConnectRequest`（wsUrl/deviceId/password/tlsFingerprint/enableVideo=false/enableAudio=false）启动真实 Rust 会话，事件流驱动连接遮罩、会话页、真实诊断（路径/候选/IP 族/编解码/RTT/码率/fps/丢包）与历史；新增 `NativeRemoteView` 以 `Image.memory` 显示 `read_latest_frame` 的 JPEG 回退帧（适应/铺满、等待首帧、SAS 摘要、帧序号/分辨率徽标；H.264 原始访问单元提示待解码）；T4.4 鼠标移动/左中右键/滚轮与键盘（ASCII+常用特殊键→X11 keysym）经 `sendInput` 转发；`flutter analyze` 无问题、`flutter test` 20 项通过（7 直连 + 3 native bridge + 3 native session + 7 widget，含真实 DLL 加载冒烟）；H.264 解码/共享内存与平台纹理/Flutter 纹理组件、IME/Unicode/CapsLock、设备码模式真实会话、TOFU 持久化与 runner 自动打包待后续（见 [docs/screenshots/desktop-ffi-session/verification.txt](docs/screenshots/desktop-ffi-session/verification.txt)）
- [x] T4.3 阶段二 H.264 软件解码与 RGBA 帧显示：`mz-ffi` 引入 `openh264 0.9.10`（源码构建，BSD-2-Clause，Windows 无 nasm 自动回退纯 C++），`video_track_loop` 将 H.264 Annex-B 访问单元经 OpenH264 解码为 RGBA（`decode_access_unit`，`write_rgba8`）写入最新帧（`format="rgba"`、真实宽高、PLI 首帧请求）；真实 FFI 直连请求改为 `enableVideo=true` 优先 H.264 视频轨（不支持时回退 JPEG DataChannel）；`NativeRemoteView` 通过 `ui.decodeImageFromPixels` + `RawImage` 显示 RGBA 帧（释放过期 `ui.Image`，与 JPEG `Image.memory` 共用布局/徽标/键鼠采集），诊断 codec 更新为 `H.264 (FFI 软件解码)`/`JPEG 回退 (DataChannel)`；Rust `cargo test -p mz-ffi` 4 项通过（新增 OpenH264 编码→解码 RGBA 单测，Windows 与 Debian 均通过）、clippy 通过、`mz_ffi.dll` 重建；Flutter `flutter analyze` 无问题、`flutter test` 21 项通过（新增 H.264 RGBA 帧 `RawImage` 显示测试，含真实 DLL 加载冒烟）；`cargo deny`/`cargo audit` 401 依赖 0 漏洞；仍未实现共享内存/平台纹理（D3D11VA）与 Flutter 原生纹理组件、真实 H.264 会话端到端/性能基准、设备码真实会话、TOFU 持久化、IME/Unicode/CapsLock 与 runner 自动打包（见 [docs/screenshots/desktop-ffi-h264/verification.txt](docs/screenshots/desktop-ffi-h264/verification.txt)）
- [x] T4.3/T4.7 收尾：真实 H.264 视频轨端到端与直连 TOFU 持久化：`mz-ffi` 新增真实本地 `HostRuntime` 视频会话集成测试（被控端 `enable_video=true` 协商 H.264 视频发送轨，OpenH264 编码 64×48 合成帧经 `VideoSampleSender::write_h264` 走真实 WebRTC RTP/SRTP，主控端 FFI `video_track_loop` RTP 解包+OpenH264 解码 RGBA，断言 `frame` 事件格式/宽高/字节数、`read_latest_frame` RGBA 长度/alpha/颜色及 `close_session` 清理），视频轨 info 文案更新为「OpenH264 软件解码为 RGBA」；PC 前端新增 `DirectTrustStore`/`MemoryDirectTrustStore`/`FileDirectTrustStore`（JSON `direct-trust.json`，临时文件原子写入、损坏/非法条目 fail-closed、仅保存 `host:port` 与叶证书 SHA-256），`AppState` 注入 `trustStore` 在确认/清除时持久化并提示写入失败，`main()` 使用平台默认路径（Windows `%LOCALAPPDATA%\CatClawRemote\direct-trust.json`、Linux `~/.config/catclaw-remote/direct-trust.json`）；Rust `cargo test -p mz-ffi` 5 项通过（Windows/Debian）、clippy 通过、`mz_ffi.dll` 重建；Flutter `flutter analyze` 无问题、`flutter test` 26 项通过；`cargo deny`/`audit` 401 依赖 0 漏洞；共享内存/平台纹理与真实被控端性能基准、设备码模式真实会话、IME/自动打包等仍待后续（见 [docs/screenshots/desktop-ffi-e2e-tofu/verification.txt](docs/screenshots/desktop-ffi-e2e-tofu/verification.txt)）
- [x] T4.3 阶段三 平台纹理渲染与 Linux 被控端直连 / runner 自动构建：`mz-ffi` 新增 C ABI `mz_ffi_copy_latest_rgba`（只读拷贝最新 RGBA 帧，校验指针/会话/缓冲区）与 `platform-texture` 能力；Dart 新增 `NativeTextureBridge`（`catclaw/texture` 通道 registerTexture/markFrame/unregisterTexture），RGBA 帧在平台纹理激活后跳过 `readLatestFrame` 与 `ui.decodeImageFromPixels`，以 `Texture` 合成显示并支持原生桥不可用时回退 `RawImage`、关闭/竞态注销；Linux runner 新增 `mz_texture_bridge.c`（`FlPixelBufferTexture` 经 `dlopen` 调用 C ABI、自动扩容/复用上一帧/GMutex 同步），`linux/CMakeLists.txt` 新增 `mz_ffi_build` 自动构建并安装 `bundle/lib/libmz_ffi.so`；Windows runner 新增等价 `mz_texture_bridge.cpp`（`FlutterDesktopTextureRegistrar` 像素缓冲纹理 + C++ MethodChannel）与 `windows/mz_ffi_build.cmake`（经 `cl /W4 /WX` 语法检查，未实跑 Flutter Windows 构建）；Linux 被控端 `mz-linux-host` 新增 `--direct [--direct-bind] [--tls-cert-dir] [--tls-san]` WSS 直连入口；Windows `cargo test -p mz-ffi` 6 项、clippy 通过、`flutter analyze` 无问题、`flutter test` 29 项通过；Debian `cargo test -p mz-ffi` 6 项、`cargo test -p mz-linux --lib` 5 项、`flutter build linux --debug` 成功，双 Xvfb 真实直连端到端显示远程桌面 `RGBA 纹理 #109 · 1280×720`、H.264 视频轨就绪、键鼠注入与断开清理（日志 `MZ_PLATFORM_TEXTURE register/unregister`）；`cargo deny`/`audit` 401 依赖 0 漏洞；Windows D3D11VA/GPU 共享纹理、Linux 零拷贝纹理与真实被控端性能基准待后续（见 [docs/screenshots/desktop-platform-texture/verification.txt](docs/screenshots/desktop-platform-texture/verification.txt)）
- [x] T4.5 设备码模式真实 FFI 会话与信令服务器配置：`AppState` 新增 `signalingUrl`（默认 `ws://127.0.0.1:8080/ws`，仅内存）与 `validateSignalingUrl`/`parseSignalingUrl`（仅 `ws://`/`wss://`，拒绝用户名/查询/片段，无路径补齐 `/ws`，IPv6 方括号），设置页「网络与直连」新增信令服务器地址输入框并提示不写入磁盘；动态库可用时设备码连接以 `FfiConnectRequest { wsUrl, deviceId, password, enableVideo:true, enableAudio:false, tlsFingerprint:null }` 启动真实 FFI 会话（非法地址报错且不发起连接，未加载动态库仍模拟）；抽取 `_launchNativeSession` 统一直连/设备码启动，诊断按信令主机标记 IPv4/IPv6/信令服务器，修复 stats 事件覆盖平台纹理/软件解码 codec 的问题；Windows `flutter analyze` 无问题、`flutter test` 33 项通过（新增 4 项设备码模式测试）；Debian `flutter build linux --debug` 成功，真实应用在设置页配置 `ws://127.0.0.1:18080/ws` 后以设备码 `MZ-CODE-LX` 连接 `mz-linux-host`（H.264 视频轨 + 平台纹理 `RGBA 纹理 #87 · 1280×720`、键鼠注入、断开清理，日志 `MZ_PLATFORM_TEXTURE register/unregister`）；`wss://` 信令真实联调与自动重连待后续（见 [docs/screenshots/desktop-device-code/verification.txt](docs/screenshots/desktop-device-code/verification.txt)）
- [x] T4.4 输入完善：主控端键盘映射新增 CapsLock/NumLock/ScrollLock/PrintScreen/Pause/ContextMenu、数字小键盘 0–9 与 `+ - * / .`、F13–F24，单码点非 ASCII 字符发送 X11 Unicode keysym（`0x01000000 + 码点`，含代理对）；会话工具栏新增「相对指针/绝对指针」开关（开启重置远端指针到 0.5/0.5、按内容区域归一化位移增量累加钳位）与「快捷键」说明弹窗（含 Ctrl+Alt+Del 不可捕获注入说明）；Windows `mz-win-core::input` 扩展键位映射并新增 `SendInput Unicode`（`KEYEVENTF_UNICODE` 代理对，单测 5 项通过 + clippy）；Linux `mz-linux::x11` 记录空闲 keycode，对 Unicode/未映射键位（F13–F24）经 `change_keyboard_mapping` 内存临时映射（保留至下次不同 keysym、Drop 恢复）并经 XTEST 注入（Xvfb 真实注入测试，`mz-linux --lib` 7 项通过）；Windows `flutter analyze` 无问题、`flutter test` 36 项通过（新增 3 项）；Debian `flutter build linux --debug` 成功，双 Xvfb 真实端到端 xev 收到 Caps_Lock（切换后 `a`→`A`）、Num_Lock/KP_1、F13（keycode 248，keysym 0xffca）与 A，相对指针 640,360→659,369，快捷键弹窗与断开清理正常；IME 组合输入、多指手势、剪贴板文本同步与 Windows 真实按键注入待后续（见 [docs/screenshots/desktop-input/verification.txt](docs/screenshots/desktop-input/verification.txt)）
- [x] T4.8/L11 文件传输面板与 Linux 被控端文件接收：`crates/mz-ffi` 新增公开 API `send_file(session_id, path, file_id?)`（`init_app` 能力新增 `file-transfer`），经会话级命令通道调用 `mz_lan::send_file`（64KB 分块、SHA-256、断点续传、120s 超时）并返回 `FfiFileSendResult { file_id, name, size, sha256, resumed_from, chunks_sent }`；Flutter `NativeSessionConnection.sendFile`、`AppState.fileTransfers`/`sendingFile`/`sendFileToHost`（空路径/非真实会话/并发拒绝、仅内存记录、断开/新会话清空）与 `widgets/file_transfer_dialog.dart`（会话工具栏「文件」打开：路径输入、发送按钮、本次记录状态/大小/分块数/SHA-256 前 8 位、Toast）；Linux `mz-linux-host` 新增 `--file-dir <目录>` 复用 `mz_lan::FileReceiver` 接收（未启用时回 `file_transfer_disabled`，处理 `file` DataChannel 分块并回发 `file_accept`/`file_result`）；Windows `cargo test -p mz-ffi` 7 项通过（含真实本地 `HostRuntime` + `FileReceiver` 发送 135 KB 文件集成测试）、clippy 通过、FRB 2.13.0 重新生成、`flutter analyze` 无问题、`flutter test` 38 项通过；Debian `cargo test -p mz-ffi` 7 项、`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功，双 Xvfb 真实端到端经文件面板发送 100041 字节文件到 `/tmp/t437_recv`、SHA-256 一致并显示 `已完成`/Toast，断开后正常结束会话；图形文件选择器、进度取消、文件回传与 Android 面板待后续（见 [docs/screenshots/desktop-file-transfer/verification.txt](docs/screenshots/desktop-file-transfer/verification.txt)）
- [x] T4.5/T5.6 PC 主控端真实会话自动重连：`AppState` 新增 `maxReconnectAttempts=3`、`reconnecting`、`reconnectAttempt`、`reconnectDelay`（默认 2 秒、可注入）与仅内存保存的 `_lastConnectRequest`（密码 `Debug` 脱敏，断开/最终失败/退出/新连接清除）；真实 FFI 会话意外断开且设置 `autoReconnect` 开启时记录历史、保留会话页显示 `_ReconnectingView`（`连接中断，正在重连（n/3）…` + 取消提示）并延迟重放连接请求；重连成功 Toast `已重新连接 <对端> · SAS <6 位>` 并恢复平台纹理，连续 3 次失败后返回连接页显示 `自动重连失败：<原因>`；重连期间不弹四步握手遮罩；手动「断开」取消定时器与重连，`autoReconnect=false` 保持原行为；Windows `flutter analyze` 无问题、`flutter test` 40 项通过（新增 2 项自动重连/取消测试）；Debian `flutter build linux --debug` 成功，双 Xvfb 真实端到端验证宿主重启后约 17 秒检测丢失并第 1 次重连成功（新宿主日志第二个 `收到主控连接请求`、截图 `已重新连接 Linux 工作站 · SAS 462214`）与 3 次失败退出（截图 `自动重连失败：连接失败`）；`wss://` 信令真实联调/跨网络重连待后续（见 [docs/screenshots/desktop-reconnect/verification.txt](docs/screenshots/desktop-reconnect/verification.txt)）
- [x] T3.5/T4.4 PC 主控端与 Linux 被控端剪贴板文本双向同步：`mz-ffi` 新增 `send_clipboard(session_id, text)`（校验会话/控制通道/非空、`truncate_clipboard` 8000 UTF-16 码元上限）、`clipboard` 事件（`FfiSessionEvent.clipboard`）与 `clipboard` 能力；Flutter `NativeSessionConnection.sendClipboard`、`AppState` 可注入本地剪贴板读写与 700ms 轮询（连接基线不发送、本地变化经 FFI 发送、远端事件写本地并去回声、设置/工具栏「剪贴板」开关关闭后不发送且忽略远端、断开/退出清理）；Linux `mz-linux-host` 新增 `X11Clipboard` 后台线程（独立 X11 连接 + 隐藏窗口作为 `CLIPBOARD` 选区所有者响应 `TARGETS/UTF8_STRING/TEXT/STRING`，第二条连接 250ms 轮询外部选区、200ms 超时并忽略 `INCR`，`Drop` 释放选区），会话内双向同步且日志仅记录字符数；Windows `cargo test -p mz-ffi` 8 项（含本地 HostRuntime 剪贴板双向集成测试）、clippy 通过、FRB 重新生成、`flutter analyze` 无问题、`flutter test` 41 项通过；Debian `cargo test -p mz-linux --lib` 8 项（含 xclip 真实读写 Xvfb `CLIPBOARD` 集成测试）、`cargo test -p mz-ffi` 8 项、`flutter build linux --debug` 成功，双 Xvfb + xclip 真实端到端验证主控→被控、被控→主控、关闭开关忽略远端与重新开启恢复同步；仅纯文本/INCR 大文本与 Wayland 局限见文档（[docs/screenshots/desktop-clipboard/verification.txt](docs/screenshots/desktop-clipboard/verification.txt)）
- [x] T4.4 PC 主控端文本输入面板：会话工具栏「剪贴板」与「诊断」之间新增「文本」按钮，打开多行文本输入弹窗（支持本地系统输入法组合/粘贴、空文本与未连接提示、发送后清空与保持焦点）；`AppState.sendNativeText` 逐 Unicode 标量生成键事件经 `sendInput` 发送：ASCII 按 US 布局、大写与 `! " # $ % & ( ) * + : < > ? @ ^ _ { | } ~` 使用 `Shift_L` 组合、中文/全角标点/emoji 发送 X11 Unicode keysym、`\n`→Return、`\t`→Tab、控制字符忽略、单次上限 4096 字符；快捷键说明同步更新（内联候选词组合/多指手势仍待后续）；Windows `flutter analyze` 无问题、`flutter test` 42 项通过（新增文本输入面板键位序列测试）；Debian `flutter build linux --debug` 成功，双 Xvfb + xev 真实端到端验证 `Hi!`+Return+`ok` 收到 Shift_L/H/i/Shift_L/exclam/Return/o/k，剪贴板粘贴 `你好！中文` 收到空闲 keycode 248 的 Unicode keysym `0x1004f60/0x100597d/0x100ff01/0x1004e2d/0x1006587` 且 Toast `已发送 5 个字符到远端`（见 [docs/screenshots/desktop-text-input/verification.txt](docs/screenshots/desktop-text-input/verification.txt)）
- [x] T4.8/L11 文件传输进度显示、暂停/继续与取消（保留断点续传）：`mz-core` 新增 `FileCancel{id}`（`file_cancel`）；`mz-lan` 新增 `FileTransferControl`（暂停/继续/取消）、`FileSendProgress` 与 `send_file_controlled`（accept 等待 `select!` 响应取消、分块循环暂停/取消、进度回调），`FileReceiver` 取消时 `sync_all` 并保留 `.part` 分片供续传；Win/Linux host 将 `FileCancel` 交由 `FileReceiver`；`mz-ffi` 新增 `file_progress` 事件字段、`cancel_file_transfer`/`pause_file_transfer` 与活动传输互斥记录（进度 120ms 节流、首末必发）；Flutter 文件传输面板显示进度百分比/字节/分块/进度条与「暂停发送/继续发送」「取消发送」按钮，取消记录显示已取消与续传提示；Windows `mz-lan` 24 项、`file_transfer_flow` 2 项、`mz-ffi` 9 项（含真实本地主机暂停/继续/取消/续传集成测试）、`mz-win-core` 40 项、clippy 通过、`flutter analyze` 无问题、`flutter test` 43 项通过；Debian `mz-lan` 24 项、`mz-ffi` 9 项、`mz-linux` 8 项、`flutter build linux --debug` 成功，双 Xvfb 真实端到端验证 384MB 文件进度 `75.8 MB / 384.0 MB · 1207 个分块`、暂停后 `.part` 1.5 秒稳定、继续后增长、取消保留 88145920 字节 `.part` 与已取消 UI，24MB 文件完成 SHA-256 一致及 `断点续传 @ 24.0 MB · 0 个分块` 幂等记录（见 [docs/screenshots/desktop-file-progress/verification.txt](docs/screenshots/desktop-file-progress/verification.txt)）
- [x] T4.8/L11 文件传输图形文件选择器：新增 `apps/desktop/lib/state/native_file_picker.dart`（`NativeFilePicker`/`MethodChannelNativeFilePicker` 经 `catclaw/file_dialog` 通道 `pickFile` 返回路径或 `null`）；`AppState` 可注入 `filePicker` 与 `pickLocalFile()`（`MissingPluginException` → Toast `当前平台不支持图形文件选择器，请手动输入路径`、`PlatformException` → Toast `打开文件选择器失败：...`）；文件传输弹窗路径行新增「选择文件」按钮并回填非空路径、取消保持原值；Linux runner 新增 `mz_file_dialog.c`（GTK `gtk_file_chooser_dialog_new` + `gtk_dialog_run`，绑定可见顶层窗口）、Windows runner 新增 `mz_file_dialog.cpp`（`GetOpenFileNameW`，`comdlg32.lib`，`cl /W4 /WX` 语法检查通过）；无新增协议/依赖，选择器仅返回路径不读文件内容；Windows `flutter analyze` 无问题、`flutter test` 44 项通过（新增图形选择器回填/取消/不可用测试）；Debian `flutter build linux --debug` 成功，双 Xvfb 真实端到端点击「选择文件」弹出 GTK 对话框、`Ctrl+L` 输入 `/tmp/t442_picked.txt` 回车后回填并发送完成，接收端 SHA-256 一致（见 [docs/screenshots/desktop-file-picker/verification.txt](docs/screenshots/desktop-file-picker/verification.txt)）
- [x] T4.8/L11 文件传输接收端磁盘空间预检：`mz-core::file::available_space`（Unix `statvfs` / Windows `GetDiskFreeSpaceExW` 只读查询，其他平台 `Unsupported`；`mz-core` 为 Unix 增加已在依赖树中的 `libc = "0.2"`）；`FileReceiveConfig.min_free_bytes`（默认 0）与 `FileReceiver::handle_offer` 在打开分片前校验 `free - min_free_bytes >= size - offset`，不足时 warn 日志（仅 `file_id`/字节数）并回复 `file_reject{reason:"insufficient_space"}`、不创建分片/不进入活动状态，查询失败跳过预检；发送端 `describe_file_reject` 将 `insufficient_space` 映射为 `接收端磁盘空间不足（insufficient_space）`，FFI `send_file` 与 Flutter 失败记录/Toast 直接展示；Windows `mz-core` 56 项、`mz-lan` 26 项、`mz-ffi` 10 项（含真实本地主机 `with_min_free_bytes(u64::MAX)` 拒绝集成测试）、clippy 通过、`flutter analyze` 无问题、`flutter test` 45 项通过（新增磁盘空间不足失败记录测试）；Debian `mz-linux-host` 与 `flutter build linux --debug` 成功，双 Xvfb 真实端到端在 4 MiB tmpfs 上发送 8 MiB 文件被拒（记录 `失败 / 发送文件失败: 接收端磁盘空间不足（insufficient_space）`、host 日志 `needed=8388608 available=4194304` 与 `file_reject`、目录为空），随后 46 字节文件完成且接收端 SHA-256 一致（见 [docs/screenshots/desktop-file-space/verification.txt](docs/screenshots/desktop-file-space/verification.txt)）
- [x] L9 Linux 被控端隐私屏：新增 `crates/mz-linux/src/privacy.rs`（`LinuxPrivacyScreen`：在当前 `$DISPLAY` 根窗口创建全屏 `override_redirect` 黑色覆盖窗口并 `StackMode::ABOVE` 置顶，尝试 `cursor` 字体空白 glyph cursor 隐藏本地指针，`Drop` 销毁并 `sync()` 恢复）；`LinuxHostOptions.privacy_screen`（默认 `false`）与 `handle_session` 按需创建（失败 warn 降级，会话结束/异常自动关闭），`mz-linux-host` 新增 `--privacy-screen` 与启动横幅状态；新增 X11 单元测试（白底测试窗口：开启前非黑 → 生效全黑 → 关闭恢复），Debian `mz-linux --lib` 9 项通过；Debian 双 Xvfb 真实端到端（host 根窗口灰度均值 `0.306063` → `0` → `0.306063`，主控端远端画面全黑并保留 `Rust FFI · RGBA 纹理 #78 · 1280×720` 徽标，断开后日志 `隐私屏已关闭` 且本地桌面恢复，host 继续等待新连接；见 [docs/screenshots/linux-privacy-screen/verification.txt](docs/screenshots/linux-privacy-screen/verification.txt)）
- [x] T4.8/L11 文件传输逐文件确认（终端被控端）：`mz-lan` 新增 `parse_file_confirmation`/`prompt_file_confirmation`（`y`/`yes` 接受，空行/EOF 等拒绝；先经 `validate_file_offer` 校验防终端注入）与 `describe_file_reject` 的 `user_rejected` → `接收端用户拒绝接收文件（user_rejected）`；Linux `LinuxHostOptions.file_confirm`、Windows `WindowsHostOptions.file_confirm`（默认 `true`）与 `mz-linux-host`/`mz-host` 新增 `--file-confirm`（默认跟随连接人工确认：正常确认开启、`--auto-accept` 默认关闭、`--file-confirm` 可强制；Windows 服务/Agent 显式 `--file-confirm` 直接报错），拒绝时回复 `FileReject{reason:"user_rejected"}` 且不调用 `FileReceiver`（不创建分片/目标文件），发送端失败记录/Toast 显示中文原因；Windows `mz-lan` 27 项、`mz-win-core` 40 项、`mz-ffi` 10 项、clippy（含 `mz-host`）通过、`mz-host --help` 与服务模式拒绝验证通过、Flutter 45 项回归；Debian 双 Xvfb + Python PTY 真实端到端（`--auto-accept --file-confirm`：`t445_deny.txt` 回答 `n` → host 日志 `用户拒绝接收远端文件`、界面 `失败 / 发送文件失败: 接收端用户拒绝接收文件（user_rejected）`、接收目录为空；`t445_allow.txt` 回答 `y` → `已完成 51 B · 1 个分块 · SHA-256 d91b01c1…`、接收端 SHA-256 一致；见 [docs/screenshots/desktop-file-confirm/verification.txt](docs/screenshots/desktop-file-confirm/verification.txt)）
- [x] Android 主控端界面首版（`apps/android`，Kotlin + Jetpack Compose；连接/设备/我的/会话/虚拟键盘/DirectCertSheet/PairingSheet；最近连接与配对为真实本地持久化，无演示数据；扫码/自动发现/连接请求确认未实现）
- [x] Windows 被控端首版（`mz-win-core` / `mz-host`：GDI 截屏 + JPEG 分片推流 + SendInput 鼠标键盘注入）
- [x] Android 接入真实会话（OkHttp WebSocket 信令 + WebRTC Android SDK DataChannel + 真实帧显示 + 横屏全屏直接触摸手势/虚拟键盘输入），在模拟器上验证 Android 控制 Windows
- [x] T5.3/T5.4/T5.5（部分）Android 双指滚轮、双指捏合缩放/平移、虚拟键盘 F1–F12 与数字符号层、外接鼠标（悬停/左中右键与拖拽/纵横滚轮，协议支持 4/5 侧键）、统计 HUD（fps/kbps/RTT）、画质档位动态下发（Windows host `config` / `ping` / `pong`）
- [x] T3.5/T5.5 剪贴板文本双向同步（可开关、8000 字符上限、去回声）
- [x] T5.6 Android 会话稳定性：心跳看门狗、断线自动重连（最多 3 次，居中重连提示）、网络回调与前后台生命周期
- [x] T3.1 Windows.Graphics.Capture（WGC）捕获：D3D11 帧池 + 暂存纹理回读 + 独立捕获线程，失败自动回退 GDI；修复 Windows 11 26100 退出时 `GraphicsCapture.dll` 卸载崩溃，端到端 H.264 视频/输入/画质切换/重连验证通过
- [x] T3.2 编码器完善：Media Foundation H.264 硬件 MFT 优先（异步 MFT 解锁），激活/配置失败自动回退软件 MFT；响应 RTCP PLI/FIR 通过 `CODECAPI_AVEncVideoForceKeyFrame` 按需输出 IDR
- [x] LP-7（部分）H.264 视频轨：WGC（回退 GDI）捕获 → Media Foundation H.264 编码（低延迟 CBR、硬件 MFT 优先/软件回退、PLI/FIR 按需关键帧、TWCC/GCC 带宽估计自适应码率并在线更新编码器 CBR 码率，RR 丢包/发送阻塞回退与恢复）→ WebRTC video track → Android MediaCodec + SurfaceViewRenderer 解码渲染，支持画质档位重建编码器与 JPEG 回退
- [ ] PC 前端接入 Rust 后端：T4.2 `mz-ffi`/flutter_rust_bridge 边界与 Dart 封装、T4.3 阶段一直连真实会话/JPEG 回退帧/真实诊断、T4.3 阶段二 H.264 软件解码 RGBA 帧显示、T4.3/T4.7 真实 H.264 视频轨端到端与 TOFU 文件持久化、T4.3 阶段三 C ABI 与平台纹理（Linux `FlPixelBufferTexture` 实测、Windows 软件像素缓冲纹理桥语法检查）及 Linux runner 自动构建打包、T4.5 设备码模式真实 FFI 会话与信令服务器地址配置（仅内存、Linux 回环 `ws://` 真实端到端验证）、T4.4 鼠标/键盘采集→FFI 输入、T4.8 文件传输面板/`send_file`、T4.5/T5.6 自动重连、T3.5/T4.4 剪贴板文本双向同步已完成；待 Windows D3D11VA/GPU 共享纹理与 runner 实机验证、Linux 零拷贝纹理、真实被控端长时 H.264 性能基准、`wss://` 信令真实联调与跨网络重连稳定性、远端画面内联输入法/多指手势、文件传输文件回传/GUI 被控端逐文件确认（终端逐文件确认已由 10.45 接入）、OS 全屏/真实显示器枚举与 Windows 打包/安装包（替代 minifb 正式壳）
- [x] T2.7 双栈域名解析与 Happy Eyeballs v2：`mz-core::resolver`（hickory-resolver 并发 A+AAAA、TTL 缓存、连接失败强制刷新、可选 Cloudflare/Google DoH、过滤 IPv6 link-local）与 RFC 8305 竞争建连（IPv6 优先、族间交替、250ms 错峰、失败立即尝试下一地址），已接入 Rust `SignalClient`（ws/wss 域名的 Linux 主控端与 PoC CLI 自动使用）；mock DNS 端到端验证 250ms 后 IPv4 兜底成功，resolver 8 项单测通过
- [x] T1.7/T1.8/LP-4（主机侧 + Android T5.7）：直连 WSS 网关（TLS + 自签名证书持久化 + SHA-256 指纹固定校验 TOFU）、主机自注册、`mz-lan-connect --tls-fingerprint` 与 `mz-host --direct`、Windows 防火墙规则自动添加；Android 域名直连入口（`wss://` 输入、A/AAAA 解析、首次证书指纹确认弹层、TOFU 持久化、指纹变化拒绝与清除信任记录），与 `mz-host --direct` 端到端实测通过；跨局域网 TLS 1.3 握手指纹一致
- [x] T1.6 部署文档：`infra/cloudflare/README.md`（Tunnel 边界、systemd、Docker/Compose、`/healthz` 字段与监控、环境变量、验证/排障）；新增 `infra/systemd/mz-signaling.service`（DynamicUser/只读系统/SIGTERM 优雅退出）、`infra/systemd/cloudflared-mz.service`、`infra/docker/Dockerfile`（多阶段、非 root、HEALTHCHECK）、`infra/docker/docker-compose.yml`、`infra/scripts/healthcheck.sh`、`.dockerignore`；Windows/Debian 实测 `/healthz` 200 JSON、`/ws` 101 升级、SIGTERM exit 0 与 `shutting down` 日志、`systemd-analyze verify` 通过（本环境无 Docker/Podman 未实际构建镜像；真实 Tunnel 仍待域名/账号 T0.4）
- [x] T3.6 Windows 隐私屏：`mz-win-core::privacy::WindowsPrivacyScreen`（独立窗口线程创建全黑置顶无边框窗口覆盖主显示器，`WDA_EXCLUDEFROMCAPTURE` 排除抓屏，隐藏本地指针，Drop 自动销毁并 join；`mz-host --privacy-screen` 在 DataChannel 打开时开启、会话结束自动关闭）；单测验证窗口可见/亲和性/销毁（14 passed 含隐私屏）与 clippy 通过；Linux 隐私屏后续已由 10.44 实现，多显示器扩展待后续
- [x] T3.4 Windows 多显示器/DPI：`mz-win-core::display` 枚举物理显示器（`EnumDisplayMonitors` + `GetDpiForMonitor`，主显示器优先排序、编号/设备名/矩形/DPI/缩放百分比），`--list-monitors` 与 `--monitor primary|编号` 选择目标显示器；WGC 按显示器中心点 `CreateForMonitor`、GDI 回退按显示器 `left/top` 捕获；Per-Monitor V2 DPI 感知并把鼠标归一化坐标经 `MOUSEEVENTF_VIRTUALDESK` 映射到所选显示器物理像素（含左右副屏/负坐标）；`--privacy-screen` 同步覆盖所选显示器矩形；Windows 单测 20 passed（含选择/DPI 换算/虚拟桌面输入坐标/指定矩形隐私屏）与 clippy 通过；当前环境仅单虚拟显示器，真实多屏/高 DPI 人工验证待补（见 [docs/screenshots/multimonitor/verification.txt](docs/screenshots/multimonitor/verification.txt)）
- [x] T3.9 文件传输后端：`mz-core::file`（64KB 分块编解码、文件名安全校验、SHA-256 流式计算、`.mz-<hash>.part` 分片命名）与 `ControlMessage` 新增 `FileOffer`/`FileAccept`/`FileReject`/`FileComplete`/`FileResult`；`mz-lan` 新增有序 `file` DataChannel、SCTP 256KB 最大消息与 4 MiB 发送缓冲、`FileReceiver` 状态机与 `send_file` 发送助手（断点续传、哈希校验、冲突不覆盖、单文件 4 GiB 上限）；Windows 被控端 `mz-host --file-dir <目录>` 接入文件接收（默认关闭）；Windows/Debian `mz-core` 47、`mz-lan` lib 22 + `file_transfer_flow` 2（真实 WebRTC `control`+`file` DataChannel 64KB 分块与跨会话续传）+ `lan_flow` 9、`mz-win-core` 21 passed 与 clippy 通过；Android/桌面文件面板、Linux 被控端与 CLI 发送入口待后续（见 [docs/screenshots/file-transfer/verification.txt](docs/screenshots/file-transfer/verification.txt)）
- [x] T3.7 系统音频后端：`mz-core::audio`（PCM 多声道降混/重采样/20ms 切帧 + 纯 Rust `opus-pure 0.2.7` Opus 编解码，BSD-3-Clause）与 `mz-lan` 音频轨协商/发送/接收 API（`LanAnswerer::new_with_audio`/`new_with_video_and_audio`、`AudioSampleSender::write_opus`、`LanOfferer::new_with_media`、`connect_session_with_media`、`take_media_tracks`、`HostRuntime::accept_session_with_media`）；Windows 被控端 `mz-win-core::audio::WindowsAudioLoopback`（WASAPI 共享模式 loopback 默认播放设备）与 `mz-host --audio` 接入（默认关闭，无音频端点仅 warn）；Windows/Debian `mz-core` 55、`mz-lan` lib 22 + `audio_flow` 2（真实 WebRTC 音频轨 Opus 编解码与视频+音频同时协商）+ `file_transfer_flow` 2 + `lan_flow` 9、`mz-win-core` 跳过 RDP 环境用例 25 passed（含音频 4 项）与 4 个 crate clippy 通过；本机无默认音频输出端点（`0x80070490`），真实 WASAPI 采集/端到端播放与 Android/Flutter/Linux 播放端待后续（见 [docs/screenshots/audio/verification.txt](docs/screenshots/audio/verification.txt)）
- [x] T3.8 Windows 服务化后端：`mz-win-core::service`（`ServiceConfig` DPAPI 机器作用域加密密码+`icacls` 限权、命令行/环境块助手、`install_service`/`uninstall_service`/`start_service`/`service_status`、WTS 活跃/控制台预登录会话选择、用户令牌与登录界面 SYSTEM 令牌 Agent 启动、监督器指数退避重启/身份变化重建/停止清理、SCM 控制处理器）与 `mz-host --install-service/--uninstall-service/--service-status/--service/--agent/--service-name/--service-config`、服务/Agent 文件日志；Windows `service::tests` 9 passed、`mz-win-core` 跳过 RDP 用例 34 passed、全量回归与 clippy 通过；真实 SCM 实测安装/自动启动/Session 2 登录界面 SYSTEM 回退 Agent（`winsta0\Winlogon`、GDI 1024×768、本地网关注册与端口监听）/端口冲突 2s/4s 退避恢复/停止卸载无残留；已登录用户会话、登录界面主控端端到端与 UAC/锁屏安全桌面输入待后续（见 [docs/screenshots/service/verification.txt](docs/screenshots/service/verification.txt)）
- [x] T1.8 ACME 自动证书与续期：新增 `mz-acme`（RFC 8555：ES256/P-256 账户密钥、JWK thumbprint、flattened JWS、HTTP-01 质询响应服务器、newAccount/newOrder/authorization/finalize/证书链下载、`badNonce` 重试、账户状态 `acme-account.json` 0600、`x509-parser` 有效期解析、有效证书复用与临近过期自动续期、`run_renewal_loop`）；`mz-lan` 直连网关发送完整证书链并支持证书文件变化热重载（`start_lan_gateway_tls_reloadable`，30s 周期）；`mz-lan-host` / `mz-host` 新增 `--acme-config`，`mz-acme` CLI 提供 `validate/issue/run`；本地模拟 ACME CA 完成 JWS 验签/HTTP-01/CSR 签发/链验证/复用/续期/热重载测试（6 单测 + 5 集成 + mz-lan 热重载测试）；真实 Let's Encrypt 需公网域名与 80 端口联调（待域名/账号）
- [x] T3.11 被控端 DDNS 更新器：`mz-ddns`（RFC 5389 STUN 双栈探测、Cloudflare DNS API A/AAAA 自动发现+变化才更新、DuckDNS、RFC 2136 UDP UPDATE + TSIG 签名/验签、状态持久化重启不重复更新、失败指数退避 30s–15min、本地路由变化 15s 探测触发、Windows DPAPI 加密凭证/Linux 0600 文件、日志与错误脱敏）；`mz-host` / `mz-linux-host` 支持 `--ddns-config`，`mz-ddns` CLI 支持 `validate/once/run/set-secret/delete-secret`；本地模拟 STUN/Cloudflare/DuckDNS/RFC 2136/DNS 共 18 单测 + 8 集成测试通过（含 A+AAAA、变更才更新、2 TTL 内解析生效、凭证不落日志）；真实 Cloudflare/DuckDNS 账号联调待 Token
- [x] T6.1–T6.5 安全与合规：Ed25519 设备身份与 SDP 指纹签名/验签（三端互通）、首次配对 SAS 弹层与配对记录、一次性密码/被控端终端确认/`busy`/密码错误退避、威胁建模与安全评审（[docs/security-review.md](docs/security-review.md)）、隐私说明（[docs/privacy.md](docs/privacy.md)）、防诈骗提示（Android 首页/「我的」与各被控端启动/确认提示，截图 `android-antifraud-banner.png`/`android-antifraud-settings.png`）、日志脱敏、`cargo deny` 与 `cargo audit` 0 漏洞通过（hickory-resolver 0.26.4、移除 rustls-pemfile；IJG/CDLA 宽松许可例外已登记）
- [x] 2026-12-24 Airhand 借鉴优化（送帧/恢复）：`mz-lan::frame_flow` 新增 `FrameDeduper` 与 `next_frame_deadline`，Windows/Linux 被控端画面未变化时跳过缩放/裁切/RGB→NV12/编码/RTP 发送（H.264 与 JPEG 回退；JPEG 静止每 5 秒补一帧维持 frame_ack），RTCP PLI/FIR 或重建编码器后强制送帧；Windows 主循环按计划时刻推进不再累积漂移（落后跳槽）；H.264 样本 duration 改用距上次成功样本的真实间隔以保持 RTP 时间戳对齐；`mz-ffi` 解码失败时 500ms 限频补发 PLI 并复用访问单元缓冲区。`mz-lan` 31 项（新增 4 项）通过、`mz-core` 65 项通过、`mz-linux` 9 项通过、`mz-ffi` 10 项通过、`mz-win-core` 36 通过/5 项与原基线相同的环境性失败；`cargo check --workspace --all-targets`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` 通过（详见 [docs/airhand-inspired-optimizations.md](docs/airhand-inspired-optimizations.md)）。
- [ ] 局域网直连完善：自动发现、扫码、DDNS/ACME 真实账号与域名联调
- [ ] P0：WebRTC 打洞 + 双栈候选 PoC
- [ ] P1：Windows 主控端、H.264 视频轨与 Windows 被控完善（多显示器/服务化）
- [ ] P2：Windows 服务锁屏/UAC 安全桌面与已登录用户会话实测（T3.8 服务安装/自动启动/监督器/登录界面 SYSTEM 回退已完成）、音频与文件传输的主控播放/面板接入（Windows 被控端 `--audio`/`--file-dir` 与 Rust 后端 T3.7/T3.9 已完成）、PC 前端 Windows D3D11VA/GPU 共享纹理与实机验证、Linux 零拷贝纹理与性能基准（T4.3 阶段二/三已完成 H.264 软件解码 RGBA 显示与软件像素缓冲平台纹理）、自动更新
- [ ] v1.0：安全评审与公测

## 贡献

提交前请阅读 `docs/development-plan.md` 中的任务编号与模块边界。由于项目采用 MIT 协议，**禁止复制 GPL/AGPL 项目的代码**（包括 RustDesk、Sunshine、Moonlight、Deskflow 等），只可参考公开的产品思路与协议思想；新增依赖须为 MIT/Apache-2.0/BSD 等宽松许可，并在 `THIRD_PARTY_LICENSES.md` 中登记。

## 许可证

[MIT](LICENSE) © 2026 猫爪远程 contributors
