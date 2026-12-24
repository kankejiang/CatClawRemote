# 猫爪远程 · 开发计划 v0.1

- 制定日期：2026-12-23
- 适用范围：Linux 与 Windows 10/11 被控端/主控端 + Android 8+ 主控端 + Rust 信令服务（决策更新：PC 端统一 **Flutter Desktop 前端 + Rust 后端**，见 10.4 与 ADR-0003；此前 Linux 端优先与暂缓 WinUI 3 的历史记录见 10.3）
- 许可：MIT
- 相关文档：[总体架构](architecture.md) · [协议草案](protocol.md) · [ADR-0001](adr/0001-architecture-decisions.md) · [ADR-0002](adr/0002-dual-stack-domain-ddns.md) · [ADR-0003](adr/0003-pc-flutter-rust.md)

## 1. 摘要

**目标：14 周内完成可内测的 Beta；第 10 周末交付 MVP。**

| 阶段 | 周期 | 交付物 | 退出标准（Gate） |
| --- | --- | --- | --- |
| M0 仓库与方案冻结 | 第 1 周 | 仓库骨架、MIT、架构/协议/计划、CI、Cloudflare Tunnel 联调环境 | 协议 v0.1 冻结；CI 绿；Tunnel 能把本地信令暴露为 `wss://` |
| M1 P0 技术验证 | 第 2–3 周 | Windows 被控 + Android 主控最小闭环；Windows 主控最小验证 | 1080p30 可跑；记录 P2P 打洞成功率与 TURN 回落延迟；做出继续/调整决策 |
| M2 P1 MVP | 第 4–10 周 | Windows 双角色 + Android 主控 MVP 安装包 | 满足第 8 节 MVP 验收指标；完成安全自测；可内测 |
| M3 P2 Beta | 第 11–14 周 | Service/UAC、音频、文件传输、自动更新、安装签名、文档 | 通过安全评审与回归；对外 Beta |
| M4 v1.0 | 第 15 周起 | 性能优化、1080p60、多屏增强、稳定性 | 视 Beta 数据决定 |

**关键前提（必须在第 1 周确认）：**

1. 有一个可托管在 Cloudflare 的域名 + Cloudflare 账号，用于 Named Tunnel 与 DNS。
2. 第一版接受“无账号体系”：设备码 + 一次性密码 + 被控端确认。
3. 团队至少 1 名 Rust、1 名 Flutter/Dart（PC 前端）、1 名 Android/Kotlin；测试与运维可兼职。
4. 不复制任何 GPL/AGPL 代码；依赖准入按 MIT/Apache/BSD/ISC 执行。

## 2. 范围

### 2.1 本期范围（MVP → Beta）

- **Windows 被控端**：屏幕捕获、H.264 硬编、键鼠注入、剪贴板文本、单/多显示器、被控确认、一次性密码、隐私屏（Beta）。
- **PC 主控端（Windows / Linux，Flutter Desktop）**：Flutter 界面、设备码/历史、Rust 后端解码渲染（平台纹理）、键鼠控制、全屏、多屏切换。
- **Android 主控端**：Kotlin + Compose、设备码/扫码、WebRTC 解码渲染、触控板/直接触控、虚拟键盘与组合键、剪贴板文本。
- **信令服务**：Rust axum WebSocket、设备注册、连接请求、SDP/ICE 转发、TURN 短期凭证、限流。
- **网络**：Cloudflare Tunnel 仅暴露信令；STUN 地址发现；ICE UDP 打洞；TURN 兜底（Cloudflare Realtime TURN / 自建 coturn）。
- **双栈与域名**：ICE 同时收集 IPv4/IPv6 候选；域名同时解析 A/AAAA 并按 Happy Eyeballs v2 建连；被控端可选直连网关（WSS）与 DDNS 更新（Cloudflare DNS / DuckDNS / RFC 2136）；主控端支持域名/IP 直连。
- **安全**：DTLS-SRTP、设备 Ed25519 身份、SDP 指纹签名、SAS 确认码、一次性密码、连接确认。

### 2.2 非本期范围

- Android 被控端、iOS、macOS、Web 端（Linux 端已提前进入当前范围；Wayland 后续补齐）
- 4K/144Hz、游戏手柄、远程打印、摄像头
- 账号体系、云设备列表同步、企业后台、多租户
- 商业级 24×7 运维与 SLA

## 3. 技术基线（已定，不再讨论）

- PC 前端：Flutter Desktop（Dart + Flutter），一套 UI 覆盖 Windows/Linux；PC 后端：Rust（`mz-core`、`mz-lan`、`mz-win-core`、`mz-linux`、`mz-host`、`server/signaling`），经 `flutter_rust_bridge` FFI 与 Flutter 通信；原 `minifb` 主控窗口仅作调试/无界面验证壳。
- Android：Kotlin 原生 + Jetpack Compose + WebRTC Android SDK；**不引入 Rust/JNI**。
- 传输：标准 WebRTC；视频 H.264；输入/剪贴板/文件走 DataChannel；音频（P2）Opus。
- Cloudflare Tunnel 只做信令；**音视频绝不经过 Tunnel**；地址发现靠 STUN；直连失败走 TURN。
- 双栈：ICE 收集 IPv4/IPv6 全族候选；信令/直连的 TCP/TLS 建连遵循 RFC 8305 Happy Eyeballs v2；纯 v4 ↔ 纯 v6 由双栈 TURN 兜底。
- 域名直连与客户端 DDNS：见 `docs/adr/0002-dual-stack-domain-ddns.md`；直连网关默认关闭，仅按需开放单端口。
- 仓库结构见 README；Rust workspace 包含 `mz-core`、`mz-win-core`、`mz-host`、`server/signaling`。

## 4. 团队与协作方式

| 角色 | 人数 | 主要负责 |
| --- | --- | --- |
| Rust 系统工程师 | 1–2 | 信令服务、webrtc-rs、Windows/Linux 捕获/编解码/输入、FFI 桥接 |
| PC 前端工程师（Flutter） | 1 | Flutter Desktop UI（Windows/Linux）、画面纹理渲染、托盘/安装包 |
| Android 工程师 | 1 | Compose、WebRTC SDK、MediaCodec、触控交互 |
| 测试/运维（兼职） | 0.5 | 网络矩阵、回归、构建与发布、安全扫描 |

**协作约定：**

- 分支：`main` 保持可构建；功能分支 `feat/<task-id>-<slug>`；修复 `fix/<task-id>-<slug>`。
- 提交：Conventional Commits（`feat:` / `fix:` / `docs:` / `chore:`）。
- 每个 PR 必须关联任务编号（如 `T1.3`），CI 通过 + 1 人 Review 后合并。
- 每周一次 Demo（周五）；每两周一次 Gate 检查；风险与决策写入 `docs/adr/`。
- 版本号：SemVer；MVP 打 `v0.2.0`，Beta 打 `v0.5.0`，1.0 为 `v1.0.0`。
- 估算单位：人日（pd），仅用于排期，预计误差 ±30%。

## 5. WBS 任务分解

> 阶段：`P0` = 第 1–3 周；`P1` = 第 4–10 周；`P2` = 第 11–14 周。依赖列为任务 ID。

### E0 基础设施与工程化（3.5 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T0.1 | 仓库骨架、MIT、README、架构/协议/ADR/计划 | 当前仓库 | 1 | M0（已完成） | — |
| T0.2 | Rust workspace 可构建；CI：fmt/clippy/test/cargo-deny | `.github/workflows/ci.yml`、`deny.toml` | 0.5 | M0 | T0.1 |
| T0.3 | Windows 开发环境文档（VS 2022 构建工具、Flutter SDK、Rust 工具链）；Android 环境文档 | `docs/dev-setup.md` | 1 | M0 | — |
| T0.4 | Cloudflare Named Tunnel 本地联调：`cloudflared` 把 `127.0.0.1:8080` 暴露为 `wss://signal.<domain>` | `infra/cloudflare/config.example.yml` + 验证记录 | 0.5 | M0 | 域名/账号 |
| T0.5 | Issue/PR 模板、分支保护、依赖许可清单 | `.github/`、`THIRD_PARTY_LICENSES.md` | 0.5 | M0 | — |

### E1 信令与接入（Rust，8 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T1.1 | axum WebSocket 服务：连接、信封解析、心跳、错误码 | `server/signaling` 可运行 | 1.5 | P0 | T0.2 |
| T1.2 | 设备注册：设备码、一次性密码哈希、TTL、在线状态 | `host_register` / `connect_request` | 1.5 | P1 | T1.1 |
| T1.3 | 会话房间：`incoming_connection`、accept/reject、offer/answer/ICE 转发 | 信令转发闭环 | 1.5 | P1 | T1.2 |
| T1.4 | TURN 短期凭证：Cloudflare Realtime TURN API / coturn REST | `turn_credentials` 消息 | 1.5 | P1 | T1.1 |
| T1.5 | 限流、密码错误退避、结构化日志、基础指标 | 防爆破与可观测性 | 1 | P1 | T1.2 |
| T1.6 | 部署文档：cloudflared + systemd/Docker + 健康检查 | `infra/cloudflare/README.md` | 1 | P2 | T1.1 |
| T1.7 | 被控端直连网关：内置 WSS 服务（默认 `:8443`，TLS，复用信令 `mode=direct`） | 直连信令入口 | 3 | P2 | T1.3 |
| T1.8 | 直连证书：ACME/Let's Encrypt 申请续期；自签 + 指纹固定（TOFU） | 证书管理 | 1.5 | P2 | T1.7 |

### E2 WebRTC 与连接生命周期（10 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T2.1 | Windows `webrtc-rs` 对端封装：PeerConnection、DTLS、DataChannel、H.264 Track | `mz-win-core` 会话模块 | 3 | P0 | T1.1 |
| T2.2 | Android WebRTC SDK 对端封装：信令、PeerConnection、DataChannel、SurfaceView | Android PoC | 2 | P0 | T1.1 |
| T2.3 | ICE：候选收集（host/srflx/relay）、交换、IPv6、TURN 回落 | 连接策略模块 | 2 | P0 | T2.1, T2.2 |
| T2.4 | 会话恢复：信令重连、ICE restart、切网（Wi-Fi ↔ 5G） | 重连策略 | 2 | P1 | T2.3 |
| T2.5 | 性能统计：RTT、码率、FPS、丢包、编码耗时；`session.stats` | HUD 数据源 | 1 | P1 | T2.4 |
| T2.6 | IPv4/IPv6 双栈：host/srflx/relay 双族候选收集与交换；排除 IPv6 link-local；双栈 TURN 配置 | 双栈连接 | 2 | P1 | T2.3 |
| T2.7 | 域名解析器：`hickory-resolver` 查 A+AAAA、TTL 缓存、连接时强制刷新、可选 DoH；Happy Eyeballs v2 | `mz-core::resolver` | 1.5 | P1 | T2.3 |

### E3 Windows 被控端（MVP 11.5 pd + P2 10 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T3.1 | `Windows.Graphics.Capture` 捕获主显示器到 D3D11 Texture2D | `mz-win-core::capture` | 3 | P0 | T0.3 |
| T3.2 | Media Foundation H.264 硬编 MFT：关键帧、码率、NV12、软编回退 | `mz-win-core::encode` | 3.5 | P0 | T3.1 |
| T3.3 | 输入注入：SendInput 绝对/相对鼠标、按键、滚轮、键盘符号 | `mz-win-core::input` | 2 | P1 | T2.3 |
| T3.4 | 多显示器枚举/选择、DPI 缩放 | 显示器管理 | 2 | P1 | T3.1 |
| T3.5 | 剪贴板文本同步（可开关） | `clipboard.text` | 1 | P1 | T2.3 |
| T3.6 | 隐私屏：黑屏/隐藏桌面（被控端选项） | 隐私屏开关 | 1.5 | P2 | T3.1 |
| T3.7 | 音频：WASAPI loopback 捕获 + Opus 编码 + WebRTC Audio Track | 远程声音 | 2 | P2 | T2.3 |
| T3.8 | Windows Service（SYSTEM）+ 会话内 Agent；开机自启；UAC/锁屏支持 | `mz-host` 服务模式 | 4 | P2 | T3.3 |
| T3.9 | 文件传输：`file.offer/chunk/complete`，64KB 分块，断点续传 | 文件面板后端 | 2.5 | P2 | T2.3 |
| T3.10 | 被控端自动更新与静默安装（与 T7.3 协同） | 更新通道 | 2 | P2 | T7.3 |
| T3.11 | DDNS 更新器：STUN 探测公网 IPv4/IPv6；Cloudflare DNS / DuckDNS / RFC 2136；DPAPI 存凭证；变化才更新 | 被控端 DDNS 设置 | 2.5 | P2 | T3.4 |
| T3.12 | 直连模式集成：监听端口、Windows 防火墙规则、TLS 证书接入、与 T1.7 对接 | 被控端“允许直连”开关 | 1.5 | P2 | T1.7, T3.11 |

### E4 PC 主控端（Flutter Desktop + Rust，12 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T4.1 | Flutter Desktop 工程（Windows/Linux）：托盘、主窗口、连接页、设置页、被控确认弹窗 | `apps/desktop` | 2.5 | P1 | T0.3 |
| T4.2 | Rust FFI 边界：`flutter_rust_bridge` 生成绑定；初始化、连接、事件订阅、渲染纹理句柄；Dart 封装 | `mz-core` / `mz-lan` 桥接层 | 2 | P1 | T3.1 |
| T4.3 | 解码渲染：Rust 解码 → 共享内存/平台纹理（Windows D3D11VA 共享纹理，Linux 软件纹理回退）→ Flutter 纹理组件 | 低延迟画面 | 3 | P1 | T4.2 |
| T4.4 | 主控输入：Flutter 采集键鼠/手势 → FFI → Rust 注入；全屏、快捷键、Ctrl+Alt+Del 屏蔽说明 | 控制输入 | 1.5 | P1 | T3.3 |
| T4.5 | 设备码连接、历史记录、错误提示、诊断页（RTT/码率/路径） | 连接体验 | 1.5 | P1 | T2.5 |
| T4.6 | 多显示器切换、窗口/全屏切换、分辨率适配 | 多屏控制 | 1.5 | P1 | T3.4 |
| T4.7 | 主控端“域名/IP 直连”入口：域名输入、A/AAAA 解析结果、证书指纹确认、连接诊断 | 直连 UI | 1 | P2 | T2.7, T4.5 |

### E5 Android 主控端（Kotlin，12 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T5.1 | Compose 工程：设备码输入、扫码（CameraX/ML Kit 可选）、历史、设置 | `apps/android` | 2 | P1 | T0.3 |
| T5.2 | WebRTC Android SDK：信令、PeerConnection、DataChannel、SurfaceView 渲染 | 拉流闭环 | 2 | P0 | T2.2 |
| T5.3 | 触控：触控板模式（相对移动）、直接触控、单指/双指滚动、长按右键、捏合缩放 | 触控层 | 3 | P1 | T5.2 |
| T5.4 | 输入辅助：虚拟键盘（含 Ctrl/Alt/Win/Tab/Esc/F1–F12）、外接鼠标 | 输入层 | 2 | P1 | T5.3 |
| T5.5 | 剪贴板文本、画质档位（流畅/均衡/高清）、统计 HUD | 体验项 | 1.5 | P1 | T5.2 |
| T5.6 | 稳定性：切网重连、亮屏保持、前后台生命周期、错误提示 | 连接生命周期 | 1.5 | P1 | T2.4 |
| T5.7 | Android“域名直连”入口：域名输入、A/AAAA 解析（系统 DNS / 可替换 Dns）、直连 WSS TLS、证书指纹确认 | 直连 UI | 1 | P2 | T2.7, T5.6 |

### E6 安全与合规（5.5 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T6.1 | 设备身份 Ed25519；SDP DTLS 指纹签名与验签 | 身份模块 | 2 | P1 | T2.1 |
| T6.2 | 首次配对 SAS 6 位确认码；配对记录与“信任此设备” | 配对流程 | 1 | P1 | T6.1 |
| T6.3 | 一次性密码、被控端确认弹窗、错误次数限制联调 | 安全联调 | 0.5 | P1 | T1.2, T1.5 |
| T6.4 | 威胁建模与安全评审；`cargo audit`、`cargo-deny`；隐私说明 | 安全评审报告 | 1.5 | P2 | M2 |
| T6.5 | 防诈骗提示、日志脱敏、依赖许可清单核对 | 合规检查 | 0.5 | P2 | T6.4 |

### E7 测试、发布与文档（6 pd）

| ID | 任务 | 产出 | 估算 | 阶段 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| T7.1 | 网络矩阵测试：家宽（电信/移动/联通）、4G/5G、公司网；记录 NAT 类型与打洞成功率 | 测试报告 | 2 | P1/P2 | M2 |
| T7.2 | 性能基准：端到端延迟、FPS、码率、CPU/内存；对比 P2P 与 TURN | 基准报告 | 1.5 | P1 | T2.5 |
| T7.3 | 安装包与发布：Windows MSI/EXE、Android APK；签名；版本检查 | 安装包与 Release 流程 | 1.5 | P2 | T4.5, T5.1 |
| T7.4 | 用户文档：安装、连接、常见问题、隐私说明、自建信令/TURN 指南 | `docs/guide/` | 1 | P2 | — |
| T7.5 | Beta 回归、缺陷清零、发布说明 | `v0.5.0` Beta | 1（不含回归工时） | P2 | T7.1–T7.4 |
| T7.6 | 双栈与域名/DDNS 专项测试：v4/v6/双栈、纯 v4↔纯 v6（双栈 TURN）、域名直连、DDNS 变更传播 | 测试报告 | 1.5 | P2 | T7.1 |

**估算汇总：** 原估算 MVP 65–70 pd、P2 15–20 pd；加入双栈/域名/DDNS 后，MVP（含 T2.6、T2.7）约 68–74 pd，P2 约 27–32 pd，总计约 100–106 pd。3 人并行开发、0.5 人测试/运维时，MVP 10 周、Beta 14 周仍可行，但 T1.7/T3.11/T3.12 必须从 W11 起并行推进；若只保留“设备码模式”，域名直连与 DDNS 可推迟到 v0.6。

## 6. 14 周排期

| 周 | Rust/信令 | Windows 被控 | PC 主控（Flutter Desktop + Rust） | Android 主控 | 测试/交付 |
| --- | --- | --- | --- | --- | --- |
| W1 | 仓库/CI、Tunnel 联调 | 环境与 WGC 调研 | Flutter SDK 与空工程（apps/desktop） | 环境与 SDK 验证 | 协议 v0.1 评审 |
| W2 | T1.1 信令骨架、T2.6 双栈候选 | T3.1 捕获、T3.2 编码 PoC | T4.2 flutter_rust_bridge 边界 | T2.2 WebRTC PoC | P0 联调 |
| W3 | T2.3 ICE/STUN/TURN、T2.7 域名解析器 | 编码参数调优 | 解码/纹理 PoC | SurfaceView 渲染 | **P0 Gate**：延迟/打洞/双栈数据 |
| W4 | T1.2 设备注册 | 会话接入 T2.1 | T4.1 Flutter UI 壳 | T5.1 连接页 | 测试用例设计 |
| W5 | T1.3 会话转发 | 捕获→编码→Track | T4.3 纹理渲染 | T5.2 拉流 | 端到端联调 |
| W6 | T1.4 TURN 凭证 | 键鼠注入 T3.3 | T4.4 输入 | T5.3 触控 | 内测机部署 |
| W7 | T1.5 限流/日志 | 剪贴板 T3.5 | T4.5 连接/诊断 | T5.4 虚拟键盘 | 安全联调（T6.1–T6.3） |
| W8 | T2.4 重连 | 多屏 T3.4 | T4.6 多屏切换 | T5.5 设置/HUD | 网络矩阵第一轮 |
| W9 | 修复/性能 | 性能与稳定性 | 性能与稳定性 | T5.6 生命周期 | 性能基准 T7.2 |
| W10 | 代码冻结 | 缺陷修复 | 缺陷修复 | 缺陷修复 | **MVP Gate**：`v0.2.0` |
| W11 | 部署/运维 T1.6 | T3.8 Service + UAC；T3.11 DDNS 更新器 | 打包协作 | 体验打磨 | 回归测试 |
| W12 | T1.7 直连网关、安全评审 T6.4 | T3.7 音频、T3.12 直连集成 | T4.7 域名直连入口 | T5.7 域名直连入口 | 安全测试 |
| W13 | T1.8 证书/部署、依赖许可审计 | T3.9 文件传输、T3.10 更新 | 安装包联调 | APK 签名/发布 | T7.6 双栈/域名/DDNS 测试 |
| W14 | 发布冻结 | 修复 | 修复 | 修复 | **Beta Gate**：`v0.5.0` |

> 如果 TURN 成本或跨境延迟不可接受，W3 的 P0 Gate 就要决定是否立刻上自建 coturn；不要拖到 P2。

## 7. 测试计划

### 7.1 设备矩阵

- Windows 10 22H2（x64）、Windows 11 23H2/24H2（x64）；NVIDIA/AMD/Intel 核显各至少 1 台。
- Android 10/12/14/16；至少 1 台千元机（硬解性能基线）+ 1 台旗舰机。
- 分辨率：1366×768、1920×1080、2560×1440、3840×2160；DPI 100%/125%/150%。

### 7.2 网络矩阵（每个版本至少跑一轮）

| 网络组合 | 验证目标 |
| --- | --- |
| 家宽 ↔ 同一家宽 | 局域网直连延迟 |
| 家宽 ↔ 家宽（跨运营商） | 打洞成功率、延迟、丢包 |
| 家宽 ↔ 4G/5G | CGNAT 下打洞成功率、TURN 回落 |
| 公司网（仅 443 出网）↔ 家宽 | 信令可达、TURN over TLS 可用 |
| 双栈家宽 ↔ 双栈家宽 | IPv4/IPv6 候选收集、ICE 选路、延迟对比 |
| IPv6-only（4G/5G）↔ 双栈家宽 | IPv6 直连成功；失败回退 TURN |
| 纯 IPv4 ↔ 纯 IPv6 | 直连不可达，双栈 TURN 兜底成功 |
| 域名直连（A-only / AAAA-only / A+AAAA） | Happy Eyeballs、TTL 刷新、证书指纹确认 |
| DDNS 变更（修改 A 或 AAAA） | 主控端在 2 个 TTL 周期内连到新地址 |
| 弱网：限速 1 Mbps / 5% 丢包 | 自适应码率、清晰度与操作跟手性 |

### 7.3 测试类型

- 单元测试：协议序列化、密码/TTL、ICE 候选过滤、SAS 计算。
- 集成测试：信令房间、TURN 凭证、WebRTC 建连（本地/容器）。
- 手工测试：触控手势、剪贴板、多屏、UAC/锁屏（P2）。
- 安全测试：密码爆破、Replay（重放）、中间人（篡改 SDP 指纹）、TURN 凭证过期、未授权连接、剪贴板注入。
- 验收测试：按第 8 节指标逐项记录截图/日志/数据。

## 8. 验收指标

### 8.1 P0 Gate（第 3 周末）

- [ ] 经 Cloudflare Tunnel 的 WSS 信令可用；Cloudflare 不承载任何媒体流量（抓包验证）。
- [ ] Windows 被控 → Android 主控 1080p30 画面可看、可操作。
- [ ] 记录到至少 10 组网络测试的 ICE 结果：直连成功/失败、回落 TURN 延迟、端到端延迟。
- [ ] 双栈最小验证：同一域名 A + AAAA 均可解析；IPv4 候选与 IPv6 候选均能出现在 ICE 候选中。
- [ ] 决策记录：是否继续当前方案；TURN 用 Cloudflare 还是自建 coturn；是否调整编码参数。

### 8.2 MVP Gate（第 10 周末）

- [ ] 安装 → 输入设备码 → 看到第一帧 ≤ 30 秒。
- [ ] 1080p30 默认，30 FPS 稳定；局域网端到端延迟 ≤ 50ms；典型家宽 P2P ≤ 80ms。
- [ ] 打洞失败时自动切 TURN，用户无感知；TURN 状态有 HUD 显示。
- [ ] 双栈：IPv4-only、IPv6-only、双栈客户端均可连接；纯 IPv4 ↔ 纯 IPv6 经双栈 TURN 可连。
- [x] 域名解析器：A + AAAA 并发查询、TTL 缓存、连接时强制刷新、Happy Eyeballs 生效（`mz-core::resolver`，见 10.15；DoH 配置 API 已提供）。
- [ ] Windows 主控 ↔ Windows 被控、Android 主控 → Windows 被控 均可用。
- [ ] 输入延迟可接受：鼠标移动/点击/滚轮、常用快捷键、文本输入、中文输入法（被控端本机输入法）可用。
- [ ] 连续 60 分钟会话不掉线；断线 ≤ 3 秒自动重连。
- [ ] 被控端 1080p30 编码（硬编）CPU ≤ 15%（4 核现代 CPU 参考值）；内存 ≤ 200 MB。
- [x] 安全自测通过：DTLS-SRTP 生效、错误密码被拒与连续错误退避 `rate_limited`、SDP 指纹篡改被拒、SAS 确认码可见与配对记录、被控端终端确认/拒绝与 `busy` 拒绝（T6.1–T6.3；见 10.16–10.18）。
- [x] 无 GPL/AGPL 依赖；`cargo deny`、`cargo audit` 通过（2026-12-24 本地复核 `advisories ok, bans ok, licenses ok`、364 个依赖 0 漏洞；见 10.19）。

### 8.3 Beta Gate（第 14 周末）

- [x] Windows Service 支持开机自启、服务安装/卸载/状态与活动会话 Agent 监督（T3.8：LocalSystem 自动启动服务、`mz-host --install-service/--uninstall-service/--service-status`、WTS 活动会话/登录界面 SYSTEM 回退 Agent 启动、失败退避重启；SCM 实测 Session 2 启动 Agent 并完成信令注册/端口监听与干净停止；见 10.28）。
- [ ] 锁屏/UAC 安全桌面远程输入与真实登录界面/已登录用户会话主控端端到端验证（T3.8 已具备 `winsta0\Winlogon` 登录界面回退路径，但未从主控端实际验证登录界面画面/输入；已登录用户会话 `WTSQueryUserToken` 路径、已登录锁屏桌面切换与 UAC consent 安全桌面/uiAccess 待专项实现与验证；见 10.28 与 L13）。
- [ ] 音频远程播放可用（可关闭）；文件传输可用；隐私屏可用。（T3.6 Windows 隐私屏、T3.9 文件传输后端 + Windows `--file-dir` 接收、T4.8 PC 桌面文件传输面板（路径输入/图形文件选择器 + FFI `send_file` + 发送记录 + 进度/暂停/取消保留断点续传 + 接收端磁盘空间预检）与 Linux 被控端 `--file-dir` 接收（终端被控端默认逐文件 y/N 确认，拒绝回复 `user_rejected`）、T3.5/T4.4 PC 主控端与 Linux 被控端剪贴板文本双向同步、T3.7 音频后端 + Windows `--audio` 采集发送、L9 Linux 隐私屏（`--privacy-screen`，X11 全屏黑色覆盖窗口 + 空白光标，会话结束自动恢复，Linux 真实端到端验证）已实现；Android 文件面板与被控端到主控端文件回传、Android/Flutter/Linux 主控端音频播放与开关 UI、真实音频端点采集待后续；见 10.22/10.26/10.27/10.37/10.39/10.41/10.42/10.43/10.44/10.45）
- [ ] 安装包可安装/升级/卸载；Android APK 可正常安装。
- [ ] 域名/IP 直连可用：A-only、AAAA-only、A+AAAA 域名均可连接；自签名/ACME 证书路径均验证；直连端口默认关闭、按需放行。（T1.8 已实现 ACME/Let's Encrypt HTTP-01 签发与续期、证书链发送与直连网关热重载；自签路径已验证，ACME 以本地模拟 CA 端到端验证通过，真实域名/80 端口联调待用户提供域名；见 10.21）
- [ ] DDNS 更新器可用：Cloudflare DNS（A/AAAA）与 DuckDNS 至少各验证 1 种；记录变化后 2 个 TTL 内生效；凭证不落明文日志。（T3.11 已实现 Cloudflare/DuckDNS/RFC 2136、STUN 双栈、Windows DPAPI 凭证与变更才更新；本地模拟 API/DNS 验证通过，真实 Cloudflare/DuckDNS 账号联调待用户提供 Token；见 10.20）
- [x] 安全评审无高危未闭环项；隐私说明与防诈骗提示上线（`docs/security-review.md`、`docs/privacy.md`、Android 首页/「我的」与各被控端启动/确认提示；见 10.19）。
- [ ] 网络矩阵与设备矩阵全部通过；Beta 回归无 P0/P1 缺陷。

## 9. 风险与预案

| 风险 | 可能性 | 影响 | 预案 |
| --- | --- | --- | --- |
| 国内运营商 NAT 导致打洞成功率低 | 高 | 中 | P0 先测；提高 TURN 容量；考虑自建 coturn 境内节点；优化候选策略（IPv6 优先） |
| 纯 IPv4 与纯 IPv6 无法直连 | 中 | 中 | 双栈 TURN 兜底；测试矩阵覆盖；文档明确说明；考虑 NAT64/DNS64 网络 |
| IPv6 前缀/隐私地址变化导致 AAAA 过期 | 中 | 中 | DDNS 更新器网络切换即探测；稳定接口 ID；TTL 60–120 秒；连接失败强制重解析 |
| 运营商 DNS 污染/缓存陈旧 | 中 | 中 | 并发 A/AAAA、TTL 缓存、连接失败强制刷新；可选 DoH |
| 直连网关暴露端口被扫描/爆破 | 中 | 高 | 默认关闭；仅放行单端口；TLS、限流、密码退避、被控确认、SAS 码；不提供静默接受 |
| DDNS API Token 泄露 | 低 | 高 | Windows Credential Manager/DPAPI；最小权限 Token；日志脱敏；支持自建 RFC 2136 |
| Cloudflare Realtime TURN 国内绕境外、延迟高/受限 | 中 | 高 | Beta 前自建 coturn（境内/香港）；Cloudflare TURN 仅作海外备用 |
| Cloudflare 接入不稳定 | 中 | 中 | 信令服务可替换域名/自建入口；客户端信令地址可配置；不把媒体放 Cloudflare |
| Flutter Desktop + Rust FFI/纹理桥接成本高 | 中 | 中 | 先做最小 FFI 例子；固定 flutter_rust_bridge 与 Flutter/Rust 版本；视频走共享内存/平台纹理，避免逐帧拷贝 |
| WGC 抓不到独占全屏/受保护内容 | 中 | 低 | 文档说明；必要时回退 DXGI Desktop Duplication（P2） |
| UAC/锁屏桌面隔离 | 高 | 中 | MVP 明确不支持；P2 用 Service + 会话内 Agent 专项攻关 |
| Android 厂商后台限制/切网断连 | 中 | 中 | 主控端前台运行；监听网络回调；ICE restart；重连 UI 友好 |
| H.264 专利与硬件兼容 | 中 | 中 | 优先硬件 MFT；AV1 作为长期选项；法务评估专利池（若商业化） |
| 依赖许可证污染（AGPL/GPL） | 中 | 高 | `cargo-deny` 白名单；PR 模板确认；参考开源只读不复制代码 |
| 被用于电信诈骗 | 中 | 高 | 被控确认、一次性密码、SAS 码、限流、审计、防诈骗提示；不提供静默安装/隐藏运行 |
| 范围蔓延（多平台/游戏/4K） | 高 | 中 | 本文档“非本期范围”为硬约束；新需求进入 backlog 排期评审 |

## 10. 立即开始（第 1 周任务清单）

- [x] **T0.2（部分）** 补齐 `Cargo.toml` 工作区可构建；`cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 已通过；CI 已配置，`cargo deny check` 待安装后在 CI 验证。
- [x] **T0.3** 写 `docs/dev-setup.md`：Windows 11 + Flutter Desktop（Windows desktop）+ Rust 工具链；Android Studio + 真机。（原 WinUI 3 环境说明已按 ADR-0003 更新）
- [ ] **T0.4** 申请/确认域名；创建 Named Tunnel；用 `cloudflared` 将本地 `127.0.0.1:8080` 暴露为 `wss://signal.<domain>`；记录配置。（示例配置已就绪，待真实域名/账号）
- [ ] **协议评审**：冻结 `docs/protocol.md` 的 v0.1（至少冻结 `hello`、`host_register`、`connect_request`、`session_started`、`offer/answer/ice_candidate`）。（消息已实现并有集成测试，待正式评审冻结）
- [x] **T1.1** 搭出可回显的 axum WebSocket 服务，作为 Tunnel 联调目标。
- [x] **T1.2** 设备注册：`host_register` / `host_registered`、一次性密码哈希、TTL、在线状态。
- [x] **T1.3** 会话房间：`connect_request`、`incoming_connection`、accept/reject、`session_started`、offer/answer/ICE 转发、断线清理。
- [x] **T1.4** TURN 短期凭证：coturn `use-auth-secret` REST 签发、`turn_refresh` → `turn_credentials`、会话自动下发；Cloudflare API 直连签发待接入。
- [x] **T1.5** 限流、密码错误退避、结构化日志、基础指标（`/healthz` 含设备/会话计数）。
- [ ] 建好 Android 空工程与 Flutter Desktop 空工程（`apps/desktop`，在各自开发机上生成后提交）。

### 10.1 执行记录（2026-12-23）

- 已完成并验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（`mz-core` 6 个单测、`mz-signaling` 4 个 TURN 单测、5 个会话集成测试、1 个握手集成测试）。
- 信令服务已覆盖：`/healthz`、`/ws`、`hello`/`heartbeat`、设备注册与一次性密码 TTL、连接建立/拒绝、SDP/ICE 双端转发、TURN 凭证与刷新、连接级限流、密码错误指数退避、断线清理。
- 环境限制：当前云主机为 Linux，无 Windows/Android Studio，WinUI 3 与 Android 空工程需在对应开发机生成后提交；`cargo-deny` 与 Cloudflare 真实隧道联调待补。
- 下一步（按计划）：T0.4 真实 Cloudflare Tunnel 验证 → T1.6 部署文档/容器化 → T2.1/T2.2 WebRTC PoC（Windows/Android 开发机）→ T2.7 `mz-core::resolver` 双栈解析与 Happy Eyeballs。

### 10.2 局域网直连优先（2026-12-23，用户调整：暂缓 Cloudflare）

- [x] **LP-1 本地信令网关**：`mz-lan` 在主机上启动 `mz-signaling` 网关（默认 `0.0.0.0:8080/ws`，关闭 STUN/TURN），不依赖 Cloudflare。
- [x] **LP-2 局域网主机/主控流程**：`mz-lan-host` / `mz-lan-connect` CLI，复用 `hello` / `host_register` / `connect_request` / `connection_accepted` / `session_started` / `offer` / `answer` / `session_end`。
- [x] **LP-3 局域网 WebRTC DataChannel**：`webrtc` 0.21.5（webrtc-rs），纯 host candidate + 非 trickle ICE；`control` DataChannel `ping/pong` 验证通过。
- [x] **验证**：`cargo test -p mz-lan --test lan_flow` 通过；SDP 中 host candidate 为局域网地址 `172.18.17.168`；两个独立进程通过 `ws://172.18.17.168:<port>/ws` 实测连通。
- [x] **LP-4 直连网关 TLS/证书（主机侧 + Android T5.7 已接入）**：WSS（T1.7/T1.8）已接入 TLS + 自签名证书持久化 + SHA-256 指纹固定校验（rustls/tokio-rustls + rcgen + rustls-pemfile），`mz-host --direct` 自动添加 Windows 防火墙规则并打印 `wss://` 地址与证书指纹；`ControllerConfig.tls_fingerprint` 完成主控端指纹固定校验；Android 端域名直连入口（A/AAAA 解析、首次证书指纹确认弹层、TOFU 持久化、指纹变化拒绝）已接入（见 10.12）；ACME 证书待后续。
- [ ] **LP-5 局域网自动发现与确认交互**：mDNS/UDP 广播发现待实现；被控端终端交互确认（`y/N`，`--auto-accept` 可关闭）、SAS 6 位确认码与配对记录已接入（T6.2/T6.3），Flutter Desktop/Android 图形确认弹窗待接入。
- [ ] **LP-6 客户端接入**：Flutter Desktop（Windows/Linux 双角色）与 Android Kotlin 主控端接入 LAN 直连；开发机环境待补。
- [x] **LP-7 视频管线（WGC 捕获 + H.264 视频轨 + 硬件 MFT 优先/PLI + 码率自适应 + Linux H.264 视频轨已打通）**：Windows.Graphics.Capture 捕获（失败自动回退 GDI）+ Media Foundation H.264 编码（硬件 MFT 优先、软件回退、响应 RTCP PLI/FIR 强制 IDR、TWCC/GCC 码率自适应在线更新 CBR 码率）+ WebRTC video track 与 Android 解码渲染已完成（T3.1/T3.2/T2.2，见 10.7/10.8/10.9/10.13）；Linux 端 OpenH264 H.264 视频轨、主控端 OpenH264 解码与 HUD 统计、码率自适应及 JPEG 回退已完成（LX-9，见 10.14）。

### 10.3 PC 端策略调整：暂缓 WinUI 3，优先 Linux 端（2026-12-23）

用户决策：“pc端先不用winui3同步开发linux端”。执行如下：

| ID | 任务 | 状态 | 说明 |
| --- | --- | --- | --- |
| LX-1 | `Platform::Linux` 与协议兼容 | [x] | `mz-core` 新增 `linux`；信令服务/网关无需改动 |
| LX-2 | `mz-lan` 可复用会话层 | [x] | 新增 `HostRuntime`（连续会话）、`ControllerSession`、原始 DataChannel、PeerConnection 状态流；PoC CLI/测试保持兼容 |
| LX-3 | X11 截屏与 XTEST 输入 | [x] | `mz-linux::x11`：根窗口抓帧 BGRA→RGB、鼠标/滚轮/键盘 keysym→keycode 注入 |
| LX-4 | 帧/输入应用层协议 | [x] | JSON（`hello`/`frame`/`frame_ack`/`input`）+ 24KB 二进制分片；`FrameAssembler` 容忍乱序/重复；单测覆盖 |
| LX-5 | Linux 被控端 `mz-linux-host` | [x] | 本地网关 + 注册 + 连续会话 + JPEG 推流 + ack 背压 + 15 秒看门狗（容忍迟到 ack）+ 对端崩溃恢复；主控端断线/无帧 15 秒自动退出；108↔100 跨机双向实测通过 |
| LX-6 | Linux 主控端 `mz-linux-controller` | [x] | `minifb` 窗口显示 + 鼠标/键盘采集；`--headless --save-frame` 无窗口验证 |
| LX-7 | Xvfb 端到端实测 | [x] | 双 Xvfb：被控 1280×720 → 主控显示；鼠标移动/点击/滚轮/`a`/`Ctrl+C` 注入成功；release 10 fps（6 秒 60 帧）；主控 `SIGKILL` 后恢复接受新会话 |
| LX-8 | Wayland 捕获与输入 | [ ] | xdg-desktop-portal ScreenCast + PipeWire；RemoteDesktop portal（或 libei）注入 |
| LX-9 | H.264 视频轨替代 JPEG over DataChannel | [x] | `mz-linux::h264`：OpenH264（BSD-2-Clause，不使用 GPL libx264）Baseline ScreenContentRealTime CBR 编码/解码 + 动态码率；被控端 offer 含视频时走 WebRTC H.264 视频轨（GCC/TWCC + `AdaptiveBitrate` 共享模块），否则回退 JPEG；主控端默认 `recvonly` 视频 offer、RTP 解包 + OpenH264 解码、HUD（fps/kbps/RTT/模式）、`--no-video` 回退；Xvfb 双显示实测 1280×720@10fps、首帧 12,590 B、TWCC 估计 2,640,329 bps、HUD `H264 10FPS 104KBPS 0MS`、鼠标/左右键注入；详见 10.14 |
| LX-10 | Linux 桌面壳与完整体验 | [ ] | 正式 PC 壳统一由 `apps/desktop` Flutter Desktop 替代 `minifb`（ADR-0003，见 10.4）；多显示器、剪贴板、文件传输、音频 |
| LX-11 | 安全与直连网关 | [ ] | WSS/TLS（T1.7/T1.8）、图形确认弹窗、SAS/证书校验（身份验签/SAS/配对/终端确认已具备）、局域网自动发现；与 Windows/Android 共用 |

**对排期的影响：**

- Windows WinUI 3 任务（T4.1–T4.7 中依赖 UI 的部分）标记为**暂缓**；`mz-win-core` 的 Windows 捕获/编码/输入仍可先做 Rust 核心，待 WinUI 3 恢复时再接壳。
- Linux X11 首版已把“捕获 → 编码 → DataChannel → 渲染 + 输入注入”闭环用纯 Rust 验证，后续 H.264/视频轨与 Wayland 可复用同一 `mz-lan` 会话层。
- 风险：JPEG over DataChannel 的帧率/CPU/带宽不适合作为最终方案（debug 构建 1280×720 约 5 fps），LX-9 应优先安排；Wayland 在主流发行版占比上升，LX-8 需在 Beta 前完成。

### 10.4 PC 前端改用 Flutter Desktop + Rust 后端（2026-12-23）

用户决策：“PC 端前端使用跨平台框架，后端使用 Rust”，确认选型 **Flutter Desktop + Rust**（见 ADR-0003）。原 WinUI 3 方案废止，Linux `minifb` 主控窗口保留为调试/无界面验证壳。

| ID | 任务 | 状态 | 说明 |
| --- | --- | --- | --- |
| FD-1 | 决策与文档更新 | [x] | 新增 ADR-0003；更新 README、architecture、development-plan、dev-setup 与 apps/desktop 说明 |
| FD-2 | 初始化 Flutter Desktop 工程 | [ ] | Windows 开发机安装 Flutter SDK（Windows desktop），在 `apps/desktop` 生成 Windows/Linux 工程 |
| FD-3 | Rust FFI 桥接 | [x] | 已接入 `flutter_rust_bridge 2.13.0`（`crates/mz-ffi` 生成绑定 + Dart `NativeBridge` 封装，初始化/真实会话事件流/最新帧读取/输入转发/关闭；真实本地 HostRuntime 集成测试与 DLL 加载冒烟通过，见 10.30；UI 接线与纹理见 FD-4/T4.3） |
| FD-4 | 画面纹理渲染 | [ ] | 阶段一（10.31）：直连模式真实 FFI 会话 + JPEG 回退帧 `Image.memory` 软件显示；阶段二（10.32）：`mz-ffi` OpenH264 软件解码 H.264 视频轨为 RGBA 帧 + Flutter `RawImage` 显示；10.33：真实本地 HostRuntime H.264 视频轨端到端已验证；10.34：新增 FFI C ABI `mz_ffi_copy_latest_rgba`、Linux runner `FlPixelBufferTexture` 平台纹理（`Texture` 显示、跳过 Dart 字节拷贝/解码，Debian 真实直连端到端验证）与 Windows runner 软件像素缓冲纹理桥（cl `/W4 /WX` 语法检查通过，未实跑 Flutter Windows 构建）；待 Windows D3D11VA/GPU 共享纹理、真实被控端长时 H.264 性能基准与 Windows runner 实机验证 |
| FD-5 | 主控与被控界面 | [ ] | 阶段一（10.31）：连接页直连真实会话、被控设备码输入、真实诊断/历史、多显示器/全屏/适配 UI、鼠标/键盘→FFI 采集；10.33：T4.7 直连 TOFU 信任记录文件持久化已完成；10.34：平台纹理显示与输入联动已在 Linux 真实会话验证；10.35：设备码模式真实 FFI 会话与设置页信令服务器地址配置（仅内存、ws/wss 校验、默认 `ws://127.0.0.1:8080/ws`）已完成并在 Linux 真实端到端验证；10.36：T4.4 输入完善（CapsLock/NumLock/小键盘/F13–F24、Unicode 字符输入、相对指针模式、快捷键说明弹窗）已完成并在 Linux 真实端到端验证；10.37：T4.8/L11 文件传输面板（路径输入、FFI `send_file`、发送记录/状态/Toast）与 Linux 被控端 `--file-dir` 文件接收已完成并在 Linux 真实端到端验证；10.38：PC 主控端真实会话意外断开自动重连（最多 3 次、重连界面/成功与失败提示、遵循 `autoReconnect` 设置、手动断开取消，Windows 40 项测试与 Linux 真实端到端验证）已完成；10.39：T3.5/T4.4 剪贴板文本双向同步（FFI `send_clipboard`/`clipboard` 事件、主控端轮询/基线/去回声/工具栏开关、Linux 被控端 X11 `CLIPBOARD` 选区同步，Windows 41 项测试与 Linux 双 Xvfb + xclip 真实端到端验证）已完成；10.40：T4.4 文本输入面板（本地系统输入法组合后整段发送，ASCII US 布局/Shift、非 ASCII Unicode keysym、换行/制表符、4096 上限；Windows 42 项测试与 Linux 双 Xvfb + xev 真实端到端验证）已完成；10.41：T4.8/L11 文件传输进度显示、暂停/继续与取消保留断点续传（`FileCancel`、`FileTransferControl`/`send_file_controlled`、FFI `file_progress`/`cancel_file_transfer`/`pause_file_transfer`、Flutter 进度条/按钮与取消状态，Windows 43 项测试与 Linux 双 Xvfb 真实端到端验证）已完成；10.42：T4.8/L11 图形文件选择器（`NativeFilePicker`/`catclaw/file_dialog` 通道、Flutter「选择文件」按钮与路径回填、Linux runner GTK 文件对话框、Windows runner `GetOpenFileNameW` 对话框，Windows 44 项测试与 Linux 双 Xvfb 真实 GTK 对话框选择并发送验证）已完成；10.43：T4.8/L11 接收端磁盘空间预检（`mz-core::available_space` Unix `statvfs`/Windows `GetDiskFreeSpaceExW`、`FileReceiveConfig.min_free_bytes`、`file_reject{reason:"insufficient_space"}` 与发送端中文提示，Windows 45 项测试与 Linux 双 Xvfb 小 tmpfs 真实拒绝/正常发送验证）已完成；10.45：T4.8/L11 逐文件确认（终端形态被控端 `file_confirm` 默认跟随人工确认开关、`--file-confirm` 可单独启用，`prompt_file_confirmation` 校验后提示 y/N，拒绝回复 `FileReject{reason:"user_rejected"}` 且不创建分片，发送端中文提示；Windows 服务/Agent 禁止 `--file-confirm`；Windows `mz-lan` 27 项等回归与 Debian PTY 真实端到端拒绝/允许两场景验证）已完成；待被控端到主控端文件回传与 GUI 逐文件确认、Windows 平台纹理运行验证、远端画面内联输入法/多指手势、OS 全屏/真实显示器、`wss://` 信令真实联调与被控设置完善 |
| FD-6 | 构建与打包 | [ ] | Linux runner 已通过 CMake `mz_ffi_build` 自动构建并打包 `bundle/lib/libmz_ffi.so`（10.34 实测）；Windows runner 已配置 `mz_ffi_build.cmake` 自动构建/复制 `mz_ffi.dll`（未实跑）；待 Windows 安装包与 Linux 发布脚本、签名/校验与 CI 增加 Flutter 静态检查与构建 |

**对排期与任务的影响：**

- E4 的 T4.1–T4.7 改为 Flutter Desktop + Rust 方案；不再需要 WinUI 3 与 C# 工程，也不再维护 `apps/windows` 的 WinUI 实现。
- `apps/desktop` 是 PC 端唯一正式前端工程；`apps/windows` 仅保留历史占位说明。
- 现有 `crates/mz-linux` / `mz-lan` Rust 后端能力直接复用，后续以 FFI 暴露给 Flutter；`mz-linux-controller` 的 `--headless --save-frame` 继续用于 CI/无桌面验证。

### 10.5 执行记录：Android 输入辅助与体验项（2026-12-23）

用户要求按开发计划继续推进，本轮完成 W7–W8 中 Android 主控端可独立落地的部分，并在模拟器 + Windows 真机验证：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T5.3 触控（部分） | [x] 双指滚动，捏合缩放待做 | 全屏触摸统一手势：单击左键、双击左键双击、长按震动松手右键、长按震动滑动拖拽、双指上下滑动连续滚轮（实测 6 次 Wheel dy=-1，无额外点击）；`PointerEventType.Scroll` 支持外接鼠标滚轮 |
| T5.4 输入辅助 | [x] 虚拟键盘功能键/符号层；外接鼠标支持见 10.10 | 虚拟键盘新增 Fn 切换 F1–F12（实测 F1 keysym 0xffbe）、123 数字符号层、ABC 返回；支持 Shift 与 Ctrl/Alt/Del/Win/Tab/Esc 组合 |
| T5.5 体验项（部分） | [x] 画质档位 + 统计 HUD，剪贴板待做 | 左上角 HUD 显示 fps / kbps / RTT（`ping/pong` 应用层 RTT）；点 HUD 循环切换自动(1280/10fps/q65)、高清(1600/12fps/q78)、流畅(960/8fps/q50)，经 `config` 动态调整 Windows 被控端并实测帧宽变化 |
| T2.5 性能统计（部分） | [x] RTT/fps/码率，丢包/编码耗时尚无 HUD | Android 端基于帧字节数统计 kbps 与 fps；被控端回显 `pong` 并记录 `已应用主控端串流配置` |
| 协议/被控配套 | [x] | `mz-core::stream::ControlMessage` 新增 `Config` / `Ping` / `Pong` 与单测；`mz-win-core` 按会话动态调整 fps/max_width/quality，收 `Ping` 回 `Pong` |

下一步按计划：T5.5/T3.5 剪贴板文本同步 → T5.3 捏合缩放 → T5.6 切网重连/前后台 → LP-7 H.264 视频轨。

### 10.6 执行记录：剪贴板同步、捏合缩放与断线重连（2026-12-23）

按 10.5 的下一步继续完成 T3.5/T5.5 剪贴板、T5.3 捏合缩放与 T5.6 稳定性项，并在模拟器 + Windows 真机端到端验证：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T3.5/T5.5 剪贴板文本同步 | [x] | `mz-core::stream::ControlMessage` 新增 `Clipboard { text }`（单条上限 8000 字符、按字符边界截断）；`mz-win-core::clipboard` 用 `OpenClipboard` + `GetClipboardData`/`SetClipboardData(CF_UNICODETEXT)` 读写 Windows 剪贴板；host 会话每 600ms 轮询并在双向同步时去回声；Android `RemoteSession` 收发 `clipboard`，`AppState` 用 `ClipboardManager` 监听/写入并在 `startClipboardWatch` 基线化避免误发旧内容；「我的」新增剪贴板同步开关 |
| T5.3 捏合缩放 | [x] | 双指手势区分滚动/捏合：距离变化超过 touch slop 进入捏合，本地缩放 1×–4×（以双指焦点为中心，`zoomAt` 保持焦点下远端内容不动）；放大后双指拖动平移（`panBy`），缩回 1× 自动还原；`displayToRemote` 把显示坐标换算回远端坐标，点击/拖拽/右键缩放后仍准确；HUD 显示 `缩放 2.5×`；本地变换作用范围仅画面与模拟光标，坐标读数/状态点/HUD 不缩放 |
| T5.6 稳定性 | [x] | `RemoteSession` 增加心跳看门狗（5 秒无远端数据判定断开）与前后台暂停；`AppState` 已连接会话意外断开后保持会话页显示“连接中断，正在重连（n/3）…”并退避重连（1.5s/3s/4.5s，最多 3 次）；ConnectivityManager 断网提示/恢复立即重试；`AppRoot` 监听 ON_START/ON_STOP 切换剪贴板监听与心跳判定；重连成功后自动重新下发画质配置并恢复剪贴板同步 |
| 协议/单测 | [x] | `mz-core` 18 项、`mz-win-core` 8 项（含剪贴板跨进程读写与 `clipboard` 截断/回复、`ping` 回复）通过；Android `AppStateTest` 11 项通过（含缩放焦点保持/还原/平移边界/坐标映射） |

**端到端实测（2026-12-23 22:57–23:06，emulator-5554 ↔ Windows 10.0.0.110）：**

- 剪贴板 Windows → Android：`Set-Clipboard` 写入 `win-to-android-20261223`；host 日志 `INFO 已发送 Windows 剪贴板文本到主控端 chars=23`；Android 日志 `已应用电脑剪贴板到手机 chars=23`；debug 读回 `clipboard=win-to-android-20261223`（截图 `clipboard_win_to_android.png` 可见系统剪贴板浮层）。
- 剪贴板 Android → Windows：通过 debug 广播写入 `android-to-win-猫爪-123`；Android 日志 `已发送手机剪贴板到电脑 chars=21`；host 日志 `INFO 已应用主控端剪贴板文本到 Windows 剪贴板 chars=21`；Windows `Get-Clipboard` 读回一致；host 日志仅两条剪贴板记录，无回声循环；截图 `clipboard_android_to_win.png`。
- 捏合缩放：`event2` 注入双指从逻辑 x=1000/1400 展开到 700/1700（10 步）；截图 `pinch_zoom.png` 显示画面放大、HUD `缩放 2.5×`、toast `画面缩放 2.5×`；期间 host 日志无任何 Wheel/按键输入（未误触滚轮或点击）。
- 断线重连：杀掉 host 进程后 Android 日志 `连接中断（信令连接失败：Connection reset），准备第 1/3 次重连`；host 保持离线时依次出现 `第 2/3 次重连`（8 秒连接超时后）与 `第 3/3 次重连`；host 重启后 `信令 WebSocket 已打开 → session_started → DataChannel OPEN → 重连成功 Windows 工作站`，随后继续收帧（seq 递增），并再次完成剪贴板同步（chars=18）。重连等待期间截图 `reconnect_overlay.png` 显示居中重连覆盖层。
- 补充测试：`mz-core` 18 项、`mz-win-core` 8 项、Android 单测通过；`assembleDebug` 构建成功。

下一步：LP-7 视频管线（Windows 捕获 + H.264 + WebRTC video track 与 Android 解码渲染）、T5.4 外接鼠标侧键等输入辅助完善、T5.2/T5.7 TLS 直连与域名入口。

### 10.7 执行记录：LP-7 H.264 视频轨（2026-12-23）

继续按计划推进 LP-7，已打通「GDI 捕获 → Media Foundation H.264 编码 → WebRTC video track → Android MediaCodec/SurfaceViewRenderer 渲染」完整链路，同时保留 JPEG over DataChannel 作为回退：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T3.2/T2.2 H.264 编码与视频轨 | [x] | `mz-lan` 新增 `rtc`/`bytes` 依赖；`LanAnswerer::new_with_video` 注册默认编解码器与拦截器并添加 H.264 `TrackLocalStaticSample`（`42e01f` / packetization-mode=1），`VideoSampleSender::write_h264` 写入 Annex-B 样本；`HostRuntime::accept_session_with_options(timeout, true)` 按 offer 是否含 `m=video` 自动选择带视频轨或纯 DataChannel answerer |
| Windows 编码器 | [x] | `mz-win-core::h264` 使用 `windows` 0.62.2 绑定 Media Foundation：`MFTEnumEx` 选 H.264 Encoder MFT；`ICodecAPI` 设置 `AVLowLatencyMode=true`、`BPictureCount=0`、CBR + MeanBitRate/BufferSize、`MaxNumRefFrame=1`、GOP=2s、首帧 `ForceKeyFrame`；RGB→NV12（BT.601 limited range）、16 像素对齐裁剪、独立编码线程；CBR/低延迟配置下首帧立即出帧（默认配置会延迟 16 帧才输出首帧） |
| 被控端切换与回退 | [x] | `handle_session` 在视频模式下跳过 JPEG 与 `frame_ack` 背压，按帧间隔截屏→缩放→裁剪→编码→写入视频轨；`config` 变更时重建编码器（1280×592/10fps/2.6Mbps → 高清 1600×736/12fps/3.12Mbps）；编码器初始化失败或 offer 无视频时自动回退 JPEG |
| T2.2 Android 解码渲染 | [x] | Android offer 添加 recvonly 视频 transceiver；`PeerConnectionFactory` 注入 `DefaultVideoEncoderFactory`/`DefaultVideoDecoderFactory`（否则 offer 的 `m=video` 无编解码器）；解码工厂与 `SurfaceViewRenderer` 共享同一 `EglBase`（否则解码帧正常但渲染黑屏）；`onTrack` 接收 `VideoTrack`，`RemoteVideoSurface` 渲染，`onFirstFrameRendered` 后隐藏 JPEG 回退层；`getStats()` 读取 `inbound-rtp` 视频统计更新 HUD fps/kbps，HUD 显示「H.264 视频」 |
| LP-7 待办 | [ ] | T3.1 `Windows.Graphics.Capture`（当前仍 GDI）；硬件编码 MFT 优先/软编回退选择；响应 RTCP PLI/FIR 按需关键帧；码率自适应；Linux 端复用同一视频轨接口（LX-9） |

**端到端实测（2026-12-23 23:49–23:54，emulator-5554 ↔ Windows 10.0.0.110）：**

- 协商与首帧：host 日志 `offer 含视频媒体段，启用 H.264 视频发送轨`、`H.264 视频轨已就绪 width=1280 height=592 fps=10 bitrate=2600000 ssrc=... payload_type=104`、`已发送首帧 H.264 视频（含 SPS/PPS/IDR）bytes=81775`；Android 日志 `WebRTC 视频解码器: ... H264 ...`、`收到远端 H.264 视频轨`、`H.264 视频首帧已渲染`；截图 HUD 显示 `8 fps · 1212 kbps · 3 ms · H.264 视频`，Windows 桌面完整显示。
- 编码器细节：未设置 CBR/LowLatency 时 MFT 默认缓冲 16 帧才输出首帧；设置后首帧延迟变为 0（第 0 帧立即输出 IDR）。`mz-win-core` 新增 3 个单测（NV12 布局/范围、16 像素裁剪、Annex-B SPS/PPS/IDR）全部通过。
- 画质切换：点击 HUD 切到高清，host 日志 `已应用主控端串流配置 fps=12 max_width=1600 quality=78` → `已按新串流配置重建 H.264 编码器 width=1600 height=736 fps=12 bitrate=3120000`；Android 继续解码，HUD `11 fps · 1578 kbps`，截图确认高清画面。
- 输入与剪贴板：H.264 模式下点击屏幕，host 收到 `MouseMove(0.5,0.5)` + `MouseButton{1,down/up}`；剪贴板 Windows→Android `已应用电脑剪贴板到手机 chars=14`、Android→Windows `已发送手机剪贴板到电脑 chars=19` 且 Windows 读回一致。
- 断线重连：杀 host 后第 1/3、2/3 次重连；重启 host 后 Android 日志 `收到远端 H.264 视频轨` → `重连成功 Windows 工作站` → `H.264 视频首帧已渲染`，后续统计 ~11–12 fps 持续增长，截图确认重连后视频恢复正常。
- 单测：`mz-core` 18 项、`mz-win-core` 11 项通过；Android `assembleDebug` 与 `testDebugUnitTest` 通过。
- 截图：
  android-controls-windows-h264.png              H.264 视频轨真实画面 + HUD（fps/kbps/RTT/H.264 视频）
  android-controls-windows-h264-hd.png           高清档位（1600×736 / 12fps）H.264 画面
  android-controls-windows-h264-reconnected.png  断线重连后 H.264 视频恢复

下一步：T3.1 WGC 捕获替代 GDI、硬件编码 MFT 优先与按需关键帧、T5.4 外接鼠标侧键、T5.2/T5.7 TLS 直连与域名入口。

### 10.8 执行记录：T3.1 Windows.Graphics.Capture 捕获（2026-12-24）

按 10.7 的下一步完成 T3.1，将 Windows 被控端默认捕获后端从 GDI 切换为 `Windows.Graphics.Capture`（WGC + D3D11），保留 GDI 自动回退，并在模拟器 + Windows 真机端到端验证 H.264 视频链路仍正常：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T3.1 WGC 捕获 | [x] | `mz-win-core::capture` 新增 WGC 后端：D3D11 设备（硬件优先、失败回退 WARP）→ `CreateDirect3D11DeviceFromDXGIDevice` → `IGraphicsCaptureItemInterop::CreateForMonitor` 捕获主显示器 → `Direct3D11CaptureFramePool::CreateFreeThreaded`（`B8G8R8A8UIntNormalized`，2 缓冲，开启光标捕获）→ `FrameArrived` 回调保存最新帧（替换时关闭旧帧）→ `IDirect3DDxgiInterfaceAccess` 取 `ID3D11Texture2D` → `CopyResource` 到 STAGING 纹理 → `Map(READ)` 逐行 BGRA→RGB24；桌面静止无新帧时复用最近一帧 |
| 回退与线程模型 | [x] | `WindowsScreen::new` 优先 WGC，任一初始化步骤失败（无交互式桌面/驱动不可用等）自动回退原 GDI BitBlt 实现并打日志；新增 `WindowsScreen::backend()` 与 host 启动日志 `capture="wgc"`；所有 WinRT/D3D11 对象放入独立 `mz-win-wgc` 线程创建/释放（`CoInitializeEx` MTA + `CoUninitialize`），捕获请求经同步通道串行处理 |
| 退出崩溃修复 | [x] | Windows 11 26100 上，WGC 对象全部释放后 `GraphicsCapture.dll` 被卸载，而捕获会话遗留的系统线程/回调仍会执行该模块代码，导致测试/进程退出阶段 `0xc0000005`（事件日志 `GraphicsCapture.dll_unloaded`）；初始化成功后调用一次 `LoadLibraryW("GraphicsCapture.dll")` 使其常驻进程至退出，修复退出崩溃 |
| 依赖与文档 | [x] | `mz-win-core` 的 `windows 0.62.2` 新增 `Foundation`、`Graphics_Capture`、`Graphics_DirectX(_Direct3D11)`、`Win32_Graphics_Direct3D(11)`、`Win32_Graphics_Dxgi(_Common)`、`Win32_Graphics_Gdi`、`Win32_System_LibraryLoader`、`Win32_System_WinRT_Direct3D11`、`Win32_System_WinRT_Graphics_Capture` 特性；更新 lib/main 文档说明（仍仅使用 MIT/Apache/BSD 许可依赖） |
| 单测 | [x] | `mz-win-core` 新增捕获测试至 3 项：优先后端捕获（断言 `backend()=="wgc"`、帧尺寸 2300×1080、采样颜色 ≥8 种非空帧）、抓帧 + JPEG 编码、GDI 回退后端仍可抓帧；`cargo test -p mz-core -p mz-win-core --release` 结果 `mz-core` 18 项、`mz-win-core` 13 项全部通过 |

**端到端实测（2026-12-24 00:10–00:12，emulator-5554 ↔ Windows 10.0.0.110 / Windows 11 26100）：**

- 启动与后端：host 日志 `屏幕捕获后端: Windows.Graphics.Capture width=2300 height=1080`、`Windows 被控端就绪 ... screen="2300x1080" capture="wgc"`；Android 日志 `远端屏幕尺寸: 2300x1080`、`H.264 视频首帧已渲染`；会话截图 HUD `Windows 工作站 · 2300×1080 · 9 fps · 1160 kbps · 1 ms · H.264 视频`，Windows 桌面完整显示。
- 输入：点击屏幕 → host 日志 `已应用远端输入事件 event=MouseMove { x: 0.52173912525177, y: 0.5 }`、`MouseButton { button: 1, down: true/false }`。
- 画质切换：点击 HUD 切高清 → `已应用主控端串流配置 fps=12 max_width=1600 quality=78`、`已按新串流配置重建 H.264 编码器 width=1600 height=736 fps=12 bitrate=3120000`，HUD 约 `12 fps · 1550 kbps`；继续点击循环到流畅（`fps=8 max_width=960 quality=50`，重建 960×448/8fps/2.0Mbps）再回自动（`fps=10 max_width=1280 quality=65`，重建 1280×592/10fps/2.6Mbps）。
- 会话切换：返回键优雅断开 → host `DataChannel 已关闭，会话结束` → `会话结束，等待下一个主控端连接`；再次点击连接 → 新会话 `H.264 视频轨已就绪 width=1280 height=592 fps=10 bitrate=2600000` → `已发送首帧 H.264 视频（含 SPS/PPS/IDR）width=1280 height=592 bytes=81042`，Android `H.264 视频首帧已渲染`，画面恢复；剪贴板 `Set-Clipboard wgc-20261224` → host `已发送 Windows 剪贴板文本到主控端 chars=12`、Android `已应用电脑剪贴板到手机 chars=12`。
- 截图：
  android-controls-windows-wgc.png              WGC 捕获 + H.264 自动档位真实画面与 HUD
  android-controls-windows-wgc-hd.png           WGC + 高清档位（1600×736 / 12 fps）
  android-controls-windows-wgc-reconnected.png  断开后重连恢复 WGC + H.264 视频

下一步：硬件编码 MFT 优先 + 软件回退选择、响应 RTCP PLI/FIR 按需关键帧、T5.4 外接鼠标侧键、T5.2/T5.7 TLS 直连与域名入口、LX-9 Linux H.264 视频轨。

### 10.9 执行记录：硬件 H.264 MFT 优先/软编回退与 RTCP PLI/FIR 按需关键帧（2026-12-24）

按 10.8 的下一步继续补齐 LP-7 的编码器选择与反馈链路：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T3.2 硬件 MFT 优先/软件回退 | [x] | `mz-win-core::h264` 将 MFT 枚举改为两轮候选：硬件轮优先（`MFT_ENUM_FLAG_HARDWARE \| MFT_ENUM_FLAG_ASYNCMFT \| MFT_ENUM_FLAG_SORTANDFILTER`），激活后读取 `MF_TRANSFORM_ASYNC`，对异步 MFT 设置 `MF_TRANSFORM_ASYNC_UNLOCK=1` 解锁后按同步方式驱动；候选激活/解锁/设置输入输出类型任一步失败记录 warn 并继续尝试下一个；硬件轮无可用候选时回退软件轮（`MFT_ENUM_FLAG_SYNCMFT \| MFT_ENUM_FLAG_LOCALMFT \| MFT_ENUM_FLAG_SORTANDFILTER`）；日志输出所选编码器 friendly name、pass、vendor、async 标志 |
| 关键帧按需输出 | [x] | `H264Encoder` 新增 `request_key_frame()`（AtomicBool，首帧默认置位）；编码线程在 `encode` 前检查标志并调用 `ICodecAPI::SetValue(CODECAPI_AVEncVideoForceKeyFrame, 1)`，使下一帧立即输出 IDR（日志 `已强制下一帧输出 IDR 关键帧`） |
| RTCP PLI/FIR 检测与联动 | [x] | `mz-lan::webrtc_lan` 新增 `KeyframeRequestObserver` 拦截器（`Slot::from(12_500)`，位于 RTCP 报告与 JitterBuffer 之间）：入站 RTCP 检测到 `PictureLossIndication`/`FullIntraRequest` 时置位标志并原样透传；`VideoSampleSender::take_keyframe_request()` 读取并清零；H.264 视频轨 codec 显式声明 `nack` / `nack pli` rtcp-feedback；`mz-win-core::host` 在视频帧 tick 检查标志并调用 `encoder.request_key_frame()` |
| 单测/集成测试 | [x] | `mz-win-core` 新增 `h264::tests::request_key_frame_forces_idr`（首帧 IDR → 连续帧出现非 IDR → 请求关键帧后下一帧 IDR）；`mz-lan` 新增 `keyframe_observer_detects_pli_and_fir` 单测与 `answerer_receives_remote_pli_keyframe_request` 真实 WebRTC 会话集成测试（测试客户端添加 recvonly 视频 transceiver → 收到远端轨道 → `TrackRemote::write_rtcp` 发送 PLI → answerer 的 `take_keyframe_request()` 置位）；`mz-core` 18 项、`mz-win-core` 14 项、`mz-lan` 2 项单测 + 2 项 lan_flow 集成测试全部通过 |

**实测（2026-12-24 00:19，emulator-5554 ↔ Windows 11 26100 / 10.0.0.110）：**

- 编码器选择与回退：host 日志 `枚举 Media Foundation H.264 编码器 MFT pass="hardware" count=1` → 硬件候选 `Intel® Quick Sync Video H.264 Encoder MFT` 在当前虚拟机内 `激活 H.264 编码器 MFT 失败: 无效指针 (0x80004003)` → `候选 H.264 编码器 MFT 初始化失败，尝试下一个` → `枚举 ... pass="software" count=1` → `Media Foundation H.264 编码器已初始化 encoder="H264 Encoder MFT" pass="software" vendor="-" async_mft=false width=1280 height=592 fps=10 bitrate=2600000`；回退后正常出流。
- 首帧强制关键帧与视频链路：host 日志 `已强制下一帧输出 IDR 关键帧` → `已发送首帧 H.264 视频（含 SPS/PPS/IDR）width=1280 height=592 bytes=84934`；Android `H.264 视频首帧已渲染`；会话截图 HUD `Windows 工作站 · 2300×1080 · 9 fps · 1401 kbps · 2 ms · H.264 视频`，H.264 画面、输入与剪贴板链路正常。
- 说明：Android libwebrtc 因首帧即为 IDR 未主动发送 PLI（host 日志无 PLI 记录）；PLI/FIR → 强制 IDR 链路通过上述 mz-lan 真实 WebRTC 集成测试与 H264 单测验证。

下一步：码率自适应（基于 RR/TWCC 或发送队列）、T5.4 外接鼠标侧键、T5.2/T5.7 TLS 直连与域名入口、LX-9 Linux H.264 视频轨。

### 10.10 执行记录：T5.4 Android 外接鼠标支持（2026-12-24）

按 10.9 的下一步完成 Android 主控端外接鼠标支持，并扩展协议与 Windows/Linux 被控输入映射：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T5.4 Android 外接鼠标 | [x] | `SessionScreen` 新增鼠标指针循环：悬停移动远端光标（约 100Hz 限频，按住拖动实时移动），依据 `PointerButtons` 检测左/右/中/后退/前进按键并在按下/抬起边沿发送 `MouseMove` + `MouseButton`；触摸手势识别对 `PointerType.Mouse` 直接跳过，避免鼠标点击被误判为长按右键/拖拽；`MainActivity.dispatchGenericMotionEvent` 将 `ACTION_SCROLL` 的 `AXIS_VSCROLL/AXIS_HSCROLL` 经 `RemoteScrollBridge` 转发到 `AppState.handleSystemScroll`（当前环境 Compose `PointerEventType.Scroll` 未送达 `pointerInput`，以此保证外接鼠标滚轮与触控板滚动可用） |
| 协议与双端被控映射 | [x] | `InputEvent::MouseButton` 协议扩展为 1 左键/2 中键/3 右键/4 后退/5 前进；`mz-win-core::input` 抽出 `mouse_button_flags` 将 4/5 映射为 `MOUSEEVENTF_XDOWN/XUP` + `XBUTTON1/2`；`mz-linux::x11` 将 4/5 映射为 X11 按钮 8/9；`docs/protocol.md` 同步更新 |
| 单测 | [x] | `mz-win-core` 新增 `input::tests::maps_mouse_buttons_including_side_buttons`（`mz-win-core` 15 项通过）；Android `AppStateTest` 新增 `handleSystemScroll_ignoredOutsideSession`（12 项通过），`assembleDebug` 成功 |

**端到端实测（2026-12-24 00:59–01:00，emulator-5554 ↔ Windows host）：**

- 测试方法：在模拟器内用 uinput 创建虚拟鼠标设备（`/dev/input/event13`，支持 BTN_LEFT/RIGHT/MIDDLE/SIDE/EXTRA 与 REL_X/Y/WHEEL/HWHEEL），经 `sendevent` 注入内核级鼠标事件，验证 Android InputReader → Compose → DataChannel → Windows SendInput 全链路。
- 悬停移动：注入 REL_X +40 → host `MouseMove { x: 0.5278, y: 0.5 }`，且不再触发触摸手势。
- 左键拖拽：BTN_LEFT 按下 + REL 移动 (+60,-30) + 松开 → host 依次 `MouseButton { button: 1, down: true }` → `MouseMove { x: 0.5694, y: 0.4722 }` → `MouseButton { button: 1, down: false }`。
- 右键/中键：BTN_RIGHT → `MouseButton { button: 3 }` down/up；BTN_MIDDLE → `MouseButton { button: 2 }` down/up。
- 滚轮：REL_WHEEL ±2 → host `Wheel { dx: 0.0, dy: 2.0/-2.0 }`；REL_HWHEEL ±2 → host `Wheel { dx: 2.0/-2.0, dy: 0.0 }`。
- 触摸回归：`adb shell input tap 1200 540` 仍走触摸单击路径 → host `MouseMove { x: 0.5, y: 0.5 }` + `MouseButton { button: 1, down/up }`。
- 平台限制：Android 14 将鼠标后退侧键（BTN_SIDE）用于系统返回（触发会话页 BackHandler 断开远程会话），前进侧键（BTN_EXTRA）被 InputDispatcher 丢弃；协议与 Windows/Linux 端已支持 4/5 按键，待后续在支持侧键上报的设备/主控端启用。
- 故障排查：实测中途 Windows RDP 会话断开会使 WGC `CreateForMonitor` 与 GDI BitBlt 同时失败；通过 `tscon 1 /dest:console` 将用户会话接到控制台恢复交互桌面后，WGC 捕获与测试恢复正常（服务化时需补会话保活/重连说明）。
- 截图：
  android-controls-windows-mouse.png  外接鼠标悬停测试后的会话画面与 HUD（1024×768 · 10 fps）

下一步：LP-4/T1.7/T1.8 直连网关 TLS/证书与 Android T5.7 域名直连入口、码率自适应、LX-9 Linux H.264 视频轨、P2 项（多显示器/服务化/音频/文件传输）。

### 10.11 执行记录：T1.7/T1.8/LP-4 主机侧直连 WSS 网关（TLS + 证书指纹固定）（2026-12-24）

按 10.10 的下一步完成直连网关主机侧与主控端 CLI 的 TLS/证书能力；Android 域名直连入口与首次指纹确认 UI（T5.7）留待下一轮：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T1.7 直连 WSS 网关 | [x] | `mz-lan::gateway::start_lan_gateway_tls` 在 `axum::serve` 上包装自实现 `TlsListener`（握手放独立任务、不阻塞 accept），复用同一套信令 `AppState`/协议；`HostRuntime::start_direct` / `HostHandle::start_direct` 启动 WSS 网关并通过回环 `wss://127.0.0.1:<port>/ws` 以固定指纹自注册；`mz-host --direct [--direct-bind]`、`mz-lan-host --direct [--direct-bind]` 均支持，默认 `0.0.0.0:8443` |
| T1.8 证书与 TOFU | [x] | 新增 `mz-lan::tls`：`DirectTlsIdentity::load_or_generate` 用 `rcgen` 生成自签名 ECDSA 证书，持久化 `direct-cert.pem`/`direct-key.pem`（Unix 私钥 0600），SAN 含 localhost/127.0.0.1/本机局域网 IP/主机名及 `--tls-san` 额外域名；打印 `证书指纹 (SHA-256)`（64 位小写 hex）；主控端 `ControllerConfig.tls_fingerprint` + `SignalClient::connect_pinned` 实现只信任指定指纹的 `ServerCertVerifier`（完整校验 TLS 1.2/1.3 握手签名并比对叶证书 DER SHA-256），指纹不匹配直接握手失败；`SignalClient` 同时支持 `ws://` 与 `wss://`（DNS 多地址依次尝试、IPv4/IPv6/SAN 域名） |
| T3.12 直连模式集成 | [x]（主机侧） | `mz-win-core::host` 在直连模式启动前自动尝试添加 Windows 防火墙入站规则（`CatClawRemote Direct WSS <port>`，`netsh advfirewall`，幂等；无管理员权限时 warning + 手动命令）；`HostInfo` 新增 `tls_fingerprint`/`direct_ws_url`；`mz-host` 启动打印直连 WSS 地址、证书指纹与防火墙提示；`mz-host --direct` 首次启动生成证书目录，重启复用同一证书；支持 `--tls-cert-dir`/`--tls-san` |
| 依赖与许可 | [x] | `mz-lan` 新增直接依赖 `rustls 0.23.49`（ring provider，不引入 aws-lc）、`tokio-rustls 0.26.6`、`rustls-pemfile 2.2.0`、`rcgen 0.14.12`、`sha2 0.11`；均为 MIT/Apache-2.0/ISC 许可，已登记 `THIRD_PARTY_LICENSES.md` |
| 单测/集成测试 | [x] | `mz-lan` 单测新增 `signal_client::tests::parses_ws_and_wss_urls`、`tls::tests::identity_is_persisted_and_fingerprint_is_stable`、`tls::tests::pinned_client_config_accepts_colon_separated_fingerprint`（lib 共 5 项通过）；`tests/lan_flow.rs` 新增 `direct_wss_gateway_registers_with_pinned_certificate`（错误指纹拒绝 → 正确指纹完成 DataChannel ping/pong → 证书目录重载指纹不变，集成 3 项通过）；`mz-lan` CLI 参数扩展 `--tls-fingerprint` 等 |

**端到端实测（2026-12-24 01:11–01:16，Windows 10.0.0.110 ↔ Debian 10.0.0.108）：**

- 主机启动（`mz-host --direct --device-id MZ-DIRECT-1 --password 123456 --tls-cert-dir ... --tls-san desktop.example.test`）：
  - `INFO 已添加 Windows 防火墙直连入站规则（TCP） port=8443 rule="CatClawRemote Direct WSS 8443"`
  - `INFO 直连 WSS 网关已启动 url=wss://10.0.0.110:8443/ws fingerprint=fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229`
  - `DEBUG 信令 TCP/TLS 已连接... addr=127.0.0.1:8443 tls=true` → `INFO 主机已注册到局域网网关`
  - 证书目录生成 `direct-cert.pem`（700 B）/`direct-key.pem`（312 B）；停止后以同目录重启，打印指纹仍为 `fcdaca0a...`（持久化一致）。
- 错误指纹拒绝：`mz-lan-connect --url wss://127.0.0.1:8443/ws --tls-fingerprint 0000...` 退出码 1，报错 `TLS 握手或证书指纹校验失败 ... 证书指纹不匹配: 期望 0000...，实际 fcdaca0a...`。
- 正确指纹直连会话（PoC 主机 `mz-lan-host --direct-bind 0.0.0.0:8444`，证书目录 `direct-tls-poc`，指纹 `165bd81eb90f7bcb34f0ccbd83aea3fa17f0dfd329dd35c7b8aa097452906421`）：
  - `mz-lan-connect --url wss://127.0.0.1:8444/ws --tls-fingerprint 165bd81e... --device-id MZ-DIRECT-POC --password 123456` 输出 `局域网连接成功: session=c77c0a33-a115-401f-b8c3-52e3baefe33d peer=猫爪局域网主机 DataChannel=OK`，退出码 0；主机日志 `被控端 DataChannel 已打开`；同目录重启后指纹仍为 `165bd81e...`。
- 跨主机局域网可达性：从 Debian（10.0.0.108）用 Python `ssl` 连接 `10.0.0.110:8443`（SNI `desktop.example.test`）成功：`protocol: TLSv1.3`、`sha256: fcdaca0a...` 与主机打印指纹一致（防火墙规则生效）。
- 说明：`mz-host --direct` 与 `mz-lan-connect` 之间已完成 TLS/信令/WebRTC/DataChannel 连接（host 日志 `主控端已连接` → `被控端 DataChannel 已打开` → `已发送首帧 Windows 屏幕画面`）；完整 `mz-host` 使用 JSON `ControlMessage::Ping`，而 PoC CLI 发送纯文本 `ping:<nonce>`，因此 CLI ping/pong 超时属控制协议差异，非 TLS 问题；Android T5.7 接入后使用完整 JSON 控制协议。

下一步：Android T5.7 域名直连入口（`wss://` 输入、A/AAAA 解析展示、首次证书指纹确认与 TOFU 持久化、OkHttp 自定义 TrustManager/HostnameVerifier），随后码率自适应、LX-9 Linux H.264 视频轨与 P2 项。

### 10.12 执行记录：T5.7 Android 域名直连入口（WSS + 证书指纹确认 + TOFU）（2026-12-24）

按 10.11 的下一步完成 Android 主控端域名直连入口，并与 Windows `mz-host --direct` 端到端实测通过：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| T5.7 域名输入与 A/AAAA 解析 | [x] | 新增 `net/DirectTls.kt`：`DirectEndpoint.parse` 解析 `ws://`/`wss://`（域名、IPv4、带方括号 IPv6、缺省端口/路径），`resolveDirectHost` 通过可注入的 OkHttp `Dns`（默认 `Dns.SYSTEM`）解析并分离 A/AAAA；首页支持 `wss://域名:8443/ws` 输入并在解析后显示「解析结果 · A … · AAAA …」，`AppState` 支持注入自定义 `Dns` |
| T5.7 证书指纹探测与首次确认 | [x] | `DirectTls.probe` 在后台线程逐地址建立只读 TLS 探测（带 SNI、不发送凭据）捕获叶证书并计算 SHA-256；`DirectTls.evaluateTofu` 给出 FirstSeen/Trusted/Mismatch；首次连接弹出 `DirectCertSheet`，展示主机、信令 URL、A/AAAA 解析结果与分组指纹（每行 8 字节），用户核对后点「信任并连接」，取消则停留首页 |
| T5.7 TOFU 持久化与固定校验 | [x] | `SharedPreferencesTofuStore` 按 `host:port` 持久化指纹（应用重启后仍生效）；`RemoteSession.connect` 接收指纹与 `Dns`，`DirectTls.pinnedClient` 使用自定义 `PinnedTrustManager`（仅信任叶证书 SHA-256 == 固定指纹）与 `HostnameVerifier`（身份由 TOFU 指纹保证）的 OkHttpClient 连接 WSS；后续连接与自动重连复用已存指纹、不再弹窗；指纹变化时探测阶段弹出 `Mismatch` 拒绝弹层（展示期望/实际指纹，仅允许明确「清除信任记录」后重新确认），重连阶段由 PinnedTrustManager 抛出 `证书指纹不匹配` 拒绝握手 |
| 交互与错误提示 | [x] | `HomeScreen` 点击连接时清除输入框焦点（隐藏键盘/光标句柄），连接按钮在探测期间显示「正在解析并探测证书…」；`DirectTls.describeError` 将 DNS/超时/连接/TLS 错误转为中文提示；`RemoteSession` 失败时保留证书指纹不匹配详情 |
| 单测 | [x] | 新增 `DirectTlsTest` 9 项：URL 解析（域名/端口/路径/IPv6 字面量/非法输入）、指纹规范化与分组、TOFU 三态决策、可替换 Dns 分离 A/AAAA、IP 字面量跳过 DNS、错误描述；Android `testDebugUnitTest` 共 21 项通过，`assembleDebug` 成功（APK 62.6 MB） |

**端到端实测（2026-12-24 01:34–01:36，emulator-5554 ↔ Windows 10.0.0.110）：**

- 环境：`mz-host --direct --device-id MZ-DIRECT-1 --password 123456 --tls-cert-dir ...\direct-tls-test --tls-san desktop.example.test`，证书指纹 `fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229`；模拟器为 userdebug，临时将 `10.0.0.110 desktop.example.test` 写入 `/etc/hosts`（SELinux 标为 `system_file` 后 netd 可读取）以验证域名 A/AAAA 路径。
- 首次连接（清空应用数据）：输入 `wss://desktop.example.test:8443/ws` → 日志 `直连解析 desktop.example.test:8443: A=[10.0.0.110] AAAA=[]`、`TLS 探测完成 ... sha256=fcdaca0a...`、`首次连接，等待用户确认证书指纹`；确认弹层显示主机、信令、解析 A/AAAA 与分组指纹，与主机终端打印指纹逐位一致。
- 信任并连接：`已信任并保存证书指纹: desktop.example.test:8443 -> fcdaca0a...` → `连接信令网关: wss://desktop.example.test:8443/ws（固定证书指纹）` → `信令 WebSocket 已打开` → `session_started` → `DataChannel 状态变化: OPEN` → `远端屏幕尺寸: 1024x768` → `H.264 视频首帧已渲染`；截图 HUD「Windows 工作站 · 1024×768 · 9–10 fps · ~1 Mbps · 2 ms · H.264 视频」；点击屏幕中心 host 日志 `已应用远端输入事件 MouseMove { x: 0.5, y: 0.5 }` + `MouseButton { button: 1, down: true/false }`。
- 二次连接：断开回到首页后显示「解析结果 · A 10.0.0.110 · AAAA 无」；再次点击连接日志 `证书指纹已信任（TOFU 命中）`，不弹确认直接进入 H.264 会话。
- 指纹变化拒绝（重连路径）：保持会话时将主机切换为新证书目录（指纹 `47f9cc0922972db190d5ad9c4ba606547d13457ee67481549d57dc0c23e5c2e0`），Android 自动重连 3 次均被 PinnedTrustManager 拒绝：`SSLHandshakeException: 证书指纹不匹配: 期望 fcdaca0a...，实际 47f9cc09...`，3 次后返回首页提示重连失败；host 日志记录 3 次 `直连 WSS 客户端 TLS 握手失败 ... CertificateUnknown`，未建立会话。
- 指纹变化拒绝（首次连接/应用重启路径）：强杀并重启应用后 TOFU 记录仍生效；对新证书点击连接，探测后直接弹出「证书指纹已变化，已拒绝连接」弹层（已保存期望 `fcdaca0a...`，当前实际 `47f9cc09...`），日志 `证书指纹变化，拒绝连接`，未打开 WebSocket/会话；点击「清除信任记录」日志 `已清除证书信任记录: desktop.example.test:8443`。
- 截图：
  android-direct-tls-confirm.png      首次连接确认主机证书指纹（域名、A/AAAA 解析、分组 SHA-256 指纹）
  android-direct-wss-session.png      信任后 WSS 直连会话（H.264 实时画面与 HUD）
  android-direct-tls-mismatch.png     主机证书指纹变化被拒绝（期望/实际指纹对比与清除信任记录）

下一步：码率自适应（基于 RR/TWCC 或发送队列）、LX-9 Linux H.264 视频轨、T3.4 多显示器/服务化/音频/文件传输等 P2 项；直连方向后续补 ACME、DDNS、`fingerprint_sig` 真实签名与 Happy Eyeballs 双栈竞争。

### 10.13 执行记录：LP-7 视频码率自适应（TWCC/GCC + RR/发送队列回退 + Media Foundation 动态码率）（2026-12-24）

按 10.12 的下一步完成 Windows 被控端 H.264 码率自适应：优先跟随主控端 libwebrtc 的 RTCP TWCC 反馈（GCC 带宽估计），GCC 缺失/过期时回退到 RR 丢包与发送阻塞，在线更新 Media Foundation 编码器目标码率（不重建编码器）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| TWCC/GCC 发送端拥塞控制 | [x] | `mz-lan::webrtc_lan` 视频 answerer 在默认拦截器链（NACK/TWCC 接收/RTCP 报告）基础上安装 `Gcc` + `CongestionControlInterceptor` + `TwccSenderInterceptor` + `PacerInterceptor`（初始码率由 `LanAnswerer::new_with_video_bitrate` / `HostRuntime::accept_session_with_video_bitrate` 传入，GCC 范围 300 kbps–6 Mbps，pacer 半秒码率突发以容纳关键帧）；H.264 轨道新增 `transport-cc` 反馈协商；`KeyframeRequestObserver` 扩展为同时读取 `TargetBitrateChanged`、`TransportLayerCc` 与 `ReceiverReport`，通过 `VideoSampleSender::bandwidth_stats()` 暴露 `BandwidthStats { target_bps, estimate_updates, twcc_feedback_packets, rr_fraction_lost, rr_reports }` |
| 动态码率编码器 | [x] | `mz-win-core::h264` 新增 `H264Encoder::set_bitrate` / `bitrate()` 与 `MIN_BITRATE_BPS=200000`/`MAX_BITRATE_BPS=8000000`；编码线程在下一帧前通过 `ICodecAPI::SetValue(CODECAPI_AVEncCommonMeanBitRate/BufferSize)` 在线更新 CBR 码率并记录 `H.264 编码器目标码率已动态更新`；单测新增 `set_bitrate_updates_target_and_keeps_encoding` |
| 自适应策略与主机会话接入 | [x] | 新增 `mz-win-core::bitrate::AdaptiveBitrate`：优先使用 3 秒内新鲜的 GCC 估计并限制在当前画质档位目标码率（base）与 300 kbps 下限之间，500ms 节流且忽略 <5% 抖动；GCC 过期时按 RR 丢包（>8% 降 20%、>20% 降 30%，<2% 视为健康）与单帧写入阻塞（>max(2×帧间隔,150ms) 降 15%）回退；降码率后 2 秒冷却再逐步恢复（约 10%/次）到 base。`mz-win-core::host` 每帧读取 `bandwidth_stats()` 并调用 `encoder.set_bitrate`，画质档位切换重建编码器时重置控制器并保留最新 GCC/RR 状态 |
| 单测 | [x] | `mz-lan` 单测 7 项通过（新增 `feedback_observer_tracks_bandwidth_estimate_twcc_and_receiver_report`、`answerer_estimates_bandwidth_from_twcc_feedback`：真实 WebRTC 会话中 answerer 收到主控端 TWCC 反馈并产生 `target_bps=1015511`、`twcc_feedback_packets=1` 估计更新）；`mz-lan` 集成测试 3 项通过；`mz-win-core` 21 项通过（新增 `h264::set_bitrate_updates_target_and_keeps_encoding` 与 5 项 `bitrate` 策略测试）；`cargo clippy -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过 |

**端到端实测（2026-12-24 01:49–01:52，emulator-5554 ↔ Windows 10.0.0.110，明文 LAN `ws://0.0.0.0:8080/ws`，MZ-ABR-1）：**

- 会话建立：`offer 含视频媒体段，启用 H.264 视频发送轨 initial_bitrate=2600000` → `H.264 视频轨已就绪 width=1024 height=768 fps=10 bitrate=2600000 payload_type=104` → 首帧 47794 B；约 0.4s 后日志 `收到 TWCC/GCC 带宽估计，启用 H.264 码率自适应 target_bps=2640329 twcc_feedback_packets=2`，Android 侧 `H.264 视频首帧已渲染`。
- 注入 15% 下行 UDP 丢包（模拟器临时 root + `iptables -I INPUT 1 -s 10.0.0.110 -p udp -m statistic --mode random --probability 0.15 -j DROP`；模拟器 `network speed` 对 WebRTC UDP 未见效，故用 iptables 构造真实丢包）：
  - Android RTCP RR 上报丢包率升高：`fraction_lost` 12/77/32/…/53（对应 4.7%–24.6%），TWCC/GCC 估计连续下降：目标码率 2.6 Mbps → 1.09 Mbps → 980 kbps → 912 kbps → 733 kbps → 641 kbps → 570 kbps → 440 kbps → 356 kbps → 300 kbps（下限）。
  - host 每次调整日志 `码率自适应调整 H.264 目标码率 previous_bitrate=... bitrate=... reason="gcc" base_bitrate=2600000 gcc_target=... gcc_updates=...`，随后 `H.264 编码器目标码率已动态更新 previous_bitrate=... bitrate=...`（Media Foundation 软件 MFT 动态 `MeanBitRate` 成功，无重建编码器/无连接中断）。
  - 截图 HUD：`Windows 工作站 · 1024×768 · 0 fps · 258 kbps · 2 ms · H.264 视频`（高丢包下短暂卡顿，码率降至目标附近）。
- 移除丢包规则后恢复（同会话、同一编码器）：GCC 估计与编码器目标逐级回升：565 kbps → 654 kbps → 721 kbps → 835 kbps → 921 kbps → 1.06 Mbps → 1.17 Mbps → 1.36 Mbps → 1.50 Mbps → 1.73 Mbps → 1.91 Mbps → 2.21 Mbps → 2.44 Mbps → 2.60 Mbps（封顶当前画质档位 base）；恢复后 HUD `9 fps · 726 kbps · 2 ms`（桌面静态内容实际码率低于目标上限）。
- 截图：
  android-adaptive-bitrate-low.png        15% 丢包下码率降至下限附近（HUD 258 kbps）
  android-adaptive-bitrate-recovered.png  移除丢包后码率/画面恢复（HUD 9 fps · 726 kbps）

下一步：LX-9 Linux H.264 视频轨（复用 `mz-lan` GCC/TWCC 视频发送接口与 `AdaptiveBitrate`）、T3.4 多显示器/服务化/音频/文件传输等 P2 项；直连方向 ACME、DDNS、`fingerprint_sig` 真实签名与 Happy Eyeballs 双栈竞争。

### 10.14 执行记录：LX-9 Linux H.264 视频轨（OpenH264 编码/解码 + HUD + 自适应码率 + JPEG 回退）（2026-12-24）

按 10.13 的下一步完成 Linux 端 H.264 视频轨，并把码率自适应策略抽到跨平台共享模块；在 Debian 10.0.0.108 的双 Xvfb 上完成 Linux↔Linux 实测：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 共享码率自适应 | [x] | `AdaptiveBitrate` 从 Windows 专用 `mz-win-core::bitrate` 迁到共享 `mz-lan::bitrate`（`mz-win-core::host` 改用 `mz_lan::AdaptiveBitrate`），Linux/Windows 共用同一 TWCC/GCC + RR 丢包 + 发送阻塞策略与 5 项策略单测 |
| OpenH264 编解码 | [x] | `mz-linux::h264` 新增 `LinuxH264Encoder`（OpenH264 0.9.10 源码构建，Baseline + `ScreenContentRealTime` + Bitrate RC + 2×fps GOP + skip frames，闭包 I420 转换，`request_key_frame` 强制 IDR，`set_bitrate` 通过 `ENCODER_OPTION_BITRATE` 在线更新 CBR 码率）；`LinuxH264Decoder` 解码 Annex-B 访问单元 → RGB；新增 2 项单测（裁剪/尺寸、SPS/PPS/IDR + 强制 IDR + 动态码率 + 编解码闭环） |
| Linux 被控端视频轨 | [x] | `HostRuntime::accept_session_with_video_bitrate` 接入 `mz-linux-host`；offer 含 `m=video` 时创建 `LinuxH264Encoder` 并通过 `VideoSampleSender` 走 H.264 视频轨（优先级：PLI/FIR 关键帧 → TWCC/GCC/RR 自适应码率 → 截屏/缩放/16 对齐/编码/写入并统计写入耗时）；`Config` 动态更新 fps/max_width/quality 时重建编码器并重置自适应状态；`Ping` 回显 `Pong`；offer 无视频或编码器初始化失败时保持 JPEG over DataChannel 回退 |
| Linux 主控端 H.264 解码与 HUD | [x] | `mz-lan` 新增 `LanOfferer::new_with_video`（`recvonly` H.264 transceiver）、`connect_session_with_video`、`ControllerSession::take_video_tracks`；`mz-linux-controller` 默认携带视频 offer，收到远端轨后用 `rtc::rtp::codec::h264::H264Packet` 解包、按 RTP marker 组装访问单元、OpenH264 解码为 RGB，启动与等待关键帧时发送 RTCP PLI；`--no-video` 仅用 JPEG；`ReceivedFrame` 改为 `FramePayload::{Jpeg,Rgb}` + `encoded_bytes`；每秒统计 `ControllerStats { fps,kbps,rtt_ms,video,frames }` 并驱动 minifb 左上角 5×7 点阵 HUD（`H264 10FPS 104KBPS 0MS`），DataChannel 1 秒 `Ping/Pong` 计算 RTT |
| 单测/构建 | [x] | Linux：`cargo test -p mz-linux --release` 4 passed（含 H.264 2 项），`cargo build -p mz-linux --release` 成功；Windows：`cargo test -p mz-lan -p mz-win-core --release` 通过（mz-lan 12 项：5 项 AdaptiveBitrate + TWCC/PLI/观察器/TLS 等；`lan_flow` 3 项；mz-win-core 16 项），`cargo clippy -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过并重建 `mz-host`；THIRD_PARTY_LICENSES 登记 openh264/openh264-sys2（BSD-2-Clause）与 rtc 直接依赖 |

**端到端实测（2026-12-24 02:13–02:14，Debian 10.0.0.108，Xvfb :97 源桌面 1280×720 ↔ Xvfb :98 主控窗口）：**

- 环境：源桌面 `xsetroot #17304f` + `xclock -digital` + `xeyes` + `xlogo`；被控端 `mz-linux-host --bind 0.0.0.0:18080 --device-id MZ-LX9 --password 123456 --fps 10 --max-width 1280 --quality 65`；主控端默认视频 offer / `--no-video` 分别验证。
- H.264 主路径（headless，6 秒）：host 日志 `offer 含视频媒体段，启用 H.264 视频发送轨 initial_bitrate=2600000` → `Linux H.264 视频轨已就绪（OpenH264） width=1280 height=720 fps=10 bitrate=2600000 payload_type=102` → `已发送首帧 Linux H.264 视频（含 SPS/PPS/IDR）bytes=12590` → `收到主控端 RTCP PLI/FIR 关键帧请求` → 0.2s 后 `收到 TWCC/GCC 带宽估计，启用 Linux H.264 码率自适应 target_bps=2640329 twcc_feedback_packets=1`；主控端 `收到被控端视频轨，开始 H.264 解码` → `首帧 seq=1 来源=H.264 视频轨 解码尺寸=1280x720 载荷=12590 字节` → `HUD 统计: 模式=H.264 fps≈10.0 kbps≈3 rtt≈0ms 总帧数=50` → `headless 验证完成: 共收到 60 帧`，保存帧与源桌面画面一致（静态测试图内容下 P 帧仅 39 B，码率很低；移动鼠标后约 104 kbps）。
- JPEG 回退路径（`--no-video`，3 秒）：host 日志 `被控端 DataChannel 已打开，开始推送 JPEG 屏幕画面`；主控端 `首帧 seq=1 来源=JPEG DataChannel 解码尺寸=1280x720 载荷=32697 字节`、`HUD 统计: 模式=JPEG fps≈10.0 kbps≈2615 rtt≈0ms 总帧数=20`、共 30 帧。
- GUI 与输入注入：`:98` 上 `mz-linux-controller` 窗口显示 OpenH264 解码画面，左上角 HUD `H264 10FPS 104KBPS 0MS`；`xdotool` 在主控窗口移动鼠标并按住左键/右键 250ms，host DEBUG 日志记录 `已应用远端输入事件 MouseMove { x: 0.50039, y: 0.50069 }`、`MouseMove { x: 0.39093, y: 0.41725 }`、`MouseButton { button: 1, down: true/false }`、`MouseButton { button: 3, down: true/false }`。
- 截图（`docs/screenshots/linux-h264/`）：`linux-x11-source.png`（Xvfb 源桌面）、`linux-h264-decoded-frame.jpg`（OpenH264 解码帧）、`linux-controller-hud.png`（主控窗口与 HUD）。
- 备注：OpenH264 在 `ScreenContentRealTime` 模式下会自动关闭 AdaptiveQuant/BackgroundDetection 并输出两条 Warning（预期行为）；Linux 端目前为软件编解码，硬件加速（VAAPI 等）与 Flutter FFI 接入留待后续。

下一步：LX-8 Wayland（xdg-desktop-portal ScreenCast + PipeWire、RemoteDesktop/libei 输入）、T4.5/LP-6 Flutter Desktop 接入 Rust FFI、LX-11 Linux 直连 WSS/确认交互、T3.4 多显示器/服务化/音频/文件传输等 P2 项；直连方向 ACME、DDNS、`fingerprint_sig` 真实签名与 Happy Eyeballs 双栈竞争。

### 10.15 执行记录：T2.7 双栈域名解析器与 Happy Eyeballs v2（`mz-core::resolver` + `SignalClient` 接入）（2026-12-24）

按 ADR-0002 与 WBS T2.7 实现双栈域名解析与 RFC 8305 Happy Eyeballs v2，并接入 Rust 信令客户端：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 双栈解析器 | [x] | 新增 `crates/mz-core/src/resolver.rs`：`DualStackResolver` 基于 `hickory-resolver` 0.25.2（MIT OR Apache-2.0）以 `Ipv4AndIpv6` 并发查询 A+AAAA，分离返回 `ResolvedHost { host, ipv4, ipv6 }`；内置 TTL 缓存（可配 `positive_min_ttl/max_ttl`、`cache_size`、`timeout`、`attempts`）；`resolve(host, force_refresh)` 在连接失败时 `clear_cache()` 强制重解析；IP 字面量与 `localhost` 直接返回不查上游；自动过滤 IPv6 link-local（`fe80::/10`）与未指定地址；支持系统 DNS 配置与可选 DoH（`DohProvider::{Cloudflare,Google}`、`ResolverSettings`，启用 `https-ring`/`tls-ring`/`webpki-roots`），并提供 `with_nameservers` 供测试/自建 DNS |
| Happy Eyeballs v2 | [x] | `happy_eyeballs_connect` 泛型竞争实现 RFC 8305：IPv6 优先、族间交替（v6[0],v4[0],v6[1],v4[1]…）、首地址立即启动、后续地址每 250ms 启动、前一次失败/超时立即启动下一地址（不等待间隔）、单地址超时 5s、先成功者胜出并取消其余；`connect_tcp_happy_eyeballs` 封装 TCP + `TCP_NODELAY` |
| 信令客户端接入 | [x] | `mz-lan::SignalClient` 默认连接改用 `DualStackResolver` + `connect_tcp_happy_eyeballs`：解析/连接失败时强制刷新缓存重试一次；解析器初始化失败回退 `tokio::lookup_host`；新增公开方法 `SignalClient::connect_with_settings(url, fingerprint, ResolverSettings)` 支持 DoH 等自定义配置；`ws://` 与 `wss://` 直连、Linux 主控端与 PoC CLI 自动受益 |
| 单元测试 | [x] | `mz-core` 新增 resolver 8 项测试：Happy Eyeballs 地址族交替排序、IPv6 挂起时 30ms 后启动 IPv4 并胜出、失败后立即尝试下一地址、全部失败错误汇总、真实 TCP Happy Eyeballs 连接、本地 mock UDP DNS（并发 A+AAAA、TTL 缓存命中、`force_refresh` 清缓存获取新记录、TTL 过期重新查询、AAAA-only 与过滤 link-local、DoH 解析器可构造）；Windows 与 Debian 均通过（`mz-core` 26 passed，resolver 8 项） |

**端到端实测（2026-12-24 02:30:59，Debian 10.0.0.108）：**

- 在 Debian 临时运行最小 UDP DNS 服务（`127.0.0.1:53`）并备份 `/etc/resolv.conf` 指向本地 DNS；mock DNS 对 `desktop.example.test` 返回 `A=10.0.0.108 TTL=60` 与 `AAAA=2001:db8::1 TTL=60`（文档保留地址，实际不可达）。
- `mz-linux-controller --url ws://desktop.example.test:18080/ws --device-id MZ-DNS --password 123456 --headless --seconds 3` 连接本机 `mz-linux-host`：
  - mock DNS 日志：`18:30:59.468 desktop.example.test type=1` 与同一毫秒 `type=28`（A/AAAA 并发查询）；
  - controller 日志：`信令主机 DNS 解析完成 host=desktop.example.test ipv4=[10.0.0.108] ipv6=[2001:db8::1]`；
  - host 日志：`18:30:59.719 ws connected` —— 距 DNS 查询 251ms，恰好为 Happy Eyeballs 250ms 连接尝试间隔：不可达 IPv6 尝试挂起期间 IPv4 地址启动并连接成功；
  - 后续正常建立 H.264 会话：`首帧 来源=H.264 视频轨 1280x720 载荷=4509 字节`、`HUD 统计: 模式=H.264 fps≈10.0 ... 总帧数=20`、`headless 验证完成: 共收到 30 帧`，保存帧 `/tmp/lx-domain-frame.jpg`（20,713 B）。
- 测试结束由脚本 `trap` 恢复原 `/etc/resolv.conf` 并清理 mock DNS / host / controller / Xvfb。
- 回归：Windows `cargo test -p mz-core -p mz-lan -p mz-win-core --release` 通过（26 + 12 + 16，`lan_flow` 3），`cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过，`mz-host` 重建；Debian `mz-linux` 4 tests + release 构建通过。

下一步：T1.8/T3.11 ACME/DDNS 更新器、T6.1–T6.3 设备身份 Ed25519/SAS/确认交互、T3.4 多显示器、T3.6 隐私屏、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页等。

### 10.16 执行记录：T6.1 设备身份 Ed25519 + SDP DTLS 指纹签名/验签（Rust + Android 互通）（2026-12-24）

按 T6.1 与协议 §3 完成设备长期 Ed25519 身份、`offer`/`answer` DTLS 指纹签名与验签，并在 Rust（Windows/Linux）与 Android 三端互通；同时按 §3 公式实现 SAS 6 位确认码（仅记录与暴露，展示 UI/配对记录归 T6.2）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 设备身份模块 | [x] | 新增 `crates/mz-core/src/identity.rs`：`DeviceIdentity`（`generate` / `from_seed` / `load_or_create` / `load`，32 字节种子 Base64 持久化、Unix 0600、`create_new` 原子创建避免并发覆盖；`pubkey_base64`、`key_id`）；`default_identity_path()`（Windows `%LOCALAPPDATA%\CatClawRemote\identity\device-identity.key`、Linux `~/.config/catclaw-remote/identity/device-identity.key`）；`extract_dtls_fingerprint`（原始 SDP 或 JSON 包装 `{"type","sdp"}`，提取 `a=fingerprint:sha-256` 并规范化为 64 位小写十六进制）；`normalize_fingerprint`；`SdpKind::{Offer,Answer}` |
| 指纹签名/验签 | [x] | `fingerprint_sig = "ed25519:" + Base64(Ed25519Sign(privkey, "mz-fingerprint-v1|<session_id>|<offer\|answer>|<fingerprint>"))`（绑定会话与方向防重放）；`sign_dtls_fingerprint` / `sign_sdp_fingerprint` / `verify_sdp_fingerprint(peer_pubkey_b64, ...)`；新增直接依赖 `ring 0.17.14`（Apache-2.0 AND ISC，Ed25519）与 `base64 0.22`（MIT OR Apache-2.0） |
| SAS 计算 | [x] | `sas_code(pubkey_a, pubkey_b, fp_a, fp_b)`：`(pubkey, fingerprint)` 成对按公钥字节升序排序，`HMAC-SHA256(key=pk1\|\|pk2, msg=fp1\|\|fp2)`（内置 `hmac_sha256`），取 `mac[0..4]` 大端 u32 对 1_000_000 取模补零 6 位；`key_id_from_pubkey` 用于日志审计 |
| `mz-lan` 接入 | [x] | `HostConfig.identity` / `ControllerConfig.identity`（`None` 时加载/生成默认身份文件）；`hello.pubkey`、`controller.pubkey` 改为真实公钥；host 用 `session_started.peer.pubkey` 验签 offer（失败 `session_end{reason:"fingerprint_verify_failed"}` 并拒绝，runtime 仍可接受下一会话），签名 answer 后计算 SAS；controller 签名 offer，验签 answer（失败发 `session_end` 并关闭），计算 SAS；新增 `HostInfo.pubkey`、`HostSession.sas_code`、`ControllerSession.sas_code`、`HostReport.sas_code`、`ControllerReport.sas_code`、`connect_lan_with_identity`；日志记录 `peer_key`/`local_key`/`sas`；全部旧占位值移除 |
| CLI 与上层 | [x] | `mz-lan-host`、`mz-lan-connect`、`mz-host`、`mz-linux-host`、`mz-linux-controller` 均支持 `--identity <文件>` 并打印 `设备公钥 (Ed25519)` / `SAS=xxxxxx`；`WindowsHostOptions.identity`、`LinuxHostOptions.identity`、`LinuxControllerOptions.identity` 透传身份 |
| Android 接入 | [x] | 新增 `net/Ed25519.kt`（纯 Kotlin/JVM BigInteger RFC 8032 实现，无新增第三方依赖）与 `net/DeviceIdentity.kt`（`filesDir/device-identity.key` 持久化、指纹提取/规范化、签名/验签、SAS）；`RemoteSession.kt` 的 `hello`/`connect_request` 使用真实公钥，offer 对本地 SDP 指纹签名，收到 answer 后校验 `session_id` 与主机签名（失败发送 `fingerprint_verify_failed` 并提示），通过后计算并记录 SAS；新增 `DeviceIdentityTest`（4 项） |
| 测试 | [x] | `mz-core` 34 passed（identity 8 项：RFC 8032 TEST 1/2 公钥/签名向量、文件持久化/损坏校验、raw/JSON 指纹提取与规范化、签名/验签及篡改 SDP 指纹/跨 session/跨 offer-answer 重放/错误公钥/旧占位值拒绝、RFC 4231 HMAC 向量、SAS 对称性与固定跨端向量 `609386`）；`mz-lan` lib 12 + `lan_flow` 5 passed（新增 `host_rejects_offer_signed_by_other_identity_and_accepts_retry` 与 `controller_rejects_answer_signed_by_other_identity` 真实网关验签失败/`session_end` 断言）；`mz-win-core` 16 passed；Android `testDebugUnitTest` 25 passed、`assembleDebug` 成功；Windows `cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过并重建 `mz-host`；Debian `mz-core` 34、`mz-linux` 4、`mz-lan lan_flow` 5 passed、`mz-linux` release 构建成功 |

**端到端实测：**

- Android ↔ Windows 直连 WSS（2026-12-24 02:50–02:51，emulator-5554 ↔ Windows 10.0.0.110，`mz-host --direct --device-id MZ-ID-1 --password 123456 --tls-cert-dir ...\t61\tls --identity ...\t61\host-identity.key`，证书指纹 `f55c1a0c...`）：
  - 主机身份 `key_id=10ff40ac0b7b02c0` / `pubkey=mbNnYN8DWkYqBlFWGDE2iXMq7hqSfHcuWcJhYlu9cB4=`，重启后不变；Android 身份 `pubkey=85NGcwlZs3KLteShzWUlesKGDXWTCSkQn36UafFeOk8=`，应用重启后不变。
  - 首次会话：Android `发送 offer（SDP 4220 字符，已签名 DTLS 指纹）` → 主机 `offer DTLS 指纹验签通过，answer 已签名（SAS 确认码 558196）` → Android `主机 answer DTLS 指纹验签通过 fp=77987373...` / `SAS 确认码: 558196` → `H.264 视频首帧已渲染`。
  - 应用重启重连（TOFU 命中）：Android 同一公钥重新连接，主机与 Android 均记录 `SAS 009187`，H.264 会话恢复正常。
- Linux ↔ Linux（2026-12-24 02:54，Debian 10.0.0.108，Xvfb :97）：`mz-linux-host`（`key_id=98b0fbf23364b3fa` / `pubkey=OF8o1QsrsYBu+UboZAjgQA5GzWLWhsDWG/SOYv8mBDA=`）与 `mz-linux-controller`（`key_id=b38a5a314e51b5ac`）均记录 `offer/answer DTLS 指纹验签通过（SAS 确认码 005080）`，H.264 30 帧/3 秒正常；身份文件权限 `-rw-------`（0600，45 字节）；同文件重启 host 后 pubkey 一致。
- 文档与截图：`docs/protocol.md` §3 精确化签名消息、指纹规范化、验签失败 `session_end` 与 SAS 公式；`README.md`、`crates/mz-lan/README.md`、`crates/mz-linux/README.md`、`apps/android/README.md`、`docs/architecture.md`、`THIRD_PARTY_LICENSES.md` 同步；截图 `docs/screenshots/android-windows/android-identity-sas-session.png`，完整日志见 `docs/screenshots/device-identity/verification.txt`。

下一步：T6.2 首次配对 SAS 6 位确认码展示与配对记录（“信任此设备”/已配对公钥持久化、确认弹窗），T6.3 一次性密码/被控端确认/错误次数限制联调（含 Android/Windows/Linux 三端）；随后 T1.8/T3.11 ACME/DDNS、T3.4 多显示器、T3.6 隐私屏、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页等。

### 10.17 执行记录：T6.2 首次配对 SAS 6 位确认码与配对记录（“信任此设备”）（2026-12-24）

按 WBS T6.2 完成首次配对 SAS 确认弹层、已配对设备持久化与“信任此设备/忘记”流程，并在 Android、Windows、Linux 三端验证：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 配对记录模块 | [x] | 新增 `crates/mz-core/src/pairing.rs`：`PairedPeer { pubkey, name, platform, first_sas, paired_at_ms, last_sas, last_seen_at_ms }`；`PairingStore`（`Clone + Arc<Mutex>`，`in_memory` / `open`，`is_trusted` / `list` / `trust_peer[_at]` / `forget_peer`；JSON `version=1`，加载校验版本/键一致/公钥有效，锁内克隆后原子临时文件替换，Unix 0600；`trust_peer` 返回是否首次新增，后续仅更新 `last_sas/last_seen_at_ms` 并保留 `first_sas/paired_at_ms`）；`default_pairing_path()`（Windows `%LOCALAPPDATA%\CatClawRemote\pairing\paired-devices.json`、Linux `~/.config/catclaw-remote/pairing/paired-devices.json`）；`Platform::as_str()` |
| `mz-lan` 接入 | [x] | `HostConfig.pairing` / `ControllerConfig.pairing`（`None` 加载默认文件）；`HostSession.peer_trusted`、`ControllerSession.peer_trusted`、`HostReport.peer_trusted`、`ControllerReport.peer_trusted`、`connect_lan_with_pairing`；host/controller 验签通过后按公钥计算 `peer_trusted`，日志输出 `peer_trusted` 与“首次配对/已配对设备”，握手成功后写入/更新配对记录（失败仅 warn 不中断会话）；host 等待 DataChannel 改为 60 秒并在 `tokio::select!` 中同时监听信令 `session_end`，收到主控取消（如 `user_rejected`）立即关闭 answerer 返回错误且不写记录；CLI `mz-lan-host` / `mz-lan-connect` 新增 `--pairing <文件>` 并打印 `配对=首次配对/已配对` |
| 上层 CLI | [x] | `WindowsHostOptions.pairing`、`LinuxHostOptions.pairing`、`LinuxControllerOptions.pairing` 透传；`mz-host`、`mz-linux-host`、`mz-linux-controller` 新增 `--pairing <文件>`（与 `--identity` 对应），便于测试隔离与显式管理配对文件 |
| Android 配对流程 | [x] | 新增 `net/PairingStore.kt`（`PairedHost`、`PairingStore`、`SharedPreferencesPairingStore`（`device_pairings`，键 `peer:<公钥>`，值 `Base64(name).Base64(sas).pairedAt`）、`InMemoryPairingStore`、编解码函数）与 `ui/screens/PairingSheet.kt`（首次配对底部弹层：主机名、`123 456` 格式化 SAS、`DeviceIdentity.keyIdForPubkey` 公钥短标识、「取消」/「信任此设备」）；`RemoteSession` answer 验签通过后暂存待处理 SDP 并通过 `onSasReady` 通知 `AppState`，新增 `resolvePairing(trusted)`（信任继续 `setRemoteDescription`；拒绝发送 `session_end{reason:"user_rejected"}` 并终止）；`AppState` 新增 `pairingDialog`/`pairedHosts`/`confirmPairing`/`forgetPairedHost`/重置逻辑，已配对公钥直接跳过弹层但仍验签；`SettingsScreen` 新增「已配对设备」列表与「忘记」；`SasBox` 支持自定义提示文案 |
| 测试 | [x] | `mz-core` 37 passed（新增 pairing 3 项：持久化/重载/更新 `last_sas`/保留 `first_sas`/忘记；无效公钥、非法 SAS、损坏/版本不符/键不一致文件拒绝；克隆共享）；`mz-lan` lib 12 + `lan_flow` 6 passed（新增 `pairing_records_persist_and_second_session_is_trusted`：首轮双方 `peer_trusted=false` + 磁盘记录、第二轮 `peer_trusted=true` + `last_sas` 更新且 `first_sas` 不变；`host_runtime_accepts_two_sessions_in_a_row` 断言主机 `[false, true]`；伪造 offer 验签失败公钥不进入配对记录）；`mz-win-core` 16 passed；`cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过并重建 `mz-host`；Android `testDebugUnitTest` 33 passed（新增 PairingStoreTest 3、AppStateTest 4、DeviceIdentityTest 1）、`assembleDebug` 成功；Debian `mz-core` 37、`mz-linux` 4、`mz-lan lan_flow` 6 passed、`mz-linux` release 构建成功 |

**端到端实测：**

- Linux ↔ Linux（2026-12-24 03:13，Debian 10.0.0.108，Xvfb :97，显式 `--identity` 与 `--pairing`）：host pubkey `SeCd5xiA...` / key_id `4b58c22dc8075bba`，controller pubkey `ZWoXwQKZ...` / key_id `480d8c30eabea3a0`；首轮双方日志 `首次配对`、`SAS 确认码 482758`、`peer_trusted=false`、`首次配对已完成`，H.264 30 帧/3 秒，两端 `paired-devices.json` 写入对端公钥与 `first_sas=482758`；第二轮复用身份与配对文件，双方日志 `已配对设备`、`peer_trusted=true`、`SAS 770163`，H.264 30 帧/3 秒，两端 JSON 更新 `last_sas=770163` 且 `first_sas` 仍为 `482758`。
- Android ↔ Windows 直连 WSS（2026-12-24 03:14–03:17，emulator-5554 ↔ Windows 10.0.0.110，`mz-host --direct --device-id MZ-PAIR-1 --tls-cert-dir ...\t61\tls --identity ...\t61\host-identity.key --pairing ...\t62\host-pairing.json`）：
  - 首次连接（清除 Android `device_pairings`、保留身份与 TOFU）：主机与 Android 均记录 SAS `365955`、`peer_trusted=false`；Android 弹出「首次配对 · 核对确认码」弹层（`365 955` + 主机名 + `主机公钥标识 10ff40ac0b7b02c0`，与主机 `local_key` 一致）；点击「信任此设备」后日志 `已信任此设备并保存配对记录`/`首次配对已完成`，Android `device_pairings.xml` 与主机 `paired-devices.json` 均写入 Android 公钥、`first_sas=365955`，随后 `DataChannel OPEN`、H.264 首帧渲染。
  - 二次连接（强杀并重启应用）：Android 日志 `已配对主机，跳过 SAS 确认 ... sas=933984`（不弹弹层）并进入 H.264 会话；主机日志 `已配对设备 ... peer_trusted=true sas=933984`；主机 JSON `first_sas=365955` 保留、`last_sas=933984` 更新。
  - 取消配对（重启主机并删除 host 配对文件、清除 Android `device_pairings`）：弹层 SAS `491195`；点击「取消」后 Android 日志 `用户拒绝配对` / `用户未信任对端设备，取消配对会话` / `PeerConnection CLOSED` 返回首页，`shared_prefs` 无 `device_pairings.xml`；主机约 0.4s 记录 `接受主控会话失败，继续等待新连接 error=主控端在建立 DataChannel 前结束会话（user_rejected）`，`host-pairing.json` 未创建；再次连接并「信任此设备」成功（SAS `539810`，H.264 渲染、两端记录写入），证明取消后主机立即恢复等待新会话。
  - 「我的」页新增「已配对设备」：显示 `Windows 工作站`、`SAS 539810 · 公钥 mbNnYN8DWkYq…` 与「忘记」按钮。
- 文档与截图：`docs/protocol.md` §3 增加配对记录/信任流程；`README.md`、`crates/mz-lan/README.md`、`crates/mz-linux/README.md`、`apps/android/README.md`、`docs/architecture.md` 同步；截图 `docs/screenshots/android-windows/android-pairing-sas-sheet.png`、`android-paired-devices-settings.png`；完整日志见 `docs/screenshots/device-identity/verification.txt` 第六节。

下一步：T6.3 一次性密码/被控端确认弹窗/错误次数限制联调（Windows/Linux/Android 被控端与主控端确认、密码错误退避 `rate_limited` 验证），随后 T6.4/T6.5 安全评审与合规、T1.8/T3.11 ACME/DDNS、T3.4 多显示器、T3.6 隐私屏、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页等。

### 10.18 执行记录：T6.3 一次性密码、被控端确认与错误次数限制联调（2026-12-24）

按 WBS T6.3 补齐被控端确认与忙碌拒绝，并完成一次性密码错误/退避及 Windows/Linux/Android 端到端联调：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 被控端确认 API | [x] | `mz-lan::host` 新增 `HostIncoming { session_id, controller, password_ok }`、`HostRuntime::wait_incoming` / `accept_incoming` / `reject_incoming(session_id, reason)`（`reject_incoming` 发送 `connection_rejected{reason}`）；`prompt_connection_confirmation` 打印主控名称/平台/公钥短标识/设备码（如有）与一次性密码校验状态并从 stdin 读取一行，`parse_connection_confirmation` 仅接受 `y`/`yes`（大小写不敏感、trim），其余/EOF 拒绝；`HostConfig.require_confirmation` 为真时 `accept_session*` 自动走交互提示，拒绝时发送 `connection_rejected{reason:"user_rejected"}` 并继续等待后续连接；`HostConfig` 所有调用方补齐字段 |
| 忙碌拒绝 | [x] | 新增 `HostRuntime::reject_new_requests_while_busy()`（会话期间读取信令，收到 `incoming_connection` 即回复 `connection_rejected{reason:"busy"}`，其余消息忽略）；`mz-win-core::host` / `mz-linux::host` `serve_loop` 用 `tokio::select!` 将它与 `handle_session` 并行轮询，会话结束即取消 |
| CLI 接入 | [x] | `WindowsHostOptions.require_confirmation` / `LinuxHostOptions.require_confirmation` 默认 `true`；`mz-host`、`mz-linux-host`、`mz-lan-host` 新增 `--auto-accept`（仅测试/受信环境）；启动打印「连接确认: 终端交互确认 / 自动接受」；`mz-lan` 重新导出 `HostIncoming`/`prompt_connection_confirmation`/`parse_connection_confirmation` |
| Android 失败原因映射 | [x] | `RemoteSession.kt` 抽出 `translateConnectionFailureReason(reason)`：`bad_password`→临时密码错误、`password_expired`→临时密码已过期、`user_rejected`→主机拒绝了连接、`busy`→主机正忙、`rate_limited`→尝试过于频繁请稍后再试、`peer_offline`→主机不在线、`fingerprint_verify_failed`→主机身份验签失败、未知透传/空值未知原因；新增 `ConnectionReasonTest` 2 项 |
| 密码与退避联调 | [x] | 复核 T1.2/T1.5 既有实现：一次性密码哈希校验、每连接 5 次错误后指数退避（30s 起翻倍、封顶 5 分钟）、退避内 `rate_limited`；`mz-signaling` 既有 `repeated_bad_passwords_trigger_backoff` 通过；新增 `lan_flow` 集成测试 `wrong_passwords_trigger_rate_limited_on_same_signaling_connection` 走真实局域网网关验证 5×`bad_password` → 第 6 次正确密码 `rate_limited` → 新连接正常握手 |
| 测试 | [x] | Windows：`mz-core` 37、`mz-lan` lib 13（新增确认输入解析）、`lan_flow` 9（新增 `host_rejects_incoming_request_and_recovers`、`wrong_passwords_trigger_rate_limited_on_same_signaling_connection`、`busy_rejects_second_controller_while_session_active`）、`mz-win-core` 16、`mz-signaling` 测试通过；`cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过并重建 `mz-host`；Android `testDebugUnitTest` 35 passed（新增 ConnectionReasonTest 2）、`assembleDebug` 成功；Debian `mz-core` 37、`mz-linux` 4、`mz-lan lan_flow` 9 passed、`mz-linux` release 构建成功 |

**端到端实测：**

- Linux ↔ Linux（2026-12-24 03:28，Debian 10.0.0.108，Xvfb :97，`printf 'n\ny\n' | mz-linux-host ... --fps 10 --max-width 1280 --quality 65`）：
  - 启动日志 `连接确认: 终端交互确认（输入 y 接受，其他拒绝）`；主机 key_id `c2f2e92a2dfd98b5`，主控 key_id `13068a33d84bdc01`。
  - 错误密码：`mz-linux-controller --password 000000` 退出码 1，`Error: 连接失败: bad_password`，未触达 host 确认提示。
  - 主机拒绝（stdin `n`）：host 输出 `收到主控连接请求：Linux 主控端（linux，公钥标识 13068a33d84bdc01）` / `一次性密码校验：通过` / `允许对方控制本机？... 已拒绝主控连接请求`，日志 `已拒绝主控连接请求 reason="user_rejected"`；主控退出码 1，`Error: 连接失败: user_rejected`。
  - 主机接受（stdin `y`）：`已接受主控连接请求` → `offer DTLS 指纹验签通过（SAS 确认码 108347，首次配对）` → 主控 `HUD 统计: 模式=H.264 fps≈10.9 kbps≈1 rtt≈0ms 总帧数=30`、`headless 验证完成: 共收到 40 帧`；两端配对文件 0600 落盘。
  - 忙碌拒绝：会话进行中第三主控退出码 1，`Error: 连接失败: busy`；host 日志 `主机正忙，拒绝新主控连接请求`，第一会话持续正常出帧。
- Android ↔ Windows 直连 WSS（2026-12-24 03:29，emulator-5554 ↔ Windows 10.0.0.110）：
  - 环境：`mz-host.exe --direct --device-id MZ-CONF-1 --password 123456 --tls-cert-dir ...\t61\tls --identity ...\t61\host-identity.key --pairing ...\t63\host-pairing.json`，Python `Popen(stdin=PIPE)` 预置 `n\ny\n` 模拟终端确认；启动 `连接确认: 终端交互确认（输入 y 接受，其他拒绝）`。Android 保留 TOFU 与已配对主机记录（host pubkey `mbNnYN8DWkYq...`）。
  - 错误密码：Android 输入 `000000` → 日志 `收到信令: connect_failed`，首页 Toast「连接失败：临时密码错误」；host 日志无 `收到主控连接请求`。
  - 主机拒绝：Android 正确密码连接，host 输出 `收到主控连接请求：Android 手机（android，公钥标识 b0eb51c076e1cbd3）` / `一次性密码校验：通过` / `允许对方控制本机？... 已拒绝主控连接请求`，日志 `已拒绝主控连接请求 reason="user_rejected"`；Android 首页 Toast「连接失败：主机拒绝了连接」。
  - 主机接受：Android 再次连接，host 读取 `y` 输出 `已接受主控连接请求` → Android 日志 `主机 answer DTLS 指纹验签通过`、`SAS 确认码: 960999`、`已配对主机，跳过 SAS 确认`、`DataChannel 状态变化: OPEN`、`已连接 Windows 工作站`、`H.264 视频首帧已渲染`；host 日志 `offer DTLS 指纹验签通过（SAS 确认码 960999，首次配对）`、`首次配对已完成`、`被控端 DataChannel 已打开`、`已发送首帧 H.264 视频（含 SPS/PPS/IDR）bytes=91088`；`host-pairing.json` 写入 Android 公钥与 `first_sas=960999`。
- 文档与截图：`docs/protocol.md` §2.2/§3 补充被控端确认、`busy`/原因映射与 `--auto-accept`；`README.md`、`crates/mz-lan/README.md`、`crates/mz-linux/README.md`、`apps/android/README.md`、`docs/architecture.md` 同步；截图 `docs/screenshots/android-windows/android-password-error.png`、`android-host-rejected.png`；完整日志见 `docs/screenshots/device-identity/verification.txt` 第七节。

下一步：T1.8/T3.11 ACME/DDNS 更新器、T3.4 多显示器/DPI、T3.6 隐私屏、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页等；安全评审残余项 M1–M4（TLS 默认化/跨连接限速/OS 密钥库/`--auto-accept` 加固）随后续阶段跟进。

### 10.19 执行记录：T6.4 威胁建模与安全评审、T6.5 防诈骗/日志脱敏/依赖许可核对（2026-12-24）

按 WBS T6.4/T6.5 完成威胁建模与安全评审、依赖漏洞修复与许可审计、隐私说明、防诈骗提示与日志脱敏：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 威胁建模与安全评审 | [x] | 新增 `docs/security-review.md`：系统数据流与 6 个信任边界（TB1–TB6）、资产清单（设备身份种子/一次性密码/配对记录/TLS 证书与 TOFU/媒体与剪贴板/TURN 凭据/日志）、STRIDE 18 项威胁建模与处置证据、残余风险 M1–M4/L1–L5（无未闭环高危项）与发布合规检查表；附录列明测试与审计结果 |
| 隐私说明 | [x] | 新增 `docs/privacy.md`：无账号/无遥测/不采集业务数据；本机保存数据（身份种子、配对记录、直连证书/TOFU、一次性密码、日志、会话内存数据）的位置/用途/删除方式；网络通信与第三方服务（Cloudflare Tunnel/TURN、可选 DoH、系统 DNS）；权限清单；防诈骗提示；用户删除数据方式；README、`docs/architecture.md`、`docs/protocol.md`、`apps/android/README.md` 与各模块 README 链接同步 |
| 依赖漏洞修复与审计 | [x] | 升级 `hickory-resolver 0.25.2 → 0.26.4`（`hickory-net`/`hickory-proto` 0.26.4；特性改为 `tokio,system-config,https-ring,tls-ring,rustls-platform-verifier`，移除 `webpki-roots`）修复 hickory-proto 多个 RUSTSEC 漏洞；适配 hickory 0.26 API（`TokioRuntimeProvider`、`ResolverConfig::https`、`NameServerConfig::new`、`ResolverConfig::from_name_servers`、`Message::response` 等），resolver 8 项单测含 mock DNS 全通过；移除 unmaintained 的 `rustls-pemfile 2.2.0`（RUSTSEC-2025-0134），`mz-lan/src/tls.rs` 改用 `rustls-pki-types` 的 `PemObject`；`deny.toml` 白名单新增 `IJG`（jpeg-encoder）与 `CDLA-Permissive-2.0`（webpki-root-certs CA 数据，宽松无 copyleft）并记录理由，`unused-allowed-license="allow"`，内部 path 依赖补 `version="0.1.0"` 以通过 `wildcards="deny"`；CI 增加 `cargo audit` 步骤；`THIRD_PARTY_LICENSES.md` 更新 hickory 0.26.4 / rustls-pki-types / rustls-platform-verifier 等及核对结果 |
| 日志脱敏（T6.5） | [x] | `mz-core` 新增 `REDACTED_SECRET="<redacted>"`：`IceServer.credential`、`HostRegisterPayload.one_time_password_hash`、`ConnectRequestPayload.password`、`TurnCredentialsPayload.credential` 与 `ControlMessage::Debug`（剪贴板文本/输入事件明细）手工脱敏，`ControlMessage::kind()`/`InputEvent::kind()` 供日志只记录类型；`mz-lan`/`mz-win-core`/`mz-linux` 对 `HostConfig`/`HostInfo`/`ControllerConfig`/`WindowsHostOptions`/`LinuxHostOptions`/`LinuxControllerOptions` 的 `Debug` 将密码显示为 `<redacted>`；`webrtc_lan` 未知 DataChannel 消息只记录长度，输入/控制消息日志改用 `kind()`；`mz-signaling` `TurnConfig` 的 `shared_secret`/`static_credential` `Debug` 脱敏；新增/更新测试：`sensitive_payload_debug_is_redacted`、`debug_output_redacts_clipboard_text_and_input_details`、`host_config_debug_redacts_password`、`controller_config_debug_redacts_password`、`options_debug_redacts_password`、`linux_options_debug_redacts_password`、`turn_config_debug_redacts_secrets` |
| 防诈骗提示与本地存储加固 | [x] | Android `HomeScreen.kt` 新增 `AntiFraudBanner()` 常驻首页（96110 文案）；`SettingsScreen.kt` 新增「防诈骗提示」卡片并更新「隐私与安全」副标题；`AndroidManifest.xml` `allowBackup="false"`；`mz-host`/`mz-linux-host`/`mz-lan-host` 启动打印防诈骗提示，`mz-lan::host::prompt_connection_confirmation` 增加防诈骗提醒；三个被控端明文 `ws://` 模式启动时打印安全警告（仅限隔离/受信网络）；新增截图 `docs/screenshots/android-windows/android-antifraud-banner.png`、`android-antifraud-settings.png` |
| 安全审计与测试 | [x] | `cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`（exit 0）；`cargo audit` → 加载 1689 条公告、扫描 364 个 crate 依赖、0 漏洞（exit 0）；Windows `mz-core` 39、`mz-lan` lib 15、`lan_flow` 9、`mz-signaling` 5 unit + 5 session + 1 ws passed；`mz-win-core` 13/17 passed（`capture` 3 项与鼠标位置 1 项因当前 RDP 会话断开、无交互桌面导致 `BitBlt/GetCursorPos` 失败，属环境限制，会话活跃时此前 17/17 通过）；`cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过并重建 `mz-host`；Android `:app:testDebugUnitTest :app:assembleDebug` 成功（35 tests）；Debian `mz-core` 39、`mz-linux` 5 passed、`mz-linux` release 重建并更新 `/opt/mz-linux-test` |
| 端到端与文档证据 | [x] | 新 APK 安装到 `emulator-5554` 截取首页防诈骗横幅与「我的」防诈骗卡片/隐私与安全截图；`docs/screenshots/device-identity/verification.txt` 追加第八节；`docs/screenshots/index.html` 增加「T6.4/T6.5 安全评审、隐私说明与防诈骗提示」区块；`README.md`、`crates/mz-lan/README.md`、`crates/mz-linux/README.md`、`apps/android/README.md`、`docs/architecture.md`、`docs/protocol.md` 同步 |

**审计与验证结果：**

- 依赖审计（2026-12-24，Windows，cargo 1.100.1 / cargo-deny 0.22.3 / cargo-audit 0.23.0）：
  - `cargo deny check licenses advisories bans` 最终输出 `advisories ok, bans ok, licenses ok`，exit 0；
  - `cargo audit` 输出 `Loaded 1689 security advisories`、`Scanning Cargo.lock for vulnerabilities (364 crate dependencies)`，exit 0（无漏洞告警）；
  - 许可白名单新增 `IJG`（`jpeg-encoder 0.7.1` 的 `(MIT OR Apache-2.0) AND IJG`，需保留 IJG 致谢）与 `CDLA-Permissive-2.0`（`webpki-root-certs 1.0.12`，经 `rustls-platform-verifier 0.7.1` 供 hickory DoH 校验 CA 根证书；仅数据许可、无 copyleft），无 GPL/AGPL/SSPL。
- Android 防诈骗 UI 实测（2026-12-24，emulator-5554）：安装新 APK（`adb install -r`，`Success`）后首页显示「防诈骗提示」横幅（“公检法、客服、银行不会要求你开启远程控制或共享屏幕；凡要求转账、提供验证码、下载不明 App 的，请立即停止并拨打 96110。”）；切换到「我的」并向下滚动显示完整「防诈骗提示」三条要点卡片与「隐私与安全：端到端加密 · 本地保存身份/配对 · 不采集业务数据」；截图见 `android-antifraud-banner.png`、`android-antifraud-settings.png`。
- 文档与截图：`docs/security-review.md`、`docs/privacy.md` 新建；`deny.toml`、`THIRD_PARTY_LICENSES.md`、`.github/workflows/ci.yml`、`README.md`、`crates/mz-lan/README.md`、`crates/mz-linux/README.md`、`apps/android/README.md`、`docs/architecture.md`、`docs/protocol.md` 同步；`verification.txt` 第八节与 `index.html` 区块已追加。

下一步：T1.8 ACME 自动证书与部署、T3.4 多显示器/DPI、T3.6 隐私屏、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页；安全评审残余 M1–M5（TLS 默认化、跨连接密码限速、DPAPI/Keystore、`--auto-accept` 收敛、Linux DDNS 凭证接 keyring）与 DDNS 真实账号联调（L7）随后续阶段跟进。

### 10.20 执行记录：T3.11 被控端 DDNS 更新器（2026-12-24）

按 WBS T3.11 / ADR-0002 实现 `mz-ddns` 并接入 Windows/Linux 被控端：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| STUN 双栈探测 | [x] | `crates/mz-ddns/src/stun.rs`：RFC 5389 Binding Request/Response、`XOR-MAPPED-ADDRESS`/`MAPPED-ADDRESS` 解析、错误码/超时/重试、IPv4/IPv6 独立探测（`probe_dual_stack`，一失败不影响另一族）；事务 ID 由 `ring::SystemRandom` 生成；mock STUN 单测（IPv4/IPv6 解析、回环探测、错误/超时） |
| 配置与状态 | [x] | `config.rs`：`DdnsConfig` JSON（`deny_unknown_fields`）、TTL 强制 60–120 秒、默认 300 秒检查间隔、Cloudflare `zone_id`/DuckDNS `domains` 推导/RFC 2136 `zone`+`server`+`key_name`+算法校验、默认目录与状态文件路径；`state.rs`：状态文件（版本/provider/domain 校验、Unix 0600、原子替换）记录最近成功 IPv4/IPv6，重启后未变化不重复更新 |
| 凭证存储 | [x] | `secret.rs`：`SecretStore`、`MemorySecretStore`、`FileSecretStore`（0600）、Windows `DpapiSecretStore`（`CryptProtectData`/`CryptUnprotectData` 当前用户作用域，密文 Base64 存 `secrets.json`）；配置只存 `credential_name`；`mz-ddns set-secret` 从 stdin 读取密钥；单测覆盖 DPAPI 磁盘无明文/往返、0600 权限、空值拒绝 |
| 服务商 | [x] | `provider.rs`：Cloudflare（Bearer Token、按 type+name 查询、内容/TTL/proxied 一致则跳过、PUT 更新或 POST 创建）；DuckDNS（`/update?domains=&token=&ip=&ipv6=`，仅 `OK` 成功、变化才请求）；RFC 2136（hickory-proto `dnssec-ring`、TSIG hmac-sha256/384/512 签名 UPDATE、响应 TSIG+ID+opcode+rcode 验签，删除旧 RRset+新增变化地址族并保留另一族）；`reqwest 0.13.5`（`rustls-no-provider` + ring，不启用 aws-lc）；HTTP 错误 `without_url()` 去除 DuckDNS token URL |
| 调度与退避 | [x] | `updater.rs`：`DdnsUpdater::check_once`（探测→比较→凭证→更新→状态；服务商失败不推进状态）；`run_loop`（启动立即检查、默认 300s 周期、15s 本地默认路由出口检测变化立即触发、失败指数退避 30s→15min、watch 取消退出）；`backoff_delay` 单测 |
| 被控端与 CLI 接入 | [x] | `mz-ddns` CLI：`validate`/`once`/`run`/`set-secret`/`delete-secret`（`--config`/`--name`/`--store`）；`mz-host` 与 `mz-linux-host` 新增 `--ddns-config <file>`，启动打印 `DDNS 已启用: provider=... domain=... ttl=...s interval=...s 凭证=...`（不含密钥），退出时取消任务；新增 `crates/mz-ddns/README.md` |
| 测试与验证 | [x] | Windows `mz-ddns` 18 unit + 8 integration passed（Cloudflare A/AAAA 变更才更新/日志脱敏、DuckDNS、RFC 2136 TSIG 双向验签/错误密钥拒绝、TTL=1s 模拟 DNS 2 个 TTL 内解析生效、run_loop 取消、CLI 凭证往返、缺少凭证错误）；`cargo clippy -p mz-ddns -p mz-host --all-targets --release -- -D warnings` 通过；`mz-host`/`mz-ddns` release 重建并完成 CLI 冒烟；Debian `mz-ddns` 17 unit（无 Windows DPAPI 用例）+ 8 integration passed、`mz-linux` release 构建成功并更新 `/opt/mz-linux-test`；`cargo deny check licenses advisories bans` 三项通过、`cargo audit` 扫描 373 个依赖 0 漏洞 |
| 文档与验证记录 | [x] | `docs/screenshots/ddns/verification.txt` 新建；`README.md`、`docs/architecture.md`、`docs/privacy.md`、`docs/security-review.md`（§5.7、M5/L6/L7）、`THIRD_PARTY_LICENSES.md`、`crates/mz-ddns/README.md`、`docs/development-plan.md` 同步 |

**验证记录：**

- Windows（2026-12-24）：`cargo test -p mz-ddns --release -- --test-threads=1` → lib 18 passed、`ddns_flow` 8 passed（含 IPv4+IPv6 mock STUN 与 Cloudflare A/AAAA 更新、RFC 2136 TSIG 双向验签、TTL=1s 模拟 DNS 2 个 TTL 内解析到新地址）。
- Windows CLI 冒烟：`mz-ddns validate --config ...\t311\ddns-example.json` → `配置有效: provider=cloudflare domain=pc.example.com ttl=120s interval=300s credential=ddns:cloudflare:pc.example.com ...`；`'cli-secret-smoke' | mz-ddns set-secret --name smoke-test --store ...\t311\secrets.json` → `已保存凭证: smoke-test`，文件 `FILE_CONTAINS_PLAINTEXT=False`（DPAPI 密文）；`delete-secret` → `已删除凭证`；`mz-host --help` 显示 `--ddns-config ...（Cloudflare / DuckDNS / RFC 2136，凭证存 DPAPI）`。
- Debian（2026-12-24）：`cargo test -p mz-ddns --release -- --test-threads=1` → lib 17 passed + `ddns_flow` 8 passed；`cargo build -p mz-linux --release --bins` 成功并更新 `/opt/mz-linux-test/{mz-linux-host,mz-linux-controller,mz-ddns}`。
- 依赖审计：`cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`（exit 0）；`cargo audit` → `Loaded 1689 security advisories`、`Scanning Cargo.lock for vulnerabilities (373 crate dependencies)`，exit 0（0 漏洞）。
- 说明：真实 Cloudflare/DuckDNS 账号联调需要用户提供 API Token 与域名；当前以本地模拟 API（校验 Bearer/查询参数/JSON/TTL）完成协议级端到端验证，代码路径一致；Beta Gate 的 DDNS 验收项保留未勾选并已标注。

下一步：T3.4 多显示器/DPI、T3.6 隐私屏、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页、T1.6 部署文档；安全评审残余 M1–M5、DDNS/ACME 真实账号与域名联调（L7/L8）随后续阶段跟进。

### 10.21 执行记录：T1.8 ACME 自动证书与续期（2026-12-24）

按 WBS T1.8 实现 RFC 8555 ACME 客户端并接入直连 WSS 网关：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 新建 `mz-acme` crate | [x] | `config.rs`（JSON 配置、默认 Let's Encrypt 目录、HTTP-01 绑定 `0.0.0.0:80`、续期阈值 30 天/周期 12 小时、域名/通配符校验）；`jws.rs`（ES256 P-256 账户密钥 PKCS#8 PEM、RFC 7638 JWK thumbprint、flattened JWS、`Debug` 隐藏密钥）；`http01.rs`（`/.well-known/acme-challenge/<token>` 响应器，签发期间动态添加/移除 token）；`client.rs`（目录/nonce/newAccount/newOrder/HTTP-01 授权轮询/finalize/证书链下载、`badNonce` 重试、HTTP 错误去 URL）；`manager.rs`（`acme-account.json` 与 `direct-cert.pem`/`direct-key.pem` 原子写入及 Unix 0600、`x509-parser` 解析 notAfter、有效证书复用、临近过期/损坏自动重签、`run_renewal_loop`、`certificate_not_after`/`days_remaining`）；`bin/mz-acme.rs`（validate/issue/run） |
| 直连网关与证书链 | [x] | `mz-lan/src/tls.rs`：`DirectTlsIdentity::server_config` 改为发送完整 PEM 证书链（解析所有 CERTIFICATE 块，叶指纹仍为 SHA-256）；新增证书链加载/rustls 配置单测；`mz-lan/src/gateway.rs`：新增 `start_lan_gateway_tls_reloadable`（默认 30s 轮询证书/私钥文件变化并热重载 rustls 配置，失败保留旧证书；原 `start_lan_gateway_tls` 兼容）；`HostRuntime::start_direct` 使用可热重载入口 |
| 被控端接入 | [x] | `mz-lan-host` 与 `mz-host` 新增 `--acme-config <acme.json>`（需配合 `--direct`/`--direct-bind`，否则报错退出）：启动前 `ensure_certificate` 申请/复用并打印 `ACME 证书: 新签发/复用有效证书（域名 ...，剩余 N 天，目录 ...）`，后台运行 `run_renewal_loop` 退出时取消；无 ACME 配置时保持自签 + TOFU |
| 测试与验证 | [x] | Windows `mz-acme` 6 unit + 5 integration passed（mock ACME CA 逐请求验证 JWS ES256、实际 GET HTTP-01 响应校验 `token.thumbprint`、解析 CSR 并签发叶+中间证书链、链与私钥可构造 rustls ServerConfig、有效证书复用零请求、续期窗口重新签发且复用账户密钥、损坏证书重签、CLI validate、notAfter 解析）；`mz-lan` lib 17（新增证书链及热重载测试：新指纹连接成功/旧指纹失败）+ `lan_flow` 9 passed；`cargo clippy -p mz-acme -p mz-lan -p mz-host --all-targets --release -- -D warnings` 通过；`mz-acme`/`mz-lan`/`mz-host` release 重建并完成 CLI/参数冒烟；Debian `mz-acme` 6+5、`mz-lan` lib 17 + `lan_flow` 9 passed、`mz-lan` bins 重建与 CLI validate/help 冒烟通过；`cargo deny check licenses advisories bans` 三项通过、`cargo audit` 扫描 374 个依赖 0 漏洞 |
| 文档与验证记录 | [x] | `crates/mz-acme/README.md`、`docs/screenshots/acme/verification.txt` 新建；`THIRD_PARTY_LICENSES.md`（x509-parser/nom、rcgen feature、374 依赖审计）、`README.md`、`docs/architecture.md`、`docs/privacy.md`、`docs/security-review.md`（ACME 补充控制、M5/L8）、`crates/mz-lan/README.md`、`docs/development-plan.md` 同步 |

**验证记录：**

- Windows（2026-12-24）：`cargo test -p mz-acme --release -- --test-threads=1` → lib 6 passed + `acme_flow` 5 passed；`cargo test -p mz-lan --release gateway::tests` → `reloads_certificate_files_for_new_tls_connections` 通过；`mz-acme validate --config ...\t18\acme-example.json` → `配置有效: domains=pc.example.com directory=https://acme-v02.api.letsencrypt.org/directory challenge_bind=0.0.0.0:80 renew_before_days=30`；`mz-host --help` / `mz-lan-host --help` 均显示 `--acme-config`；`mz-lan-host --bind 127.0.0.1:0 --acme-config ...`（未加 `--direct`）→ `Error: --acme-config 需要与 --direct 或 --direct-bind 一起使用`。
- Debian（2026-12-24）：`mz-acme` lib 6 + integration 5 passed；`mz-lan` lib 17 + `lan_flow` 9 passed；`cargo build -p mz-lan --release --bins` 成功，`/opt/mz-linux-test/{mz-acme,mz-lan-host}` 已更新并完成 `validate`/`--help` 冒烟。
- 依赖审计：`cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`（exit 0）；`cargo audit` → `Loaded 1689 security advisories`、`Scanning Cargo.lock for vulnerabilities (374 crate dependencies)`，exit 0（0 漏洞）。
- 说明：真实 Let's Encrypt 签发需要用户提供可公网解析域名与 80 端口入站（T0.4 依赖的域名/账号仍待确认）；当前使用本地模拟 ACME CA 完成协议级端到端验证，Beta Gate 的域名直连/ACME 验收项保留未勾选并已标注。

下一步：T3.4 多显示器/DPI、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页、T1.6 部署文档；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8/L9）随后续阶段跟进。

### 10.22 执行记录：T3.6 Windows 隐私屏（2026-12-24）

按 WBS T3.6 实现 Windows 被控端隐私屏开关：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 隐私屏窗口与抓屏排除 | [x] | 新增 `crates/mz-win-core/src/privacy.rs`：`WindowsPrivacyScreen::start()` 在独立消息线程注册窗口类并创建 `WS_POPUP | WS_VISIBLE` + `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` 黑色背景置顶窗口，覆盖主显示器（`MonitorFromPoint(MONITOR_DEFAULTTOPRIMARY)` + `GetMonitorInfoW`，失败回退 `GetSystemMetrics`）；`SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` 从抓屏/录屏排除（失败仅 warn 并降级）；`WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`、`WM_SETCURSOR` 隐藏本地指针；`Drop` 发送 `WM_CLOSE` 销毁窗口并 `join` 线程、注销窗口类；`Debug` 只输出 hwnd |
| 被控端集成与开关 | [x] | `WindowsHostOptions.privacy_screen`（默认 `false`，`Debug` 输出该字段）；`crates/mz-win-core/src/host.rs`：DataChannel `OnOpen` 时若开启则启动隐私屏并记录 `隐私屏已开启`，启动失败 warn 并继续无隐私屏会话；会话结束/异常/任务取消时由 `Drop` 自动关闭（记录 `隐私屏已关闭`）；`mz-host` 新增 `--privacy-screen` 开关与帮助说明；`mz-win-core` 导出 `WindowsPrivacyScreen`；Linux 隐私屏（DPMS/遮罩）与多显示器扩展留待后续 |
| 测试与验证 | [x] | 新增单测 `privacy::tests::starts_and_stops_excluded_fullscreen_overlay`：`WindowsPrivacyScreen::start()` 创建后断言 `IsWindow`、`IsWindowVisible`、`GetWindowDisplayAffinity == WDA_EXCLUDEFROMCAPTURE`；`drop` 后轮询断言 `IsWindow == 0`（窗口已销毁、线程已退出）；Windows 当前无交互桌面（RDP 断开）仍可创建窗口并通过测试；`cargo test -p mz-win-core --release -- --test-threads=1 --skip capture::tests --skip mouse_move_updates_cursor_position` → **14 passed**（含隐私屏测试）；`cargo clippy -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过；`mz-host` release 重建，`--help` 显示 `[--privacy-screen]` 与说明；`docs/screenshots/privacy/verification.txt` 新建；README/architecture/privacy/security-review 同步 |
| 说明与限制 | [x] | 隐私屏为被控端本机开关（`--privacy-screen`），默认关闭；仅在 Windows 实现（WBS T3.6 属 Windows 被控端），Linux 隐私屏与多显示器 T3.4 待后续；`WDA_EXCLUDEFROMCAPTURE` 需 Windows 10 2004+；无交互桌面/某些旧系统下窗口创建或排除失败会记录告警并降级；未做真实显示器旁观/抓屏画面人工截图验证（当前 RDP 会话断开，无法 GDI 截屏），以窗口可见性/亲和性 API 断言与代码路径验证 |

**验证记录：**

- `cargo test -p mz-win-core --release -- --test-threads=1 --skip capture::tests --skip mouse_move_updates_cursor_position` → 14 passed（`privacy::tests::starts_and_stops_excluded_fullscreen_overlay` 通过）。
- `cargo clippy -p mz-win-core -p mz-host --all-targets --release -- -D warnings` → 通过；`mz-host --help` 含 `--privacy-screen 远端会话期间在主显示器显示隐私屏（本地黑屏、抓屏排除），会话结束自动关闭。`
- 文档：`docs/screenshots/privacy/verification.txt`、`docs/privacy.md`（隐私屏说明）、`docs/security-review.md`（T3.6 补充控制与 L9）、`docs/architecture.md`、`README.md`、`docs/development-plan.md` 同步。

下一步：T3.4 多显示器/DPI、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.23 执行记录：T1.6 部署文档（cloudflared + systemd/Docker + 健康检查）（2026-12-24）

按 WBS T1.6 补齐信令服务部署与运维材料：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 部署文档 | [x] | 重写 `infra/cloudflare/README.md`：Cloudflare Named Tunnel 边界（只承载信令、不经音视频/TURN）、构建安装、systemd 直接部署（动态用户/环境文件/cloudflared 专用用户与凭据路径）、Docker Compose 部署（回环端口映射、只读根文件系统、cap_drop、日志轮转）、`/healthz` 字段说明与监控建议、环境变量全表、边界与安全、`curl` 验证命令与故障排查、参考链接 |
| systemd / Docker 资产 | [x] | 新增 `infra/systemd/mz-signaling.service`（`DynamicUser=yes`、`ProtectSystem=strict`、`NoNewPrivileges`、`PrivateTmp`、`RestrictAddressFamilies=AF_INET AF_INET6`、`LimitNOFILE=4096`、`SIGTERM` 优雅退出）、`infra/systemd/cloudflared-mz.service`（`User=cloudflared`、`ExecStart=/usr/bin/cloudflared --no-autoupdate --config /etc/cloudflared/mz/config.yml tunnel run`）、`infra/docker/Dockerfile`（多阶段构建 `rust:1-bookworm` → `debian:bookworm-slim`，非 root UID 10001，内置 `HEALTHCHECK` `/healthz`）、`infra/docker/docker-compose.yml`（127.0.0.1:8080 映射、只读/降权、可选 TURN 环境变量）、`infra/scripts/healthcheck.sh`（校验 `status=="ok"`）、`.dockerignore` |
| 验证与文档 | [x] | Windows/Debian 构建 `mz-signaling` release 成功；本地启动后 `curl /healthz` 返回 HTTP 200 且 JSON `status=ok` 与 connections/online_devices/active_sessions/started_at_ms/server_time/version/protocol 字段；`curl` WebSocket 升级返回 `101 Switching Protocols`；Debian 执行 `infra/scripts/healthcheck.sh` 成功输出健康 JSON；`kill -TERM` 后进程优雅退出（exit 0，日志 `shutting down`）；`systemd-analyze verify` 对两个 unit 语法校验通过（仅提示测试机未安装 `/usr/local/bin/mz-signaling`、`/usr/bin/cloudflared` 与文件权限的世界可写提示）；Dockerfile/Compose 因本机与 Debian 均未安装 Docker/Podman，未做实际镜像构建，按语法与构建上下文人工复核；验证记录见 `docs/screenshots/deploy/verification.txt` |

**验证记录：**

- Windows（2026-12-24）：`cargo build -p mz-signaling --release` 成功；`SIGNAL_BIND=127.0.0.1:18080` 启动后 `curl -i /healthz` → `HTTP/1.1 200 OK`，JSON `{"active_sessions":0,"connections":0,"online_devices":0,"protocol":"0.1","server_time":...,"service":"mz-signaling","started_at_ms":...,"status":"ok","version":"0.1.0"}`；`curl` `/ws` 升级 → `HTTP/1.1 101 Switching Protocols`。
- Debian（2026-12-24）：`cargo build -p mz-signaling --release` 成功；`/healthz` 200 JSON；`sh infra/scripts/healthcheck.sh http://127.0.0.1:18081/healthz` 输出健康 JSON（exit 0）；`/ws` → `101 Switching Protocols`；`kill -TERM` 后 `wait` 退出码 `0`，日志含 `mz_signaling: shutting down`；`systemd-analyze verify infra/systemd/mz-signaling.service` 与 `cloudflared-mz.service` 均返回 0（测试机缺少二进制/文件权限提示，不影响语法结论）。
- 说明：Docker 镜像实际构建需在安装 Docker 的环境执行 `docker compose -f infra/docker/docker-compose.yml up -d --build`（本环境无 Docker/Podman，未执行）；真实 Cloudflare Named Tunnel 公网联调仍依赖 T0.4 的域名/账号。

下一步：T3.4 多显示器/DPI、T3.7 音频、T3.8 Windows Service/UAC、T3.9 文件传输、LX-8 Wayland、T4.5 Flutter FFI 诊断页；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.24 执行记录：T4.5 PC 连接体验与诊断页（Flutter Desktop 前端）（2026-12-24）

按 WBS T4.5 在 `apps/desktop` 完成设备码连接校验、动态历史记录与连接诊断 UI（当前仍为前端模拟数据，真实统计待 T4.2 Rust FFI）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 设备码/密码校验与错误提示 | [x] | `state/app_state.dart` 新增静态 `validateConnectInput(code, password)`：设备码 trim + 转大写后校验 `^[A-Z0-9-]{4,20}$`（空值提示 `请输入设备码（例如 MZ-8F3K-2Q）`，非法提示 `设备码格式无效：仅支持字母、数字与连字符（4–20 位）`），临时密码 trim 后必须为 6 位数字（空值/格式错误分别提示）；新增 `tryConnect(code, password)`：校验失败写入 `connectError` 并弹出 Toast `无法连接：...`，不进入握手；合法时规范化设备码、按 `recentDevices` 匹配设备名（未匹配用 `远端电脑`）并 `startConnect`；`clearConnectError()` 供输入修正；`pages/devices_page.dart` 连接按钮改为 `state.tryConnect(...)`，按钮下方显示红色图标 + 内联错误文案（不遮挡页面，失败仍停留在连接页） |
| 动态会话历史 | [x] | `AppState.history = List.of(historyEntries)` 作为可变列表；握手完成进入会话时记录 `_sessionStartedAt`；`disconnect()` 调用 `_recordHistory()` 在列表首部插入 `HistoryEntry`（`date: 刚刚`、`duration: N 分 SS 秒`、`latency: 当前 RTT ms`、`status: 已结束`，按设备名推断 `win/linux/mac`），超过 20 条截断；`pages/history_page.dart` 列表数据源由常量改为 `state.history`，筛选（全部/Windows/Linux/macOS）与重连入口保持可用 |
| 会话诊断数据模型与统计模拟 | [x] | 新建 `state/session_diagnostics.dart`：`SessionDiagnostics` 含 `rttMs/bitrateKbps/fps/lossPercent/path/transport/localCandidate/remoteCandidate/ipFamily/codec/resolution/reconnectCount/signalReachable/encrypted/iceGatheringDone/natType`，提供 `preview`（P2P 直连、12 ms、4200 kbps、60 fps、0% 丢包、H.264 · 硬件解码、1920×1080、IPv4 + IPv6 双栈、本地/远端候选、NAT 类型）与 `isP2p`/`copyWith`；`tips` 生成 6 条排查建议（信令连通、ICE 候选、P2P/TURN 路径、延迟阈值 30/80 ms、丢包阈值 1%、端到端加密）；`AppState._startDiagnostics()` 进入会话时启动 1 秒 `Timer.periodic` 确定性模拟 RTT（10–14 ms）、码率（4200–4680 kbps）、fps（59/60）、丢包（0–0.2%）并 `notifyListeners()`；断开/重新连接/`dispose` 时取消定时器 |
| 诊断面板与入口 | [x] | 新建 `widgets/diagnostics_panel.dart`：`SessionDiagnosticsPanel`（`ListenableBuilder` 监听状态，标题「连接诊断」+ 设备名/设备码，路径/RTT/kbps/fps/丢包 chips，路径·传输、分辨率·fps、编解码、IP 族、本地候选、远端候选、NAT 类型、重连次数、端到端加密明细行，「排查建议」列表含通过/告警图标）；`showDiagnosticsDialog(context, state)` 以 440 宽弹窗展示；`pages/session_page.dart` 顶部状态条改为动态 `diagnostics.path`/`rttMs`/`resolution · fps`，底部工具栏新增「诊断」按钮（`Icons.monitor_heart_outlined`），`diagnosticsOpen` 时右上角 340 宽浮动面板并可关闭；`pages/devices_page.dart`「查看连接诊断」改用弹窗 |
| 测试与验证 | [x] | `test/widget_test.dart` 保留原有 2 项，新增 `设备码/密码校验错误提示，合法输入进入会话并打开诊断与历史记录`（非法设备码+短密码 → 内联错误且不进入握手；合法输入 3 秒进入会话显示 `P2P 直连`；点「诊断」展示连接诊断/排查建议/`DTLS-SRTP 已启用`/H.264；关闭后断开 → 历史记录新增「刚刚」）与 `连接页可打开连接诊断弹窗`（点击「查看连接诊断」展示 NAT 类型与候选地址并关闭）；`flutter analyze` → `No issues found!`；`flutter test` → 4/4 passed；`flutter build windows --debug` 因本机 Flutter 未识别 Visual Studio 工具链失败（见下） |
| 说明与边界 | [x] | 诊断统计与历史记录当前均为 Flutter 前端模拟数据（`SessionDiagnostics.preview` + 1 秒模拟波动；历史仅保存在内存，应用重启恢复演示条目，不写入磁盘、不上传），连接、画面与输入同样尚未接 Rust 后端；真实 RTT/码率/路径/候选/NAT 需在 T4.2 通过 `flutter_rust_bridge` 接入 `session.stats`/WebRTC 统计后替换；`flutter build windows --debug` 在本机报 `Unable to find suitable Visual Studio toolchain. Please run flutter doctor for more details.`（环境/工具链识别限制，非本次代码错误），未生成 Windows 桌面包；当前 RDP 会话断开无法截取运行截图，界面行为由 widget 测试断言覆盖；Linux 桌面包构建未在当前 Windows 环境验证 |

**验证记录：**

- Windows（2026-12-24，`apps/desktop`，Flutter SDK `C:\flutter`）：
  - `flutter analyze` → `No issues found!`（exit 0）；
  - `flutter test` → `00:01 +4: All tests passed!`（exit 0，含原有 2 项与新增连接校验/诊断/历史 2 项）；
  - `flutter build windows --debug` → `Unable to find suitable Visual Studio toolchain. Please run flutter doctor for more details.`（未构建，环境限制）。
- 验证记录文件：`docs/screenshots/desktop/verification.txt` 新建。
- 文档同步：`apps/desktop/README.md`（已实现界面、目录结构、验证与 FFI 边界）、`README.md`（开发状态 T4.5、PC 前端状态与限制说明）、`docs/privacy.md`（PC 端会话历史与诊断数据仅内存/不上传）、`docs/development-plan.md` 本文档。

下一步：T3.4 多显示器/DPI、T3.7 音频（WASAPI loopback + Opus）、T3.8 Windows Service（SYSTEM）+ 会话内 Agent/UAC、T3.9 文件传输、LX-8 Wayland、T4.2–T4.4 Rust FFI/纹理渲染/输入接入、T4.6/T4.7 多屏与域名直连 UI；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.25 执行记录：T3.4 Windows 多显示器与 DPI 缩放（2026-12-24）

按 WBS T3.4 为 Windows 被控端实现多显示器枚举/选择与 Per-Monitor V2 DPI 感知：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 显示器枚举与 DPI | [x] | 新增 `crates/mz-win-core/src/display.rs`：`ensure_process_dpi_awareness()` 优先 `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`（失败回退 `SetProcessDPIAware`，`Once` 幂等）；`enumerate_monitors()` 经 `EnumDisplayMonitors` + `GetMonitorInfoW(MONITORINFOEXW)` 枚举物理显示器，读取 `rcMonitor`、主显示器标记、`szDevice`、`EnumDisplayDevicesW` 友好名称与 `GetDpiForMonitor(MDT_EFFECTIVE_DPI)` DPI，按“主显示器优先 + 虚拟桌面位置 + 设备名”稳定排序并分配 `#1` 起始编号；`MonitorInfo` 提供 `rect()/center()/scale_percent()/summary()`（含 `#编号 名称 (设备) 宽x高 @ (x,y) [主显示器] DPI 120 (125%)`）；`MonitorSelector::{Primary,Index}` 支持 `primary`/`1`/`#2` 解析与越界报错（列出当前可用显示器，编号使用 `saturating_add` 防溢出） |
| 捕获按所选显示器 | [x] | `capture.rs`：`WindowsScreen::new()` 默认捕获主显示器；新增 `WindowsScreen::new_for_monitor(&MonitorSelector)` 与 `monitor()`；WGC 以显示器中心点 `MonitorFromPoint(..., MONITOR_DEFAULTTONEAREST)` 取得目标显示器句柄并 `CreateForMonitor`（失败信息含显示器摘要），GDI 回退 `BitBlt` 使用目标显示器 `left/top` 源坐标与显示器尺寸；捕获尺寸与 `hello` 宽度/高度保持所选显示器物理像素 |
| 输入坐标映射与 DPI | [x] | `input.rs`：`WindowsInput::new_for_monitor(&MonitorInfo)` 记录目标显示器矩形与虚拟桌面范围（`SM_X/Y/CX/CYVIRTUALSCREEN`）；`MouseMove` 使用 `MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`，归一化坐标先映射为目标显示器物理像素（支持高 DPI 物理像素与虚拟桌面负坐标副屏），再换算为虚拟桌面 `SendInput` 绝对坐标；`normalize_to_virtual` 纯函数支持单屏/右副屏/负坐标副屏单测 |
| 隐私屏适配所选显示器 | [x] | `privacy.rs`：新增 `WindowsPrivacyScreen::start_on_rect(left, top, width, height)`，`start()` 使用主显示器矩形（解析失败回退原 `MonitorFromPoint`）；`host.rs` 会话开启隐私屏时传入所选显示器 `rect()`，确保捕获副屏时本地遮盖与抓屏排除覆盖同一显示器 |
| 被控端接入与 CLI | [x] | `WindowsHostOptions` 新增 `monitor: MonitorSelector`（默认 `Primary`，`Debug` 输出、密码仍脱敏）；`WindowsHostHandle::start` 以所选显示器初始化捕获与输入；`serve_loop` 日志包含 `monitor` 摘要与 `dpi/scale`；`mz-host` 新增 `--list-monitors`（打印编号/名称/分辨率/位置/主显示器/DPI 后退出）与 `--monitor primary|编号`（解析失败或越界启动前报错并列出可用显示器）；启动时打印 `目标显示器: ...`；`--privacy-screen` 说明更新为所选显示器；`Cargo.toml` 为 `windows-sys` 增加 `Win32_UI_HiDpi` feature（无新增外部依赖） |
| 测试与验证 | [x] | Windows `mz-win-core` 非截屏测试 **20 passed**（新增 6 项：`parses_monitor_selector`、`selects_primary_and_indexed_monitors`（含 144 DPI→150% 与越界错误）、`computes_scale_percentage_from_dpi`、`enumerates_monitors_with_valid_geometry`、`normalizes_mouse_to_selected_monitor_on_virtual_desktop`、`starts_excluded_overlay_on_requested_rect`，并更新 `default_options`/`options_debug` 断言）；`invalid_monitor_selector_reports_available_monitors` 单独通过（验证越界错误列出当前显示器设备名）；`cargo clippy -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过；`mz-host --release` 重建成功；`--list-monitors`、`--help`、`--monitor 99`、`--monitor abc` 与 `--monitor 1` 启动冒烟通过（当前环境为断开的 RDP 单虚拟屏 `WinDisc 2300x1080 @ DPI 120 (125%)`，WGC 不可用时回退 GDI，`目标显示器` 与 `monitor=` 日志一致） |
| 说明与限制 | [x] | 当前验证环境仅 1 台显示器（`WinDisc 2300x1080 DPI 120`），多显示器布局/DPI/输入映射以合成双屏（1920×1080 主屏 + 2560×1440 150% 副屏、右/左副屏虚拟桌面坐标）单测覆盖；真实多显示器/高 DPI 桌面跨屏抓屏与输入需在物理多屏或连接中的桌面会话人工验证（L10）；断开的 RDP 会话下 `capture` 3 项截屏测试仍因 `BitBlt 截屏失败` 失败（无交互桌面，环境限制，同 T3.6）；显示器选择在启动时生效，会话中切换显示器与主控多屏 UI（T4.6）待后续；T3.4 属 Windows 被控端，Linux 多显示器不在本任务范围 |

**验证记录：**

- Windows（2026-12-24）：
  - `cargo test -p mz-win-core --release -- --test-threads=1 --skip capture::tests --skip mouse_move_updates_cursor_position` → `20 passed; 0 failed; 5 filtered out`；
  - `cargo test -p mz-win-core --release invalid_monitor_selector` → `1 passed`（错误消息包含 `显示器编号 #0 不存在` 防溢出修复后的可用显示器摘要，测试断言包含当前显示器设备名）；
  - `cargo clippy -p mz-win-core -p mz-host --all-targets --release -- -D warnings` → 通过；
  - `cargo build -p mz-host --release` → 成功；
  - `mz-host.exe --list-monitors` → `检测到 1 台显示器（使用 --monitor primary 或编号选择）:` / `#1 显示器 (WinDisc) 2300x1080 @ (0,0) [主显示器] DPI 120 (125%)`（exit 0）；
  - `mz-host.exe --monitor 99 --bind 127.0.0.1:0 --password 123456` → exit 1，`Error: 选择显示器失败 ... 显示器编号 #99 不存在（当前可用: #1 显示器 (WinDisc) 2300x1080 @ (0,0) [主显示器] DPI 120 (125%)）`；`--monitor abc` → exit 1，`Error: 无效的显示器选择 \`abc\`（使用 primary 或编号，例如 2）`；
  - `mz-host.exe --monitor 1 --bind 127.0.0.1:18083 --password 123456 --auto-accept` 启动冒烟 4 秒：`Windows.Graphics.Capture 初始化失败，回退 GDI 截屏 ... Could not capture the given monitor. (0x80070057)` → `屏幕捕获后端: GDI BitBlt monitor=#1 显示器 (WinDisc) 2300x1080 @ (0,0) [主显示器] DPI 120 (125%) width=2300 height=1080` → stdout `目标显示器: #1 显示器 (WinDisc) 2300x1080 @ (0,0) [主显示器] DPI 120 (125%)` → `Windows 被控端就绪 ... monitor=#1 ... screen="2300x1080" capture="gdi"`（随后脚本终止进程）；
  - `capture::tests` 完整运行：`invalid_monitor_selector_reports_available_monitors` passed，`captures_screen_with_preferred_backend` / `captures_screen_and_encodes_jpeg` / `gdi_fallback_backend_still_captures` 失败于 `BitBlt 截屏失败`（当前 RDP 会话断开无交互桌面，环境限制）。
- Debian：T3.4 为 Windows 专用实现，未改动 Linux 端代码，无需 Debian 验证。
- 验证记录文件：`docs/screenshots/multimonitor/verification.txt` 新建。
- 文档同步：`README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.9 与 L9/L10 说明）、`docs/architecture.md`、`docs/development-plan.md` 本文档。

下一步：T3.7 音频（WASAPI loopback + Opus）、T3.8 Windows Service（SYSTEM）+ 会话内 Agent/UAC、T3.9 文件传输、LX-8 Wayland、T4.2–T4.4 Rust FFI/纹理渲染/输入接入、T4.6/T4.7 多屏切换与域名直连 UI；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.26 执行记录：T3.9 文件传输后端（64KB 分块、断点续传、SHA-256 校验）（2026-12-24）

按 WBS T3.9 在 `mz-core` / `mz-lan` / `mz-win-core` / `mz-host` 实现文件传输后端（独立 `file` DataChannel + 断点续传）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 协议与校验（`mz-core`） | [x] | 新增 `crates/mz-core/src/file.rs`：`FILE_CHUNK_SIZE = 64 KiB`、`MAX_FILE_ID_LEN = 64`、`MAX_FILE_NAME_BYTES = 255`、`DEFAULT_MAX_FILE_SIZE = 4 GiB`；`validate_file_id`（ASCII 字母/数字/`-`/`_`/`.`）、`sanitize_file_name`（拒绝空/首尾空白或点、控制字符、`/`、`\`、`<`、`>`、`:`、`"`、`\|`、`?`、`*`、`.`/`..`、Windows 保留名 CON/PRN/AUX/NUL/COM1–9/LPT1–9）、`validate_sha256`（64 位十六进制并小写规范化）、`validate_file_offer`、`partial_file_name`（`.mz-<sha256 前 32 位>.part`）；二进制分块 `encode_file_chunk`/`decode_file_chunk`（`[4B id_len BE][id UTF-8][4B seq BE][payload ≤ 64KB]`）；`sha256_hex`/`sha256_file` 流式计算；`stream.rs` 的 `ControlMessage` 新增 `FileOffer {id,name,size,sha256}`、`FileAccept {id,offset}`、`FileReject {id,reason}`、`FileComplete {id}`、`FileResult {id,ok,reason?}` 及 `kind()`；`FileOffer` 的 `Debug` 将文件名脱敏为 `<redacted>` |
| `file` DataChannel 与 SCTP 配置（`mz-lan`） | [x] | `webrtc_lan.rs`：`SettingEngineBuilder` 将 SCTP 最大消息尺寸设为 256KB（容纳 64KB 载荷 + 分块头）、`PeerConnectionBuilder::with_data_channel_send_buffer_limit(4 MiB)` 提供发送背压；`LanOfferer` 在 `control` 后创建有序可靠的 `file` DataChannel 并暴露 `file()`；`LanAnswerer` 按 `label` 路由通道（`wait_data_channel` 只返回 `control`，暂存 `file` 为 `pending_file`），新增 `take_file_channel`/`wait_file_channel`/`take_channel_receiver`；`ControllerSession.file_channel` 暴露主控 `file` 通道；`HostSession` 暴露 `take_file_channel`/`wait_file_channel`/`take_channel_receiver`；保持对 Android 等仅创建 `control` 通道主控的兼容 |
| 接收端 `FileReceiver` | [x] | 新增 `crates/mz-lan/src/file_transfer.rs`：`FileReceiveConfig { output_dir, max_file_size }`（`new` 创建并 canonicalize 目录、`with_max_file_size`）；`FileReceiver::{new, output_dir, is_active, progress, on_control, on_chunk}` 状态机：`FileOffer` 校验 id/文件名/哈希与大小上限、拒绝同目录冲突/符号链接/非普通文件、若目标已存在且内容一致则回复 `offset=size`（幂等）、检查内容哈希分片文件并截断不完整尾块后回复 `FileAccept { id, offset }`（64KB 对齐，跨会话断点续传）；`on_chunk` 校验分块格式/文件 ID/序号/长度（非末块必须 64KB、末块精确到 size），顺序写入临时分片；收齐后校验大小与 SHA-256、原子重命名为最终文件名并回复 `FileResult { ok: true }`；错误返回 `invalid_chunk`/`sequence_error`/`size_mismatch`/`hash_mismatch`/`io_error`/`unknown_file`；保留最近 16 条结果以重发重复 `FileComplete` 的结果；同一时刻仅一个进行中传输（其余 `busy`） |
| 发送端 `send_file` | [x] | `send_file(control, file_channel, path, file_id, limit)`：校验文件 ID/普通文件/UTF-8 文件名，流式 SHA-256 与大小，等待/检查两个通道打开（`ready_state()` 或 `OnOpen`），发送 `FileOffer` 并等待 `FileReject`/`FileAccept`，按 `offset`（必须为 64KB 对齐或等于 size）定位文件并逐块发送 64KB 分块（`file` 通道），发送 `FileComplete` 后等待匹配 `FileResult`，返回 `FileSendReport { id, name, size, sha256, resumed_from, chunks_sent }`；整体受 `limit` 超时约束 |
| Windows 被控端接入 | [x] | `WindowsHostOptions.file_transfer_dir: Option<PathBuf>`（默认 `None` 关闭，`Debug` 输出）；`host.rs` 会话启动时按需创建 `FileReceiver`，通过 `session.take_file_channel()` 或后台任务从 `take_channel_receiver()` 等待 `file` 通道（不阻塞未创建 `file` 通道的主控），`tokio::select!` 同时轮询 `control`/`file` 通道：`FileOffer`/`FileComplete` 等经 `HostMessageReply.file_control` 交给 `FileReceiver`，分块经 `on_chunk` 处理并回发 `FileAccept`/`FileResult`；未启用时对 `FileOffer` 回复 `FileReject{reason:"file_transfer_disabled"}`；日志仅记录消息类型/大小/原因，不记录文件名/本地绝对路径；`mz-host` 新增 `--file-dir <目录>` 与帮助/启动打印，默认关闭 |
| 测试与验证 | [x] | Windows `mz-core` **47 passed**（新增 `file::tests` 7 项 + `stream` 文件消息/脱敏测试）；`mz-lan` lib **22 passed**（新增 `file_transfer::tests` 5 项：分块组装/SHA-256、跨会话续传与尾块截断、完整分片与零字节文件、路径穿越/保留名/冲突/超限/busy/非法 ID、序号/长度/哈希错误与未知文件）；新增 `tests/file_transfer_flow.rs` **2 passed**（真实 WebRTC `control`+`file` DataChannel 发送 3×64KB+12345 字节文件、4 块与 SHA-256；预置 2 块+99 字节分片后跨会话从 offset=131072 续传 2 块并校验）；`lan_flow` 9 passed 回归；`mz-win-core` 21 passed（新增 `file_control_messages_are_forwarded_to_file_receiver`）+ 越界显示器测试 1 passed；`cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过；`mz-host --release` 重建成功，`--help` 含 `--file-dir`，`--file-dir <临时目录>` 启动冒烟打印 `文件接收目录: ...`；Debian `mz-core` 47、`mz-lan` lib 22 + `file_transfer_flow` 2 + `lan_flow` 9 passed（Debian 工具链未安装 clippy 组件） |
| 说明与限制 | [x] | 本轮完成协议与后端（接收状态机、发送 helper、Windows 被控端 `--file-dir` 接收）；Android/Flutter Desktop 文件面板 UI、Linux 被控端（`mz-linux-host`）与 Rust CLI 发送入口尚未接入（后续复用 `mz_lan::send_file`/`FileReceiver`）；Windows 被控端需显式 `--file-dir` 才接收文件，默认关闭；当前验证环境为断开连接的 RDP 会话，Windows 被控端首帧 GDI 截屏失败无法完成真实主控端会话端到端文件传输，因此端到端验证以 `mz-lan` 真实 WebRTC DataChannel 集成测试覆盖（Windows 与 Debian 均通过）；未实现逐文件确认弹窗、磁盘空间预检与病毒扫描，仅支持单传输串行，超大文件/长时间传输未做压力测试；残余风险记入 `docs/security-review.md` §6 L11 |

**验证记录：**

- Windows（2026-12-24）：
  - `cargo test -p mz-core --release -- --test-threads=1` → `47 passed; 0 failed`；
  - `cargo test -p mz-lan --release --lib -- --test-threads=1` → `22 passed; 0 failed`；
  - `cargo test -p mz-lan --release --test file_transfer_flow -- --test-threads=1` → `2 passed`（`sends_file_in_64k_chunks_and_verifies_hash`、`resumes_partial_file_across_sessions`）；
  - `cargo test -p mz-lan --release --test lan_flow -- --test-threads=1` → `9 passed`；
  - `cargo test -p mz-win-core --release -- --test-threads=1 --skip capture::tests --skip mouse_move_updates_cursor_position` → `21 passed; 5 filtered out`；
  - `cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` → 通过；
  - `cargo build -p mz-host --release` → 成功；`mz-host.exe --help` 含 `--file-dir 启用文件接收并保存到指定目录（默认关闭；64KB 分块、SHA-256 校验、跨会话断点续传；文件名经校验且拒绝覆盖不同内容文件）。`；`mz-host.exe --bind 127.0.0.1:18084 --password 123456 --auto-accept --file-dir <临时目录>` 启动 3 秒冒烟输出 `文件接收目录: ...` 后由脚本终止。
- Debian（2026-12-24，10.0.0.108）：同步 `crates`/`server`/`Cargo.toml`/`Cargo.lock` 后 `mz-core` 47 passed、`mz-lan` lib 22 passed、`file_transfer_flow` 2 passed、`lan_flow` 9 passed；`cargo clippy` 因该工具链未安装 clippy 组件未运行。
- 验证记录文件：`docs/screenshots/file-transfer/verification.txt` 新建。
- 文档同步：`docs/protocol.md`、`docs/architecture.md`、`docs/privacy.md`、`docs/security-review.md`（§5.11、E1、L11）、`crates/mz-lan/README.md`、`README.md`、`docs/development-plan.md` 本文档。

下一步：T3.7 音频（WASAPI loopback + Opus）、T3.8 Windows Service（SYSTEM）+ 会话内 Agent/UAC、LX-8 Wayland、T4.2–T4.4 Rust FFI/纹理渲染/输入接入、T4.6/T4.7 多屏切换与域名直连 UI、文件传输后续（Android/桌面文件面板、Linux 被控端复用 `FileReceiver`、逐文件确认/进度 UI）；安全评审残余 M1–M5/L11 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.27 执行记录：T3.7 系统音频后端（WASAPI loopback + Opus + WebRTC Audio Track）（2026-12-24）

按 10.26 的下一步实现 T3.7 音频后端：Windows 被控端采集系统播放、纯 Rust Opus 编解码、WebRTC 音频轨协商与测试；Android/Flutter/Linux 播放端留待后续：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| PCM 转换与 Opus 编解码（`mz-core`） | [x] | `Cargo.toml` 新增纯 Rust `opus-pure = "0.2.7"`（BSD-3-Clause，零传递依赖、无 C/系统库构建依赖）；新增 `crates/mz-core/src/audio.rs` 并导出 `audio` 模块：常量 `OPUS_SAMPLE_RATE=48000`/`OPUS_CHANNELS=2`/`OPUS_FRAME_MS=20`/`OPUS_FRAME_SAMPLES=960`/`OPUS_FRAME_PCM_SAMPLES=1920`/`DEFAULT_AUDIO_BITRATE_BPS=96000`（16–128 kbps 限制）；`PcmSampleFormat::{F32Le,I16Le}`；`AudioPcmConverter`（8–192 kHz、1–8 声道、任意字节切分/跨帧余量、单声道复制/双声道直通/多声道奇偶平均降混、非 48 kHz 流式线性重采样、48 kHz 直接量化、按 960 样本/声道切 20ms 立体声 i16 帧、非有限浮点钳位）；`OpusAudioEncoder`（48 kHz 双声道 `Application::Audio`、complexity=5、`encode_frame` 严格校验 1920 样本）；`OpusAudioDecoder`（拒绝空包/超过 `MAX_PACKET_BYTES`，输出 1920 i16） |
| 视频/音频轨协商与发送（`mz-lan`） | [x] | `webrtc_lan.rs`：`build_lan_peer(want_incoming_channel, enable_video, enable_audio, initial_video_bitrate)` 在启用视频或音频时创建默认媒体引擎（含 `audio/opus` 48 kHz 双声道）与默认拦截器，仅视频时保留 GCC/Twcc/Pacer/KeyframeObserver；`LanAnswerer` 新增 `new_with_audio()`、`new_with_video_and_audio(initial_bitrate)`、内部 `new_with_tracks`、`has_audio()`、`audio_sender()` 与 `AudioSampleSender::write_opus(data, duration)`（`TrackLocalStaticSample`，`audio/opus`、48000 Hz、2 声道、`minptime=10;useinbandfec=1`、track label `screen-audio`，video 先于 audio 添加）；`LanOfferer` 新增 `new_with_audio()`、`new_with_media(enable_video, enable_audio)`（按需 recvonly Video/Audio transceiver）与 `take_media_tracks()`（`take_video_tracks()` 保留别名）；`HostRuntime::accept_session_with_media` / `accept_incoming_with_media` 按 offer 是否含 `m=video`/`m=audio` 选择 answerer 组合（既有方法保持 audio=false）；`HostSession::has_audio`/`audio_sender`；`connect_session_with_media` 与 `ControllerSession::take_media_tracks`；`lib.rs` 导出 `AudioSampleSender`/`connect_session_with_media` |
| Windows WASAPI loopback 采集（`mz-win-core`） | [x] | `Cargo.toml` 为 `windows 0.62.2` 启用 `Win32_Media_Audio` 与 `Win32_System_Com_StructuredStorage`（同一 crate）；新增 `crates/mz-win-core/src/audio.rs`：`AudioStreamFormat { sample_rate, channels, bits_per_sample, block_align, is_float }`（`bytes_per_frame`/`sample_format`/`to_pcm_converter`）；`parse_wave_format`/`parse_mix_format` 支持 16 位 PCM、32 位 IEEE 浮点与 `WAVE_FORMAT_EXTENSIBLE` PCM/IEEE_FLOAT 子格式 GUID，拒绝其他标签/24 位 PCM/64 位浮点/非法声道/采样率/block_align；`WindowsAudioLoopback::start()` 独立线程 COM MTA → `IMMDeviceEnumerator` → 默认渲染端点 `eRender/eConsole` → `IAudioClient::GetMixFormat`（`CoTaskMemFree`）→ 共享模式 `AUDCLNT_STREAMFLAGS_LOOPBACK` 1 秒缓冲 → `GetService::<IAudioCaptureClient>` → `Start`；10ms 轮询 `GetNextPacketSize`/`GetBuffer`/`ReleaseBuffer`，`AUDCLNT_BUFFERFLAGS_SILENT`/空指针补零；原始 PCM 经 64 块有界 tokio 通道（满则丢弃告警，单块上限 1 秒）；`Drop` 置停止位、join 线程后 `CoUninitialize`；初始化失败同步返回明确错误（无端点 `0x80070490`） |
| Windows 被控端与 CLI 接入 | [x] | `WindowsHostOptions.audio: bool`（默认 `false`、`Debug` 输出）；`serve_loop` 改用 `accept_session_with_media(24h, true, options.audio, initial_video_bitrate)`；会话内 `options.audio` 且协商到 `AudioSampleSender` 时，在控制 DataChannel `OnOpen` 后启动 `run_audio_pipeline`（`spawn_blocking(WindowsAudioLoopback::start)` → `to_pcm_converter` → `OpusAudioEncoder(96000)` → 每 20ms 帧 `write_opus`）；WASAPI 启动失败/无端点仅 `warn` 不影响画面会话；`AudioPipelineHandle` 正常结束通过 watch 取消并 2 秒超时等待、异常 Drop 取消/中止；`lib.rs` 导出 `AudioStreamFormat`/`WindowsAudioLoopback`；`mz-host` 新增 `--audio`、帮助与启动打印（默认关闭） |
| 测试与验证 | [x] | Windows `mz-core` **55 passed**（新增 `audio::tests` 8 项：48k f32 切分、单声道上混、多声道降混、44.1k 流式重采样、非法配置、Opus 正弦编解码可听、码率限制/非法帧、静音包）；`mz-lan` lib **22 passed**、新增 `tests/audio_flow.rs` **2 passed**（真实 WebRTC 音频轨端到端发送/解码非静音 + 视频与音频同时协商与双轨接收）、`file_transfer_flow` 2 passed、`lan_flow` 9 passed；`mz-win-core` 音频 `audio::tests` **4 passed**（含 `loopback_start_returns_format_or_clear_device_error` 明确输出 `未找到默认音频输出端点 ... 0x80070490`），跳过 RDP 环境用例后 **25 passed / 5 filtered out**（完整运行 26 passed / 4 failed 均为断开的 RDP 下截屏/光标环境限制）；4 个 crate clippy `-D warnings` 通过；`mz-host` 重建成功，`--help` 含 `--audio`，`--audio` 启动冒烟打印 `系统音频: 已启用（WASAPI loopback → Opus 音频轨，主控需协商音频轨）`；Debian `mz-core` 55 passed、`mz-lan` lib 22 + `audio_flow` 2 + `file_transfer_flow` 2 + `lan_flow` 9 passed（Debian 工具链无 clippy）；`cargo deny check licenses advisories bans` 为 `advisories ok, bans ok, licenses ok`，`cargo audit` 扫描 **375** 个依赖 0 漏洞（`opus-pure` BSD-3-Clause 已登记） |
| 说明与限制 | [x] | 本轮完成音频协议/编解码/WebRTC 音频轨与 Windows 被控端 WASAPI loopback 接入（`--audio` 默认关闭）；Android/Flutter Desktop/Linux 主控端音频轨接收、Opus 解码播放与音频开关 UI 尚未接入；当前环境为断开的 RDP 会话且无默认音频输出端点，真实 WASAPI loopback 采集、`mz-host --audio` 真实主控会话端到端与音画同步未验证（格式解析/错误路径单测、`mz-lan` 真实 WebRTC 音频轨集成测试覆盖编解码与传输，Windows/Debian 均通过）；未实现音频设备选择、音量控制、麦克风采集与静音控制消息；Opus 未启用 in-band FEC/DTX 与自适应码率，弱网/长时间/音画同步未压测；残余风险见 `docs/security-review.md` §6 L12 |

**验证记录：**

- Windows（2026-12-24，cargo 1.100.1，dev profile）：
  - `cargo test -p mz-core --lib` → `55 passed; 0 failed`；
  - `cargo test -p mz-lan` → lib `22 passed`、`audio_flow` `2 passed`、`file_transfer_flow` `2 passed`、`lan_flow` `9 passed`；
  - `cargo test -p mz-win-core --lib audio:: -- --nocapture` → `4 passed`（`loopback_start` 输出 `未找到默认音频输出端点（WASAPI loopback 不可用）: 找不到元素。 (0x80070490)`）；
  - `cargo test -p mz-win-core --lib -- --skip capture::tests --skip mouse_move_updates_cursor_position` → `25 passed; 5 filtered out`（完整运行 26 passed / 4 failed 为 RDP 断开环境限制）；
  - `cargo clippy -p mz-core -p mz-lan -p mz-win-core --all-targets -- -D warnings` 与 `cargo clippy -p mz-host --all-targets -- -D warnings` → 通过；
  - `cargo build -p mz-host` → 成功；`mz-host.exe --help` 含 `--audio 启用系统声音采集：WASAPI loopback 采集默认播放设备（48kHz 立体声 Opus 20ms，96kbps）经 WebRTC 音频轨发送（默认关闭；需要 Windows 默认音频输出端点）。`；`mz-host.exe --bind 127.0.0.1:0 --password 123456 --auto-accept --device-id MZ-AUDIO-SMOKE --audio` 启动 4 秒冒烟输出 `系统音频: 已启用（WASAPI loopback → Opus 音频轨，主控需协商音频轨）` 后由脚本终止。
- Debian（2026-12-24，10.0.0.108，rustc/cargo 1.100.1）：同步 `Cargo.toml`/`Cargo.lock`/`crates`/`server` 后 `mz-core` 55 passed、`mz-lan` lib 22 passed、`audio_flow` 2 passed、`file_transfer_flow` 2 passed、`lan_flow` 9 passed；`opus-pure v0.2.7` 从镜像下载并纯 Rust 编译成功；该机工具链未安装 clippy 组件。
- 许可与漏洞：`cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`（exit 0）；`cargo audit` → 375 个 crate 依赖、0 漏洞（exit 0）；`THIRD_PARTY_LICENSES.md` 新增 `opus-pure 0.2.7`（BSD-3-Clause）与 T3.7 补充记录。
- 验证记录文件：`docs/screenshots/audio/verification.txt` 新建。
- 文档同步：`docs/protocol.md`（§4.3）、`docs/architecture.md`（§4.1/§4.4/依赖数）、`docs/privacy.md`（§1/§2/§3/§4/§6/§8）、`docs/security-review.md`（§5.12、L12、检查表）、`crates/mz-lan/README.md`、`README.md`、`docs/development-plan.md` 本文档。

下一步：T3.8 Windows Service（SYSTEM）+ 会话内 Agent/UAC、LX-8 Wayland、T4.2–T4.4 Rust FFI/纹理渲染/输入接入、T4.6/T4.7 多屏切换与域名直连 UI；音频后续（Android/Flutter Desktop/Linux 音频轨接收/Opus 播放与音频开关、带音频端点环境的 WASAPI loopback/音画同步验证、可选 FEC/设备选择）；文件传输后续（Android/桌面文件面板、Linux 被控端复用 `FileReceiver`、逐文件确认/进度 UI）；安全评审残余 M1–M5/L11/L12 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.28 执行记录：T3.8 Windows Service（LocalSystem）+ 会话内 Agent 与监督器（2026-12-24）

按 10.27 的下一步实现 Windows 服务化后端：`mz-win-core::service` 管理 SCM 服务与监督活动会话 Agent，`mz-host` 增加安装/卸载/状态/服务/Agent 模式与文件日志；在管理员环境完成真实 SCM 安装、启动、Agent 拉起、退避重启、停止与卸载实测：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 服务配置与安全（`mz-win-core::service`） | [x] | 新增 `crates/mz-win-core/src/service.rs`：`ServiceConfig { agent_args, password_dpapi }`——校验密码非空/无 NUL、拒绝控制参数与 `--password`；DPAPI `CryptProtectData`（`CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN`）加密密码，`password()` 解密，`save/load` 原子替换，`Debug` 脱敏为 `<redacted>`；`restrict_service_config_permissions` 用 `icacls /inheritance:r /grant:r *S-1-5-18:F *S-1-5-32-544:F` 将配置限制为 SYSTEM/Administrators；默认路径函数（`%ProgramData%\CatClawRemote\service.json`、服务/Agent 日志路径）；`SERVICE_PASSWORD_ENV = "MZ_HOST_PASSWORD"` |
| 命令行与环境助手 | [x] | `quote_windows_arg`（按 Windows 命令行解析规则处理空格/引号/反斜杠）、`build_agent_command_line`（`"exe" --agent args...`）、`build_service_image_path`（`"exe" --service --service-name ... --service-config ...`）；`inject_env_var_block` 向 `CreateEnvironmentBlock` 块注入/替换密码变量（去重、大小写不敏感排序、双 NUL 结尾） |
| SCM 安装/卸载/状态 | [x] | `install_service`：`OpenSCManagerW(SC_MANAGER_ALL_ACCESS)` → `CreateServiceW(SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, LocalSystem)` → `ChangeServiceConfig2W(SERVICE_CONFIG_DESCRIPTION)`，已存在返回明确错误；`uninstall_service`：`ControlService(STOP)` → 等待 `SERVICE_STOPPED` → `DeleteService` → 等待服务项消失；`start_service`：`StartServiceW`（已运行视为成功）并等待 `RUNNING`（15s，失败报告退出码）；`service_status`：`QueryServiceStatusEx(SC_STATUS_PROCESS_INFO)` 返回状态/PID/退出码与 `state_label`；`windows-sys 0.61.2` 新增 Security/Security_Cryptography/Environment/RemoteDesktop/Services/Threading features（无新增 crate） |
| 活动会话枚举与 Agent 启动 | [x] | `enumerate_wts_sessions`（`WTSEnumerateSessionsW`+`WTSFreeMemory`）、`active_console_session_id`、`select_agent_sessions`（排除会话 0；选择 `WTSActive` 及活动控制台 `WTSConnected` 预登录会话；活动控制台优先）；`desired_identity` 用 `WTSQueryUserToken` 区分 `User` 与 `SystemFallback`：`User` 复制用户主令牌在 `winsta0\default` 启动；`SystemFallback`（登录界面/无用户令牌）复制服务 SYSTEM 令牌并 `SetTokenInformation(TokenSessionId=目标会话)` 在 `winsta0\Winlogon` 启动；`CreateEnvironmentBlock` + 注入密码环境变量 + `CreateProcessAsUserW(CREATE_UNICODE_ENVIRONMENT|CREATE_NO_WINDOW)`；尽力启用 `SeTcbPrivilege`/`SeAssignPrimaryTokenPrivilege`/`SeIncreaseQuotaPrivilege`；Agent 命令行不含密码 |
| 服务监督器与控制 | [x] | `SupervisorState` 每 250ms 枚举目标会话：停止不再活跃或登录身份变化（User↔SystemFallback）的 Agent；`WaitForSingleObject(handle, 0)` + `GetExitCodeProcess` 检测退出；启动失败/异常退出按 `2s→4s→8s→16s→30s` 指数退避（稳定运行 ≥30s 重置）；服务停止时 `TerminateProcess` + 等待 3s 并关闭全部句柄；`run_service_dispatcher`/`service_main`/控制处理器实现 `START_PENDING→RUNNING(ACCEPT STOP|SHUTDOWN)→STOPPED`、STOP/SHUTDOWN 置原子标志并报告 `STOP_PENDING`、INTERROGATE 回报当前状态；异常退出用 `ERROR_SERVICE_SPECIFIC_ERROR`；直接终端运行返回 1063 提示 |
| `mz-host` 服务/Agent CLI 与日志 | [x] | 新增 `--install-service`（要求显式 `--auto-accept`，可自动生成并打印一次性密码，写配置+限制 ACL+`install_service`+`start_service`）、`--uninstall-service`、`--service-status`、`--service`、`--agent`、`--service-name`（默认 `CatClawRemoteHost`）、`--service-config`；解析时收集普通主机参数到 `agent_args` 并剔除 `--password`，控制参数互斥校验；`--service` 在枚举显示器前分支并写 `%ProgramData%\CatClawRemote\logs\service.log`；`--agent` 写 `%LOCALAPPDATA%\CatClawRemote\logs\agent.log`、未传密码时从 `MZ_HOST_PASSWORD` 读取后立即移除环境变量、抑制控制台输出避免无窗口 stdout 错误、无控制台 Ctrl+C 注册失败时 `pending` 等待服务终止；`Cargo.toml` 显式依赖已有 `tracing 0.1.45` |
| 测试与实测验证 | [x] | Windows `mz-win-core` `service::tests` **9 passed**（DPAPI 配置加密/保存/无明文/Debug 脱敏、控制参数/空密码拒绝、Windows 参数引用、Agent/服务命令行、环境块注入/替换、会话选择、退避、状态标签、WTS 枚举）；跳过 RDP 环境用例后 `mz-win-core` **34 passed / 5 filtered**（完整运行 35 passed / 4 failed 均为断开的 RDP 截屏/光标环境限制）；`mz-core` 55 passed、`mz-lan` lib 22 + `audio_flow` 2 + `file_transfer_flow` 2 + `lan_flow` 9 passed 回归；4 个 crate clippy `-D warnings` 通过；`mz-host` 重建成功；**真实 SCM 实测**：管理员环境安装自动启动 LocalSystem 服务 `CatClawRemoteHostSmoke*`、启动 RUNNING、服务监督器在 Session 2（无用户登录的控制台登录界面会话）以 `SystemFallback` + `winsta0\Winlogon` 拉起 Agent（SessionId=2，命令行无密码），Agent 日志记录 `Windows 服务 Agent 已启动`、GDI 捕获 1024×768、完成本地网关注册并监听 `127.0.0.1:18085`；端口占用故障时按 2s/4s 退避后恢复启动并监听 `127.0.0.1:18086`；`--uninstall-service` 终止 Agent、服务项消失（`sc query` 1060）、无残留进程/端口；重新构建后的最终冒烟（`CatClawRemoteHostSmokeFinal`，端口 18087）复测通过；`cargo deny` 为 `advisories ok, bans ok, licenses ok`，`cargo audit` 375 依赖 0 漏洞；Debian `cargo check -p mz-win-core` 与 `mz-core` 55/`mz-lan` 全量测试通过 |
| 说明与限制 | [x] | 已实现服务自动启动、卸载、SCM 控制、监督器和登录界面 SYSTEM 回退 Agent 路径；当前环境无已登录用户会话，**未实测**已登录用户 `User` 路径（`WTSQueryUserToken` + `winsta0\default`）；未从主控端实际连接验证登录界面画面/输入；**UAC consent 安全桌面与已登录用户锁屏桌面切换/uiAccess 输入未实现/未验证**（当前 WTSQueryUserToken 在锁屏时仍成功，Agent 留在 Default 桌面）；服务停止为 `TerminateProcess` 非优雅退出，未配置 SCM 失败自动重启策略，日志无轮转，卸载保留配置/日志；默认 `%LOCALAPPDATA%` 路径在用户 Agent 与 SYSTEM 登录界面 Agent 间可能不同，服务部署应显式传入共享 `--identity`/`--pairing`/`--tls-cert-dir`；残余风险记入 `docs/security-review.md` L13 |

**验证记录：**

- Windows（2026-12-24，cargo 1.100.1，dev profile）：
  - `cargo test -p mz-win-core --lib service::` → `9 passed; 0 failed`；
  - `cargo test -p mz-win-core --lib -- --skip capture::tests --skip mouse_move_updates_cursor_position` → `34 passed; 5 filtered out`（完整运行 35 passed / 4 failed 为 RDP 断开环境限制）；
  - `cargo test -p mz-core --lib` → 55 passed；`cargo test -p mz-lan` → lib 22 + `audio_flow` 2 + `file_transfer_flow` 2 + `lan_flow` 9 passed；
  - `cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets -- -D warnings` → 通过；`cargo build -p mz-host` → 成功；
  - CLI 校验：未加 `--auto-accept` 的 `--install-service` 报错退出 1；不存在服务 `--service-status` 报错退出 1；直接终端 `--service` 报 1063 并提示使用 SCM；`--help` 含全部新参数；
  - SCM 实测：安装/启动/状态 RUNNING、服务日志 `已启动会话 Agent session_id=2 pid=... identity=SystemFallback desktop="winsta0\\Winlogon"`、Agent 进程 SessionId=2、Agent 日志注册网关并监听端口、卸载后日志 `服务停止，终止会话 Agent` + `Windows 服务监督器已停止`、`sc query` 1060、无残留进程/端口；端口冲突场景按 `backoff_secs=2` → `backoff_secs=4` 重试并在释放后恢复监听；最终重建二进制冒烟（端口 18087）通过。
- Debian（2026-12-24，10.0.0.108）：同步源码后 `cargo check -p mz-win-core` 通过（非 Windows 不编译 `service` 模块），`mz-core` 55 passed、`mz-lan` lib 22 + `audio_flow` 2 + `file_transfer_flow` 2 + `lan_flow` 9 passed。
- 许可与漏洞：`cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`（exit 0）；`cargo audit` → 375 个 crate 依赖、0 漏洞（exit 0）；无新增第三方 crate。
- 验证记录文件：`docs/screenshots/service/verification.txt` 新建。
- 文档同步：`docs/architecture.md`、`docs/privacy.md`、`docs/security-review.md`（§5.13、L13、检查表）、`README.md`、`THIRD_PARTY_LICENSES.md`、`docs/development-plan.md` 本文档。

下一步：T3.8 后续（已登录用户会话 Agent 实测、登录界面主控端端到端、UAC/锁屏安全桌面切换或 uiAccess 签名 Agent、SCM 失败恢复策略、优雅停止、日志轮转）、LX-8 Wayland、T4.2–T4.4 Rust FFI/纹理渲染/输入接入、T4.6/T4.7 多屏切换与域名直连 UI；音频播放端（L12）与文件传输面板（L11）、安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.29 执行记录：T4.6 PC 前端多显示器/全屏/分辨率适配 + T4.7 域名/IP 直连入口（Flutter Desktop）（2026-12-24）

按 10.28 的下一步完成 PC 前端 T4.6/T4.7 交互与状态层（与 T4.5 一致仍为前端模拟会话），并补充纯逻辑与 widget 测试：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 直连模型与证书指纹（T4.7） | [x] | 新增 `apps/desktop/lib/state/direct_endpoint.dart`：`DirectEndpoint.parse`（仅 `wss://`、裸输入补 `wss://`、默认端口 8443/路径 `/ws`、域名/IPv4/方括号 IPv6，拒绝用户信息/查询参数/片段/非法主机端口并返回中文错误）；`HostResolution.resolve`（`InternetAddress.lookup` 可注入替身、4s 超时、IP 字面量不查 DNS、过滤 IPv6 link-local `fe80:`、去重、A/AAAA 标签/摘要/双栈标签/首选地址，无记录/异常中文错误）；`probeCertificateFingerprint`（`SecureSocket.connect(onBadCertificate: (_) => true)` 只读 TLS 握手读取叶证书 DER + 纯 Dart SHA-256，5s 超时，可注入替身，不发送密码/应用数据）；纯 Dart `sha256Hex`（FIPS 180-4，空串/`abc`/多块已知向量通过，不新增 `crypto` 依赖）、`normalizeFingerprint`（大写/冒号/空格/连字符）、`fingerprintRows`（每 8 位分组每行 4 组）、`evaluateTofu`（firstSeen/trusted/mismatch）、`DirectSessionInfo`/`DirectPrompt` |
| 直连状态与弹窗（T4.7） | [x] | `AppState` 构造函数注入 `HostLookup`/`CertificateProbe`；新增 `connectMode`、`directBusy`、`directResolution`、`directPrompt`、`activeDirect`、内存 `directTrusted`；`tryDirectConnect` 串行执行密码/地址校验 → A/AAAA → 指纹探测 → TOFU：命中直接握手并 Toast `证书指纹已信任（TOFU 命中）`，首次弹确认，指纹变化弹拒绝并 Toast；`confirmDirectTrust`（记录信任 + Toast + 握手）、`cancelDirectPrompt`、`clearDirectTrustAndClose`（清除信任并提示重新连接）；`validatePassword` 拆分；`_startDiagnostics` 使用直连 IP 族/远端地址与当前显示器分辨率；断开清理直连状态但保留内存 TOFU。新增 `widgets/direct_prompt_dialog.dart`：确认弹窗展示主机 URL、IPv4(A)、IPv6(AAAA)、分组指纹与「取消/信任并连接」；变化拒绝弹窗展示期望/实际指纹与「取消/清除信任记录」。`DevicesPage` 新增「设备码 / 域名/IP 直连」模式切换、主机地址输入、解析结果条（A/AAAA + IP 族）、`连接直连主机`/`正在解析并探测证书…` 按钮；`main.dart` 支持注入 `AppState` 并叠加直连弹窗 |
| 多显示器/全屏/适配（T4.6） | [x] | `app_state.dart` 新增 `RemoteMonitor`/`remoteMonitors`（主显示器 1920×1080、扩展显示器 2560×1440）、`selectedMonitorIndex`、`selectMonitor`/`cycleMonitor`（更新诊断分辨率、重置光标、Toast）、`fullscreen`/`toggleFullscreen`、`fitMode`（`fit` 保持比例/`fill` 铺满）/`cycleFitMode`/`fitModeLabel`；新会话重置显示器与全屏。`session_page.dart` 顶部状态条新增 `_MonitorChip`（点击循环切换显示器）；工具栏「全屏/退出全屏」（全屏隐藏顶部状态条、去圆角/内边距）与「适配」按钮；`RemoteDesktopMock` 支持分辨率/label/fitMode：`fit` 按宽高比 contain 居中留黑边、`fill` 拉伸铺满，鼠标坐标按实际内容区域映射并按显示器物理分辨率显示，右上角徽标 `显示器 … · 分辨率 · 适应窗口/铺满窗口`，文档演示标签随分辨率显示 1080p/1440p |
| 测试与验证 | [x] | 新增 `apps/desktop/test/direct_endpoint_test.dart` 7 项（直连 URL 解析/非法输入、A/AAAA 过滤去重/字面量/错误、SHA-256 已知向量、指纹规范化/分组、TOFU 三态）；`widget_test.dart` 新增 3 项（多显示器切换/诊断分辨率同步/适配模式/全屏切换；域名直连解析/首次确认/信任连接/TOFU 命中重连；指纹变化拒绝/清除信任/重试确认），保留原有 4 项；`flutter analyze` → `No issues found!`；`flutter test` → `14 passed`（7 单测 + 7 widget）；Windows 桌面构建仍受本机 VS 工具链识别限制未验证；当前为断开 RDP 无交互桌面未截图 |
| 说明与限制 | [x] | 本次为 PC 前端交互/状态层（与 T4.5 一致的模拟会话）：直连确认信任后的四步握手/会话仍为前端模拟，真实 WSS/TLS 固定指纹连接、配对与 WebRTC 会话需 T4.2 Rust FFI；PC 直连 TOFU 记录仅保存在 Flutter 进程内存（退出清空），后续持久化需更新隐私说明；T4.6 显示器列表/切换与全屏布局为前端演示（真实远端显示器枚举、OS 级窗口全屏待 FFI/窗口控制）；直连探测使用真实系统 DNS/只读 TLS 函数但测试注入替身，未做真实 TLS 服务器端到端；残余风险记入 `docs/security-review.md` L14 |

**验证记录：**

- Windows（2026-12-24，`apps/desktop`，Flutter SDK `C:\flutter`）：
  - `flutter analyze` → `No issues found!`（exit 0）；
  - `flutter test` → `14 passed`（7 项 `direct_endpoint_test.dart` + 7 项 `widget_test.dart`，exit 0）；其中新增 `远程会话支持多显示器切换、全屏与分辨率适配`、`域名直连：A/AAAA 解析、首次指纹确认、TOFU 命中与连接`、`证书指纹变化时拒绝直连并支持清除信任记录` 均通过，原有 4 项回归通过；
  - `flutter build windows --debug` 未重新运行/未产出桌面包（沿用 T4.5 记录的环境限制：Flutter 未识别 Visual Studio 工具链）。
- 真实网络/FFI 端到端：未执行（PC 前端尚未接入 Rust FFI；直连解析/探测测试注入替身；真实系统 DNS/TLS 探测函数已实现待 FFI 接入联调）。
- 验证记录文件：`docs/screenshots/desktop-t4-6-7/verification.txt` 新建。
- 文档同步：`apps/desktop/README.md`、`README.md`、`docs/privacy.md`（§2/§3/§8；并修正重复的运行时日志行）、`docs/security-review.md`（§5.14、L14、检查表）、`THIRD_PARTY_LICENSES.md`、`docs/development-plan.md` 本文档。

下一步：T4.2–T4.4 Rust FFI/纹理渲染/输入接入（替换 PC 前端模拟连接/会话与 TOFU 持久化、接入真实显示器与窗口全屏）、LX-8 Wayland、T3.8 后续（已登录用户会话 Agent/登录界面端到端/UAC/锁屏安全桌面）、音频播放端（L12）与文件传输面板（L11）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.30 执行记录：T4.2 Rust FFI 边界（flutter_rust_bridge 2.13.0 + mz-ffi）（2026-12-24）

按 10.29 的下一步实现 T4.2：新增 `crates/mz-ffi` FFI 桥接 crate 并用 `flutter_rust_bridge_codegen 2.13.0` 生成 Rust/Dart 绑定，提供初始化、真实会话、事件流、最新帧缓冲区句柄与输入转发；PC 前端 `AppState` 仍保持模拟会话（真实 UI 接线/纹理/输入采集属 T4.3/T4.4）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 工具链与绑定生成 | [x] | 安装 `flutter_rust_bridge_codegen v2.13.0`（cargo install，MIT）；`apps/desktop/pubspec.yaml` 新增 `flutter_rust_bridge: 2.13.0`；workspace 新增 `crates/mz-ffi`（`crate-type=["cdylib","staticlib","rlib"]`，依赖 `flutter_rust_bridge = "=2.13.0"`、`mz-core`、`mz-lan`、`rtc`/`webrtc 0.21.5`、`tokio`、`uuid` 等）；代码生成命令：`flutter_rust_bridge_codegen generate --rust-root crates/mz-ffi --rust-input crate::api --dart-output apps/desktop/lib/src/rust --dart-root apps/desktop --no-web --no-build-runner --no-deps-check --type-64bit-int` → 生成 `crates/mz-ffi/src/frb_generated.rs`、`apps/desktop/lib/src/rust/{api.dart,frb_generated.dart,frb_generated.io.dart}` |
| Rust FFI API 与会话引擎（`crates/mz-ffi/src/api.rs`） | [x] | 类型 `FfiAppInfo`/`FfiConnectRequest`（自定义 `Debug` 脱敏密码）/`FfiSessionEvent`（扁平 kind: connecting/connected/info/frame/stats/error/closed，含 peer_name/device_id/sas_code/peer_trusted/video/audio/rtt/bitrate/fps/frames/frame_seq/width/height/bytes/format/encrypted/path）/`FfiFrame`（handle/seq/width/height/format/bytes/encoded_bytes）/`FfiInputEvent`；API：`#[frb(sync)] init_app`、`connect_session(request, sink: StreamSink<FfiSessionEvent>)`（生成 `Stream<FfiSessionEvent>`）、`#[frb(sync)] send_input`、`#[frb(sync)] close_session`、`#[frb(sync)] read_latest_frame`。会话引擎：全局 Tokio 运行时 + `SESSIONS` 注册表 + `SessionShared`（channel_open/latest_frame/input_tx/stats）；`connect_session_with_media` 45 秒超时、支持身份/配对路径与 `tls_fingerprint`、视频/音频 transceiver；DataChannel OnOpen 发 connected（SAS/配对/加密/路径）；Hello/Frame/Pong 解析、`FrameAssembler` 组装 JPEG 回退帧写入 `latest_frame` 并回 `frame_ack`；每秒 stats；视频轨用 `H264Packet` 解包为 Annex-B 访问单元（format=h264，宽高 0，周期 PLI；解码/纹理见 T4.3）；音频轨仅 info；输入事件校验（mouse_move 有限坐标钳位、button 1–5、wheel 有限增量、key keysym!=0）并通过 `ControlMessage::Input` 发送；`close_session`/关闭清理会话注册表、中止媒体任务并 `session.close()` |
| Dart 封装（`apps/desktop/lib/state/native_bridge.dart`） | [x] | `NativeSessionTransport` 抽象接口；`FrbNativeTransport.initialize({libraryPath})`（`RustLib.init(externalLibrary: ExternalLibrary.open(...))`）；`locateNativeLibrary` 仅按显式路径 → `MZ_FFI_LIB_PATH` → 可执行文件同目录定位（不搜索 cwd/相对开发路径）；`NativeSessionConnection`（订阅事件、记录 session_id、广播 events、closed 后关闭事件流、`readLatestFrame`/`sendInput`/`close`）；`NativeBridge`（`load`/`appInfo`/`newConnection`） |
| 测试与验证 | [x] | `cargo test -p mz-ffi` **3 passed**（`init_app_reports_protocol_and_capabilities` 含 `Debug` 脱敏断言；`converts_and_validates_ffi_input_events`；`connects_to_local_host_streams_jpeg_and_forwards_input`——真实本地 `HostRuntime` 会话：connected/SAS/未配对、frame seq=7 1280×720 jpeg、`read_latest_frame` 字节完整、`send_input` 主机收到 `InputEvent::MouseMove`、`close_session` 后 closed 且读取为 None/输入报错）；`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过；`cargo build -p mz-ffi` 产出 `mz_ffi.dll`（debug 23,898,624 字节）；Debian 同步后 `cargo test -p mz-ffi` **3 passed**；Dart `flutter analyze` 无问题、`flutter test` **17 passed**（7 直连 + 3 native_bridge + 7 widget 回归），设置 `MZ_FFI_LIB_PATH` 时真实 DLL 冒烟输出 `FFI_BRIDGE_OK path=...\mz_ffi.dll name=猫爪远程 Rust FFI platform=windows`，验证生成绑定加载、`initApp()` 与缺失会话读取/输入错误路径；`cargo deny check licenses advisories bans` 通过（`advisories ok, bans ok, licenses ok`）；`cargo audit` 扫描 **401** 依赖（+26 FRB 传递依赖）0 漏洞；`THIRD_PARTY_LICENSES.md` 更新 flutter_rust_bridge 已引入与传递依赖登记 |
| 说明与限制 | [x] | 本轮完成 T4.2 FFI 边界与 Dart 封装；`AppState`/UI 仍使用模拟会话（未接入 `NativeBridge`），Flutter 纹理组件/H.264 解码/共享内存与平台纹理属 T4.3，Flutter 键鼠采集映射属 T4.4；`FfiFrame.handle` 为帧序号缓冲区句柄（非平台纹理），`read_latest_frame` 拷贝最新 JPEG/H.264 字节；`enable_video=true` 仅返回未解码 H.264 Annex-B 访问单元（宽高 0），音频轨未播放；Flutter runner 尚未自动构建/打包 `mz_ffi`（需手动构建并放可执行文件同目录或 `MZ_FFI_LIB_PATH`），`flutter build windows` 仍受 VS 工具链识别限制；Dart 侧未跑真实会话端到端（Rust 集成测试覆盖真实会话，Dart 冒烟覆盖 DLL 加载/同步 API）；残余风险见 `docs/security-review.md` L15 |

**验证记录：**

- Windows（2026-12-24，cargo 1.100.1，VS dev shell）：
  - `cargo test -p mz-ffi` → `3 passed; 0 failed`（含真实本地 HostRuntime 会话帧/输入/关闭）；`cargo clippy -p mz-ffi --all-targets -- -D warnings` → 通过；`cargo build -p mz-ffi` → 成功产出 `mz_ffi.dll`；
  - `cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`；`cargo audit` → 401 个 crate 依赖、0 漏洞；
  - `flutter analyze` → `No issues found!`（23.7s）；`MZ_FFI_LIB_PATH=<target>/debug/mz_ffi.dll flutter test` → `17 passed`，输出 `FFI_BRIDGE_OK path=...\mz_ffi.dll name=猫爪远程 Rust FFI platform=windows`。
- Debian（2026-12-24，10.0.0.108）：同步源码后 `cargo test -p mz-ffi` → `3 passed; 0 failed`。
- 验证记录文件：`docs/screenshots/ffi/verification.txt` 新建。
- 文档同步：`apps/desktop/README.md`、`README.md`、`docs/privacy.md`（§2/§8 Rust FFI 会话数据仅内存）、`docs/security-review.md`（§5.15、L15、检查表）、`docs/architecture.md`（§4.5、依赖数 401）、`THIRD_PARTY_LICENSES.md`、`docs/development-plan.md` 本文档与 FD-3 勾选。

下一步：T4.3 解码渲染（H.264 解码、共享内存/平台纹理与 Flutter 纹理组件、`AppState` 接 `NativeBridge` 真实事件流与帧显示、Windows/Linux runner 自动构建打包 `mz_ffi`）、T4.4 主控输入（Flutter 键鼠采集→FFI→Rust 注入、快捷键与 Ctrl+Alt+Del 说明）、LX-8 Wayland、T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；音频播放端（L12）与文件传输面板（L11）、TOFU 持久化（L14）、安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.31 执行记录：PC 前端接入真实 FFI 会话 + JPEG 回退帧显示（T4.3 阶段一）与 Flutter 键鼠采集→FFI 注入（T4.4）（2026-12-24）

按 10.30 的下一步推进 T4.3/T4.4：将 `AppState` 在动态库可用且使用「域名/IP 直连」时接入真实 Rust FFI 会话并显示 JPEG 回退帧，同时完成 Flutter 鼠标/键盘采集经 FFI 发送到被控端；H.264 解码/共享内存与平台纹理/Flutter 纹理组件仍未实现，保留为后续：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| `AppState` 真实 FFI 会话（T4.3 阶段一） | [x] | `AppState` 新增可选 `NativeBridge? nativeBridge`（`nativeAvailable`）；`main()` 启动时仅在 `locateNativeLibrary()` 找到动态库时 `NativeBridge.load()` 并注入，失败/未找到回退模拟。域名/IP 直连在拥有 `nativeBridge` 时走真实 Rust 会话：`tryDirectConnect(rawAddress, deviceId, password)` 校验地址/设备码/密码并解析/探测；TOFU 命中或确认弹窗「信任并连接」后构造 `FfiConnectRequest { wsUrl: endpoint.url, deviceId, password, controllerName:"猫爪远程 PC 主控", enableVideo:false, enableAudio:false, tlsFingerprint }` 启动 `NativeSessionConnection`（密码仅内存保留至确认完成，取消/错误/断开即清除）。事件映射：connecting→遮罩步骤；connected→进入会话、记录 SAS/配对状态、真实诊断（路径/候选/IP 族/编解码 JPEG 回退 (DataChannel) 或 H.264 (FFI)/RTT/码率/fps/丢包）与会话计时；info→状态；frame→`readLatestFrame()` 读取最新帧（JPEG 写 `nativeFrameBytes` 并以帧宽高更新诊断分辨率；h264 不显示原始码流并提示待解码）；stats→真实统计；error→退出遮罩/内联错误/Toast；closed→清理帧/SAS/订阅、历史记录与断线提示。`disconnect()`/`dispose()` 取消订阅并关闭连接；模拟模式 `startConnect` 保持原四步握手 |
| 直连设备码输入（T4.7 集成补充） | [x] | `DevicesPage` 直连模式新增「被控端设备码」输入（默认预填当前设备码），直连表单 3 字段（主机地址/被控端设备码/临时密码）；对应更新 T4.7 直连 widget 测试字段索引 |
| 原生画面组件与键鼠采集（T4.3/T4.4） | [x] | 新增 `widgets/native_remote_view.dart`：`NativeRemoteView` 以 `Image.memory`（`gaplessPlayback`、低滤波质量）按 `fitMode`（适应窗口居中留黑边/铺满窗口）显示 JPEG 回退帧，无帧显示「已连接，等待首帧…」/状态提示/SAS 摘要，右上角徽标 `Rust FFI · JPEG #seq · 宽×高 · 适应窗口/铺满窗口`，H.264 待解码提示条；`Listener` 采集悬停/移动/按下/抬起/滚轮，按实际内容区域换算归一化坐标发送鼠标移动/左中右键/滚轮；`Focus` 采集键盘 KeyDown/KeyUp 并通过 `keysymForKeyboardEvent` 映射 X11 keysym（ASCII 可打印字符大写归一+Shift 事件、Escape/Tab/Enter/Backspace/Delete/Insert/Home/End/PageUp/PageDown/方向键/Shift/Ctrl/Alt/Meta/F1–F12），与 Windows `keysym_to_vk` 对应。`AppState` 提供 `sendNativePointerMove/MouseButton/Wheel/Key`；`SessionPage` 在 `nativeSessionActive` 时以 `NativeRemoteView` 替代 `RemoteDesktopMock`，顶部地址显示直连解析 IP；`Ctrl+Alt+Del` 为 Windows 安全注意序列无法捕获/注入（文档说明，锁屏/UAC 见 L13） |
| 测试与验证 | [x] | 新增 `test/native_session_test.dart` 3 项（fake `NativeSessionTransport` 注入 `AppState`）：真实 FFI 直连会话（断言请求字段 wsUrl/deviceId/password/tlsFingerprint/enableVideo=false/enableAudio=false；connected→会话/SAS/顶部地址；JPEG 帧→`Image`/诊断分辨率/徽标；stats→`18 ms`/`640×360 · 8 fps`/codec/bitrate；点击画面→mouse_move + mouse_button 1 down/up；键盘 A/Escape→key 0x0061/0xff1b down/up；wheel/右键；断开→closeSession/回连接页/清帧）；连接错误返回连接页提示；异常断开记录历史/Toast；`widget_test.dart` 直连测试适配 3 字段；`flutter analyze` 无问题、`flutter test` **20 passed**（7 直连 + 3 native_bridge + 3 native_session + 7 widget，设置 `MZ_FFI_LIB_PATH` 时真实 DLL 冒烟 `FFI_BRIDGE_OK`）；Rust `mz-ffi` 3 项与 Debian 验证保持通过（本轮未改 Rust）；`cargo deny`/`audit` 无变化（401 依赖 0 漏洞） |
| 说明与限制 | [x] | 已实现「直连模式 + 动态库可用」的真实 FFI 会话、JPEG 回退帧软件显示与 T4.4 鼠标/键盘→FFI 注入；**未实现** H.264 解码、共享内存/平台纹理（Windows D3D11VA 共享纹理、Linux 软件纹理回退）与 Flutter 纹理组件，`enableVideo=true` 仍仅提示待解码；JPEG 经 FFI 字节拷贝 + `Image.memory` 软件解码，未做帧率/时延/大分辨率基准；设备码模式与未加载动态库仍为模拟；TOFU 仍仅内存；键盘未支持 IME/Unicode/CapsLock，鼠标仅绝对坐标无相对指针/手势；真实远端多显示器与 OS 全屏仍为演示；Flutter runner 尚未自动构建打包 `mz_ffi`，`flutter build windows` 仍受本机 VS 工具链识别限制未验证；Dart 侧真实会话端到端仅 fake transport（真实 Rust 会话由 `mz-ffi` 集成测试覆盖）；残余风险见 `docs/security-review.md` L16 |

**验证记录：**

- Windows（2026-12-24，apps/desktop，Flutter SDK `C:\flutter`，`MZ_FFI_LIB_PATH=<target>/debug/mz_ffi.dll`）：
  - `flutter analyze` → `No issues found!`（5.9s）；
  - `flutter test --reporter expanded` → `20 passed`（7 `direct_endpoint_test` + 3 `native_bridge_test`（`FFI_BRIDGE_OK ... mz_ffi.dll`）+ 3 `native_session_test` + 7 `widget_test`）；
  - 新增 `native_session_test` 覆盖真实 FFI 直连请求字段/connected/JPEG 帧/统计/鼠标与键盘输入/滚轮/右键/断开、连接错误回连接页、异常断开记录历史。
- 回归：`cargo test -p mz-ffi` 3 passed（Windows 与 Debian）；`cargo deny` 通过、`cargo audit` 401 依赖 0 漏洞（本轮无 Rust 依赖变化）。
- 验证记录文件：`docs/screenshots/desktop-ffi-session/verification.txt` 新建。
- 文档同步：`apps/desktop/README.md`、`README.md`、`docs/privacy.md`（§2/§8 FFI 真实直连会话/JPEG 帧/键鼠输入仅内存）、`docs/security-review.md`（§5.16、L16、检查表）、`docs/architecture.md`（§4.5 与已完成/未完成列表）、`docs/development-plan.md` 本文档与 FD-4/FD-5 阶段说明。

下一步：T4.3 后续（H.264 解码 → 共享内存/平台纹理（Windows D3D11VA 共享纹理、Linux 软件纹理回退）→ Flutter 纹理组件替代 `Image.memory`；性能/时延基准）、T4.4 完善（IME/Unicode/CapsLock、相对指针/手势、快捷键说明）、Flutter runner 自动构建打包 `mz_ffi`、设备码模式真实会话与 TOFU 持久化、OS 窗口全屏与真实显示器枚举；LX-8 Wayland、T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）、音频播放端（L12）与文件传输面板（L11）、安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.32 执行记录：T4.3 阶段二 H.264 软件解码 → RGBA 帧 → Flutter RawImage（2026-12-24）

按 10.31 的下一步实现 PC 主控端 H.264 软件解码路径：`mz-ffi` 使用 OpenH264 将 WebRTC H.264 视频轨解码为 RGBA 最新帧，Flutter 以 `decodeImageFromPixels` + `RawImage` 显示，并将真实 FFI 直连请求改为优先视频轨（`enableVideo=true`）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| Rust H.264 软件解码（`crates/mz-ffi`） | [x] | `Cargo.toml` 新增 `openh264 = "0.9.10"`（源码构建；BSD-2-Clause 已在依赖树/许可表；Windows 无 nasm 时构建脚本自动回退纯 C++，可设 `OPENH264_NO_ASM=1`）；`init_app` 能力 `h264-track-boundary` → `h264-decode-rgba`；新增 `decode_access_unit(decoder, annex_b)`：`Decoder::decode` → `DecodedYUV::dimensions` → `write_rgba8` 输出 `(width,height,rgba)`；`video_track_loop` 创建 `Decoder`，收到完整 Annex-B 访问单元后解码为 RGBA，写入 `StoredFrame { format:"rgba", width, height, bytes }`，`frame` 事件返回真实宽高/`frame_format="rgba"`/RGBA 字节数，视频统计按编码字节记录；首帧解码前每 2 秒发送 RTCP PLI；解码失败/等待关键帧仅 debug 日志；`stats.video` 改为反映实际视频帧；新增单测 `decodes_h264_annexb_to_rgba`（OpenH264 Encoder 编码 64×48 RGB → 解码验证尺寸/RGBA 长度/alpha/颜色）；`FfiFrame.format` 文档更新为 `jpeg`/`rgba`；重新生成 FRB 绑定（稳定工具链需 `RUSTC_BOOTSTRAP=1` + `OPENH264_NO_ASM=1`） |
| Flutter 接入（`apps/desktop`） | [x] | `AppState` 真实 FFI 直连请求 `enableVideo: true`（H.264 优先，被控端不支持视频仍回退 JPEG DataChannel）；`_onNativeFrame` 支持 `rgba` 帧写入 `nativeFrameBytes` 并将诊断 codec 更新为 `H.264 (FFI 软件解码)`（JPEG 帧更新为 `JPEG 回退 (DataChannel)`），保留 `h264` 兼容分支；`NativeRemoteView` 增加 RGBA 路径：`_requestRgbaDecode` 在帧更新后 post-frame 调用 `ui.decodeImageFromPixels(bytes, w, h, PixelFormat.rgba8888, cb)`，序号匹配后保存 `ui.Image` 并以 `RawImage(fit: BoxFit.fill, filterQuality: low)` 显示；过期帧/卸载 `dispose` 图像；与 JPEG 回退帧共用适应/铺满布局、首帧等待、SAS 摘要、帧序号/分辨率徽标与键鼠采集 |
| 测试与验证 | [x] | Rust：`cargo test -p mz-ffi` **4 passed**（Windows 与 Debian；含新增 OpenH264 编码→解码 RGBA 单测、输入校验、`init_app` 能力、真实本地 HostRuntime JPEG 会话/输入/关闭）；`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过；`cargo build -p mz-ffi` 产出含 H.264 解码的 `mz_ffi.dll`；Flutter：`flutter analyze` 无问题、`flutter test` **21 passed**（7 direct + 3 native_bridge + 4 native_session + 7 widget；新增 `H.264 软件解码 RGBA 帧显示并更新诊断`：2×2 红色 RGBA 帧 → `RawImage`/诊断 codec/分辨率/徽标，及既有真实 DLL 加载冒烟 `FFI_BRIDGE_OK`）；`cargo deny check licenses advisories bans` 通过（`advisories ok, bans ok, licenses ok`），`cargo audit` 扫描 **401** 依赖 0 漏洞（openh264 已在依赖树，无新增 crate）；`THIRD_PARTY_LICENSES.md` 更新 openh264 使用范围 |
| 说明与限制 | [x] | 完成 H.264 软件解码（OpenH264）与 RGBA 帧 `RawImage` 显示；**仍未实现**共享内存/平台纹理（Windows D3D11VA 共享纹理、Linux 软/硬件纹理回退）与 Flutter 原生纹理组件，RGBA 帧仍经 FFI 字节拷贝 + `decodeImageFromPixels` 转 `ui.Image`；**未执行**真实被控端 H.264 编码→视频轨→RTP 解包→`video_track_loop`→Dart `RawImage` 端到端联调（Rust 解码以编码→解码单测覆盖、真实 HostRuntime 覆盖 JPEG/输入、Flutter 以 fake transport RGBA 帧覆盖显示）；帧率/时延/CPU/1080p+ 大分辨率/长时间性能基准未做；其余沿用：设备码模式/未加载动态库仍模拟、TOFU 仅内存、键盘 IME/Unicode/CapsLock 未支持、鼠标仅绝对坐标、真实远端多显示器与 OS 全屏为演示、Flutter runner 尚未自动构建打包 `mz_ffi`、`flutter build windows` 仍受 VS 工具链识别限制未验证；残余风险见 `docs/security-review.md` L16 |

**验证记录：**

- Windows（2026-12-24，cargo 1.100.1，VS dev shell，`OPENH264_NO_ASM=1`，`CARGO_TARGET_DIR=...\cargo-target`）：
  - `cargo test -p mz-ffi` → `4 passed; 0 failed`；`cargo clippy -p mz-ffi --all-targets -- -D warnings` → 通过；`cargo build -p mz-ffi` → 成功产出 `mz_ffi.dll`；
  - `MZ_FFI_LIB_PATH=<target>/debug/mz_ffi.dll flutter analyze` → `No issues found!`（5.5s）；`flutter test --reporter expanded` → `21 passed`（含新增 H.264 RGBA `RawImage` 测试与真实 DLL 加载冒烟）；
  - `cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`；`cargo audit` → 401 个依赖、0 漏洞。
- Debian（2026-12-24，10.0.0.108）：同步源码后 `cargo test -p mz-ffi --quiet` → `4 passed; 0 failed`。
- 验证记录文件：`docs/screenshots/desktop-ffi-h264/verification.txt` 新建。
- 文档同步：`apps/desktop/README.md`、`README.md`、`docs/privacy.md`（FFI 行更新 H.264 软件解码 RGBA 帧/内存解码缓冲）、`docs/security-review.md`（§5.17、L16、检查表）、`docs/architecture.md`（§4.5 与已完成/未完成列表）、`docs/dev-setup.md`（codegen `RUSTC_BOOTSTRAP=1`、OpenH264 构建说明）、`THIRD_PARTY_LICENSES.md`（openh264 用于 `mz-ffi` 与补充记录）、`docs/development-plan.md` 本文档与 FD-4 阶段二说明。

下一步：T4.3 最终阶段（共享内存/平台纹理：Windows D3D11VA 共享纹理、Linux 纹理回退 → Flutter 原生纹理组件替代 `RawImage`/`Image.memory`；真实 H.264 会话端到端联调与帧率/时延/CPU 基准）；T4.4 完善（IME/Unicode/CapsLock、相对指针/手势）；Flutter runner 自动构建打包 `mz_ffi`、设备码模式真实会话与 TOFU 持久化、OS 窗口全屏/真实显示器枚举；LX-8 Wayland、T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）、音频播放端（L12）与文件传输面板（L11）、安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.33 执行记录：真实 H.264 视频轨端到端验证与直连 TOFU 持久化（T4.3/T4.7 收尾）（2026-12-24）

按 10.32 的下一步补齐 T4.3 端到端验证与 T4.7 遗留的 TOFU 持久化：在 `mz-ffi` 增加真实本地 `HostRuntime` H.264 视频轨往返集成测试，PC 前端增加 `DirectTrustStore` 文件持久化并在 `main()` 注入平台默认路径：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| H.264 视频轨端到端（`crates/mz-ffi`） | [x] | 新增 `connects_to_local_host_decodes_h264_track_to_rgba`：真实本地 `HostRuntime::accept_session_with_media(..., enable_video=true, ...)` 断言 `has_video()`/`video_sender()`；OpenH264 编码 64×48 RGB 合成图为 Annex-B，经 `VideoSampleSender::write_h264` 每 33ms 写入真实 WebRTC RTP/SRTP 视频轨；FFI 以 `enable_video=true` 连接，`video_track_loop` RTP 解包→OpenH264 解码 RGBA，断言 `frame_format="rgba"`/宽高 64×48/`frame_bytes=64*48*4`/`frame_seq>=1`，`read_latest_frame` 返回 RGBA 且 alpha 全 255、含红色分量；`close_session` 后 `closed` 事件且主机任务正常结束；模块文档与视频轨 `info` 文案更新为「OpenH264 软件解码为 RGBA」 |
| TOFU 持久化（`apps/desktop`） | [x] | `direct_endpoint.dart` 新增 `DirectTrustStore`/`MemoryDirectTrustStore`/`FileDirectTrustStore`（JSON `{"version":1,"hosts":{"host:port":"<64位SHA-256>"}}`，临时文件+原子重命名，损坏/非法条目 fail-closed，保存规范化并跳过非法条目）与 `defaultDirectTrustFilePath()`/`defaultDirectTrustStore()`（Windows `%LOCALAPPDATA%\CatClawRemote\direct-trust.json`、Linux `$XDG_CONFIG_HOME/catclaw-remote/` 或 `~/.config/catclaw-remote/`、macOS `~/Library/Application Support/CatClawRemote/`）；`AppState` 构造可注入 `trustStore`（默认内存）并加载 `directTrusted`，`confirmDirectTrust`/`clearDirectTrustAndClose` 持久化并在写入失败时提示；`main.dart` 注入平台默认文件存储 |
| 测试与验证 | [x] | Rust：`cargo test -p mz-ffi` **5 passed**（Windows 与 Debian；含新增真实 H.264 视频轨端到端）；`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过；`cargo build -p mz-ffi` 产出更新后的 `mz_ffi.dll`；Flutter：`flutter analyze` 无问题、`flutter test` **26 passed**（7+4 direct、3 native_bridge、4 native_session、7+1 widget；新增 `DirectTrustStore` 4 项与 TOFU 持久化 widget）；`cargo deny check licenses advisories bans` 通过，`cargo audit` 401 依赖 0 漏洞（无新增 Rust 依赖） |
| 说明与限制 | [x] | 真实 H.264 视频轨端到端以 64×48 合成帧本地 HostRuntime 验证，未做真实 Windows/Linux 被控端长时会话的帧率/时延/CPU/1080p+ 大分辨率基准；**共享内存/平台纹理与 Flutter 原生纹理组件仍未实现**（帧仍经 FFI 字节拷贝 + 软件显示）；TOFU 文件明文保存于用户目录（与 Android 一致，仅主机键与叶证书指纹，无应用层加密，见 M3）；设备码模式真实会话与服务器地址配置、IME/Unicode/CapsLock、相对指针/手势、OS 全屏/真实显示器枚举、runner 自动构建打包沿用未完成；残余风险见 `docs/security-review.md` L16 |

**验证记录：**

- Windows（2026-12-24，cargo 1.100.1，VS dev shell，`OPENH264_NO_ASM=1`，`CARGO_TARGET_DIR=...\cargo-target`）：
  - `cargo test -p mz-ffi` → `5 passed; 0 failed`（`connects_to_local_host_decodes_h264_track_to_rgba` 通过）；`cargo clippy -p mz-ffi --all-targets -- -D warnings` → 通过；`cargo build -p mz-ffi` → 成功产出更新后的 `mz_ffi.dll`（校验包含新视频轨 info 文案）；
  - `MZ_FFI_LIB_PATH=<target>/debug/mz_ffi.dll flutter analyze` → `No issues found!`；`flutter test --reporter expanded` → `26 passed`（11 `direct_endpoint_test` + 3 `native_bridge_test` 含 `FFI_BRIDGE_OK` + 4 `native_session_test` + 8 `widget_test`）；
  - `cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`；`cargo audit` → 401 个依赖、0 漏洞（exit 0）。
- Debian（2026-12-24，10.0.0.108）：同步源码后 `cargo test -p mz-ffi --quiet` → `5 passed; 0 failed`。
- 验证记录文件：`docs/screenshots/desktop-ffi-e2e-tofu/verification.txt` 新建。
- 文档同步：`apps/desktop/README.md`、`README.md`、`docs/privacy.md`（直连信任记录文件路径/内容/删除方式、FFI 行）、`docs/security-review.md`（TB4、资产表、§5.18、L14/L16、检查表）、`docs/architecture.md`（§4.5 与验证计数）、`docs/development-plan.md` 本文档与 FD-4/FD-5。

### 10.34 执行记录：平台纹理渲染（T4.3 阶段三）、runner 自动构建与 Linux 被控端直连 WSS（2026-12-24）

按 10.33 的下一步推进 T4.3 最终阶段：新增 Rust FFI C ABI 供 Flutter 原生纹理回调直接拉取最新 RGBA 帧，Linux runner 实现 `FlPixelBufferTexture` 平台纹理并经 CMake 自动构建/打包 `mz_ffi`，Windows runner 同步实现软件像素缓冲纹理桥（语法检查）；同时为 Linux 被控端补齐 `--direct` WSS 入口以便真实端到端验证：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| Rust FFI C ABI 与能力 | [x] | `crates/mz-ffi/src/c_api.rs` 新增 `MzFfiFrameInfo`（`#[repr(C)]`）与 `mz_ffi_copy_latest_rgba`（返回 0/1/-1/-2，校验空指针/非 UTF-8 会话 ID、不跨 FFI panic）；`api.rs` 新增 `copy_latest_rgba_into`/`FrameCopyOutcome` 与能力 `platform-texture`；新增单测 `c_abi_copies_latest_rgba_frame_and_reports_errors` |
| Dart 平台纹理桥与视图 | [x] | 新增 `lib/state/native_texture.dart`（`NativeTextureBridge`/`MethodChannelNativeTextureBridge`，`catclaw/texture` 的 registerTexture/markFrame/unregisterTexture，通道缺失/异常安全回退）；`AppState` 可注入 `textureBridge`，首个 RGBA 帧后按 `sessionId` 注册平台纹理，成功后后续 RGBA 帧跳过 `readLatestFrame`（仅更新元数据并 `markFrame`）、诊断 codec `H.264 (FFI 平台纹理)`、关闭/断开注销，失败保留 `RawImage` 回退；`NativeRemoteView` 在纹理激活时显示 `Texture` 并释放旧 `ui.Image`，徽标 `RGBA 纹理 #seq`；`locateNativeLibrary` 非 Windows 增加 `lib/` 子目录候选 |
| Linux runner 与自动构建 | [x] | `linux/runner/mz_texture_bridge.{h,c}`：`FlPixelBufferTexture` 子类 `copy_pixels` 经 `dlopen` 解析 `mz_ffi_copy_latest_rgba`（`MZ_FFI_LIB_PATH` → `lib/libmz_ffi.so` → `libmz_ffi.so` → `libmz_ffi.so`）自动扩容/失败复用上一帧/无帧透明占位，`GMutex` 同步；`catclaw/texture` 方法通道在 `my_application.cc` 注册；`linux/CMakeLists.txt` 新增 `mz_ffi_build` 自定义目标调用 cargo 并安装 `bundle/lib/libmz_ffi.so`；`runner/CMakeLists.txt` 启用 C 语言并链接 `dl` |
| Windows runner 纹理桥与自动构建 | [x]（仅语法检查） | `windows/runner/mz_texture_bridge.{h,cpp}` 使用 `FlutterDesktopTextureRegistrarRegisterExternalTexture(kFlutterDesktopPixelBufferTexture)`/`MarkExternalTextureFrameAvailable`/`UnregisterExternalTexture` 与 C++ `MethodChannel<EncodableValue>` 实现等价桥（`LoadLibraryW` 解析 C ABI、互斥锁、扩容/上一帧复用/透明占位）；`flutter_window.cpp` 注册；`windows/CMakeLists.txt` 新增 `mz_ffi_build` 经 `mz_ffi_build.cmake` 构建并复制 `mz_ffi.dll`；`cl /W4 /WX` 语法/类型检查通过，**未实跑 Flutter Windows 构建**（本机 VS 缺 CMake tools/v142 组件）；D3D11VA/GPU 共享纹理仍未实现 |
| Linux 被控端 `--direct` WSS | [x] | `LinuxHostOptions` 新增 `direct_bind`/`tls_cert_dir`/`tls_extra_sans`；`LinuxHostHandle::start` 在 `--direct` 时使用 `HostRuntime::start_direct`（TLS 自签证书 + SHA-256 指纹固定，默认 `0.0.0.0:8443` 与 `~/.config/catclaw-remote/direct-tls`）；`mz-linux-host` 新增 `--direct`/`--direct-bind`/`--tls-cert-dir`/`--tls-san`，启动打印 WSS 地址与指纹 |
| 测试与真实验证 | [x] | Windows：`cargo test -p mz-ffi` **6 passed**、clippy 通过、`mz_ffi.dll` 重建；`flutter analyze` 无问题、`flutter test` **29 passed**（新增 2 项平台纹理 widget 测试、MethodChannel 桥单测、真实 DLL 冒烟断言 `platform-texture` 与 C ABI 导出符号）；Debian：`cargo test -p mz-ffi` 6 passed、`cargo test -p mz-linux --lib` 5 passed、`flutter build linux --debug` 成功并打包 `bundle/lib/libmz_ffi.so`；双 Xvfb 真实端到端（`mz-linux-host --direct` + Flutter 主控直连）显示远程桌面 `RGBA 纹理 #109 · 1280×720`，日志 `MZ_PLATFORM_TEXTURE register/unregister`、主机 H.264 视频轨就绪、鼠标/按键输入注入（远程指针 `x:600 y:235`、xev 收到 Button/KeyPress）、断开后回连接页且进程存活；TOFU 持久化指纹变化拒绝复核通过；`cargo deny`/`audit` 401 依赖 0 漏洞 |
| 说明与限制 | [x] | Linux 平台纹理为软件像素缓冲（`FlPixelBufferTexture` 上传），非 DMA-BUF/GL 零拷贝；Windows 软件像素缓冲纹理桥未运行验证且 D3D11VA 硬件共享纹理未实现；真实被控端长时/1080p+ 帧率/CPU/内存/时延基准未做；设备码模式真实会话、IME/Unicode/CapsLock、相对指针/手势、OS 全屏/真实显示器枚举、音频播放端（L12）、文件面板（L11）、LX-8 Wayland、T3.8 锁屏/UAC 等沿用后续；残余风险见 `docs/security-review.md` L16 |

**验证记录：**

- Windows（2026-12-24，cargo 1.100.1，VS dev shell，`OPENH264_NO_ASM=1`，`CARGO_TARGET_DIR=...\cargo-target`）：
  - `cargo test -p mz-ffi` → `6 passed; 0 failed`；`cargo clippy -p mz-ffi --all-targets -- -D warnings` → 通过；`cargo build -p mz-ffi` → 成功产出 `mz_ffi.dll`；
  - `cl /nologo /c /std:c++17 /EHsc /W4 /WX /wd4100 /DUNICODE /D_UNICODE /DNOMINMAX /D_HAS_EXCEPTIONS=0` 语法检查 `windows/runner/mz_texture_bridge.cpp` → 通过（无 `cmake.exe`，未执行 `flutter build windows`）；
  - `MZ_FFI_LIB_PATH=<target>/debug/mz_ffi.dll flutter analyze` → `No issues found!`；`flutter test --reporter expanded` → `29 passed`；
  - `cargo deny check licenses advisories bans` → `advisories ok, bans ok, licenses ok`；`cargo audit` → 401 个依赖、0 漏洞（exit 0）。
- Debian（2026-12-24，10.0.0.108，Flutter 3.50.4）：`cargo test -p mz-ffi` → `6 passed`；`cargo test -p mz-linux --lib` → `5 passed`；`flutter build linux --debug` → 成功并打包 `bundle/lib/libmz_ffi.so`；双 Xvfb 真实直连端到端通过（截图与日志见验证记录文件）。
- 验证记录文件：`docs/screenshots/desktop-platform-texture/verification.txt` 新建（含 `linux-session-texture.png`、`linux-after-disconnect.png`、`linux-tofu-mismatch.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`apps/linux/README.md`、`crates/mz-linux/README.md`、`docs/privacy.md`（平台纹理/原生拷贝不落盘）、`docs/security-review.md`（§5.19、L16、检查表）、`docs/architecture.md`（§4.5）、`docs/dev-setup.md`、`docs/development-plan.md` 本文档与 FD-4/FD-5/FD-6。

下一步：Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 基准；T4.4 完善（IME/Unicode/CapsLock、相对指针/手势）；设备码模式真实会话与服务器地址配置、OS 窗口全屏/真实显示器枚举；LX-8 Wayland、T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）、音频播放端（L12）与文件传输面板（L11）、安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.35 执行记录：设备码模式真实 FFI 会话与信令服务器地址配置（T4.5/T4.3）（2026-12-24）

按 10.34 的下一步补齐设备码模式真实会话：在设置页新增仅内存的信令服务器地址配置（默认 `ws://127.0.0.1:8080/ws`，严格校验 `ws://`/`wss://`），动态库可用时设备码连接改为启动真实 Rust FFI 会话；直连模式保持原行为：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 信令服务器配置与校验 | [x] | `AppState.signalingUrl`（默认 `ws://127.0.0.1:8080/ws`，仅内存不落盘）+ `validateSignalingUrl`/`parseSignalingUrl`（仅 `ws://`/`wss://`，拒绝空值/非法格式/用户名密码/查询参数/片段，无路径补齐 `/ws`，IPv6 方括号）；设置页「网络与直连」新增「信令服务器地址（设备码模式）」输入框（`MzTextField`，实时更新并说明不写入磁盘） |
| 设备码模式真实 FFI 会话 | [x] | `tryConnect` 校验设备码/密码后，若 `nativeBridge` 可用则校验 `signalingUrl` 并以 `FfiConnectRequest { wsUrl, deviceId, password, controllerName:'猫爪远程 PC 主控', enableVideo:true, enableAudio:false, tlsFingerprint:null }` 启动真实会话（信令地址非法时报错且不发起连接）；抽取 `_launchNativeSession` 统一直连/设备码启动；诊断 ipFamily（IPv4/IPv6/信令服务器）与 remoteCandidate 按信令主机设置；修复 `stats` 事件覆盖平台纹理/软件解码 codec 标记的问题；未加载动态库仍为模拟握手 |
| 测试与真实验证 | [x] | Windows：`flutter analyze` 无问题、`flutter test` **33 passed**（新增 4 项：地址校验与规范化、设备码真实 FFI+平台纹理+stats codec 保持、非法信令地址拒绝且不发起连接、设置页编辑信令地址）；Debian：`flutter build linux --debug` 成功；真实应用端到端（`mz-linux-host --bind 0.0.0.0:18080` 明文网关 + 设置页改为 `ws://127.0.0.1:18080/ws` + 设备码 `MZ-CODE-LX`/`123456`）建立真实会话显示 `Rust FFI · RGBA 纹理 #87 · 1280×720`，被控端记录 H.264 视频轨就绪、鼠标/按键注入（远程指针 `x:600 y:235`）、断开结束；日志 `MZ_PLATFORM_TEXTURE register/unregister`；应用日志 `远端电脑 MZ-CODE-LX · Rust FFI`、`P2P 直连 54 ms` |
| 说明与限制 | [x] | 信令服务器地址仅内存（重启恢复默认）；真实端到端验证使用回环 `ws://` 本地网关（8080 被系统 nginx 占用改用 18080 并在界面配置），`wss://` 信令（Cloudflare Tunnel/自建 `mz-signaling`）真实联调需部署环境与证书，Dart 侧仅覆盖地址校验与 `ws://` 真实连接；`wss://` 设备码模式使用系统信任根 TLS 校验（非 TOFU 指纹固定，直连模式仍为 TOFU）；设备码模式自动重连、真实 TURN 回落仍待后续；Windows 平台纹理、D3D11VA/GPU 共享纹理、Linux 零拷贝纹理与性能基准等沿用 10.34 遗留项；残余风险见 `docs/security-review.md` L16 |

**验证记录：**

- Windows（2026-12-24，Flutter 3.50.4，`MZ_FFI_LIB_PATH=...\debug\mz_ffi.dll`）：`flutter analyze` → `No issues found!`；`flutter test --reporter expanded` → `33 passed`（11 direct + 4 native_bridge 含 `FFI_BRIDGE_OK` + 10 native_session + 8 widget）；Rust 本轮无变更（沿用 `cargo test -p mz-ffi` 6 passed、clippy、`cargo deny`/`audit` 401 依赖 0 漏洞）。
- Debian（2026-12-24，10.0.0.108）：同步源码后 `flutter build linux --debug` 成功；双 Xvfb 真实设备码模式端到端通过（截图 `linux-device-code-settings.png`/`linux-device-code-filled.png`/`linux-device-code-session.png`/`linux-device-code-after-disconnect.png` 与日志见验证记录文件）。
- 验证记录文件：`docs/screenshots/desktop-device-code/verification.txt` 新建。
- 文档同步：`README.md`、`apps/desktop/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.20、L16、检查表）、`docs/architecture.md`（§4.5）、`docs/development-plan.md` 本文档与 FD-5。

### 10.36 执行记录：T4.4 输入完善（扩展键位、Unicode 字符、相对指针与快捷键说明）（2026-12-24）

按 10.35 的下一步补齐 T4.4 输入能力：主控端扩展 CapsLock/NumLock/小键盘/F1–F24 等键位映射与非 ASCII 单码点 Unicode 字符发送，被控端 Windows/Linux 分别接入 Unicode 注入或空闲键位临时映射，并在会话工具栏加入相对指针模式与快捷键说明弹窗：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 主控端键盘映射与 Unicode | [x] | `native_remote_view.dart`：`_x11SpecialKeys` 新增 CapsLock/NumLock/ScrollLock/PrintScreen/Pause/ContextMenu、数字小键盘 0–9 与 `+ - * / .`、F13–F24；`keysymForKeyboardEvent` 对单码点非 ASCII 字符发送 X11 Unicode keysym（`0x01000000 + 码点`，支持代理对 emoji），ASCII 保持小写归一 + 显式 Shift，多码点组合忽略 |
| 相对指针与快捷键说明 UI | [x] | `AppState` 新增 `relativePointer`、`toggleRelativePointer()`（开启时远端指针重置 0.5/0.5 并发送 mouse_move）、`sendNativePointerMoveRelative(dx,dy)`（累加钳位）；`NativeRemoteView` 相对模式下按 `event.delta / 内容区域` 转发位移、按下/抬起不再绝对定位；会话工具栏新增「相对指针/绝对指针」与「快捷键」按钮；`showShortcutHelpDialog` 展示鼠标/键盘/功能键/锁定与小键盘/安全注意（Ctrl+Alt+Del 无法捕获注入）/尚未支持（IME 组合输入、多指手势、剪贴板/文件） |
| 被控端输入注入（Windows/Linux） | [x] | Windows `mz-win-core::input`：`keysym_to_vk` 新增 CapsLock/NumLock/ScrollLock/Print/Pause/ContextMenu/小键盘/F13–F24；X11 Unicode keysym 经 `SendInput` `KEYEVENTF_UNICODE` 发送 UTF-16 码元（`unicode_units_from_keysym` 处理代理对，释放忽略）。Linux `mz-linux::x11`：连接时记录最高位空闲 keycode，Unicode 或 keymap 未覆盖 keysym（如 F13–F24）经 `inject_keysym_via_spare` 临时映射（保留到下一次不同 keysym，`Drop` 恢复）并 XTEST 注入；新增 `unicode_codepoint` 与 Xvfb 真实注入集成测试 |
| 测试与验证 | [x] | Windows：`cargo test -p mz-win-core input::tests` **5 passed**（含扩展键位与 Unicode 代理对单测）、clippy 通过；`flutter analyze` 无问题、`flutter test` **36 passed**（新增 3 项：扩展键位/Unicode 映射、相对指针模式、快捷键弹窗）；Debian：`cargo test -p mz-linux --lib` **7 passed**（含 Xvfb Unicode keysym 真实注入测试）、`flutter build linux --debug` 成功；双 Xvfb 真实端到端（设备码模式连接 `mz-linux-host`）xev 收到 Caps_Lock（切换后 `a` 变 `A`）、Num_Lock/KP_1、F13（keycode 248 临时映射 `keysym 0xffca`）与 `A`，相对指针按 `mousemove_relative -- 20 10` 累加移动（远端指针 640,360→659,369，首次被 X11 合并），快捷键弹窗打开/关闭正常，断开后 `MZ_PLATFORM_TEXTURE unregister` 与会话结束 |
| 说明与限制 | [x] | Windows 端 Unicode/扩展键位注入仅经纯函数单测与 clippy（未在真实 Windows 桌面按键注入验证）；IME 中文组合输入（候选词上屏）未实现（仅支持 Flutter 交付的单码点字符）；多指手势/触控板捏合、剪贴板文本同步未做；`wss://` 信令真实联调与自动重连、Windows 平台纹理/D3D11VA 共享纹理、Linux 零拷贝纹理与性能基准等沿用 10.34/10.35 遗留项；残余风险见 `docs/security-review.md` L16 |

**验证记录：**

- Windows（2026-12-24）：`cargo test -p mz-win-core input::tests` → `5 passed`；`cargo clippy -p mz-win-core --all-targets -- -D warnings` → 通过；`flutter analyze` → `No issues found!`；`flutter test --reporter expanded` → `36 passed`（11 direct + 4 native_bridge 含 `FFI_BRIDGE_OK` + 13 native_session + 8 widget）。
- Debian（2026-12-24，10.0.0.108）：`DISPLAY=:96 cargo test -p mz-linux --lib` → `7 passed`（含 `x11::tests::injects_unicode_keysym_when_display_available`）；`flutter build linux --debug` 与 `cargo build -p mz-linux --bin mz-linux-host` 成功；双 Xvfb 真实端到端通过（xev 键位日志、相对指针坐标、快捷键弹窗截图见验证记录文件）。
- 验证记录文件：`docs/screenshots/desktop-input/verification.txt` 新建（含 `linux-input-session.png`、`linux-input-shortcuts.png`、`linux-input-relative-pointer.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`crates/mz-linux/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.21、L16、检查表）、`docs/architecture.md`（§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 基准；IME 中文组合输入（隐藏 TextInput/平台 IME）与多指手势/剪贴板文本同步；`wss://` 信令服务器真实联调与设备码模式自动重连、OS 窗口全屏/真实显示器枚举；LX-8 Wayland、T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）、音频播放端（L12）与文件传输面板（L11）、安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.37 执行记录：T4.8/L11 文件传输面板与 Linux 被控端文件接收（2026-12-24）

按 10.36 的下一步补齐 T4.8/L11 文件传输入口：Rust FFI 暴露真实文件发送，Flutter 会话工具栏「文件」按钮改为文件传输弹窗（本地路径输入 + 发送记录），Linux 被控端 `mz-linux-host` 新增 `--file-dir` 复用 `mz_lan::FileReceiver` 接收文件：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| Rust FFI 文件发送 | [x] | `crates/mz-ffi/src/api.rs`：`init_app` 能力新增 `file-transfer`；`SessionEntry` 增加文件命令通道（`mpsc::UnboundedSender<FileSendCommand>` + `oneshot` 回执），会话引擎在已连接时调用 `mz_lan::send_file(&control, &file_channel, path, file_id, 120s)` 并返回 `FfiFileSendResult { file_id, name, size, sha256, resumed_from, chunks_sent }`；新增公开 API `send_file(session_id, path, file_id?)`（空 `file_id` 自动生成 UUID，空路径/未知会话/未连接返回中文错误）；FRB 2.13.0 绑定重新生成（Dart `sendFile`/`FfiFileSendResult`） |
| Flutter 主控端文件传输面板 | [x] | `native_bridge.dart` 新增 `NativeSessionTransport.sendFile`/`FrbNativeTransport.sendFile`/`NativeSessionConnection.sendFile`（无会话/已关闭抛 `StateError`）；`app_state.dart` 新增 `FileTransferEntry` 与 `fileTransfers`（仅内存、会话级）、`sendingFile` 并发保护、`formatFileSize`、`sendFileToHost(rawPath)`（空路径 Toast、非真实会话拒绝、sending→done/failed 状态更新与 Toast、断开/新会话清空）；新增 `widgets/file_transfer_dialog.dart`（路径输入框、发送按钮、说明文案、本次记录列表：状态/大小/分块数/SHA-256 前 8 位/断点续传、关闭按钮）；`pages/session_page.dart` 工具栏「文件」按钮打开该弹窗；快捷键弹窗「尚未支持」移除文件传输条目 |
| Linux 被控端文件接收 | [x] | `crates/mz-linux/src/host.rs`：`LinuxHostOptions.file_transfer_dir`；`HostReply.file_control` 将 `FileOffer/FileAccept/FileReject/FileComplete/FileResult` 交由 `FileReceiver::on_control` 并回发回复；会话内取 `file` DataChannel 处理二进制分块（`on_chunk` 回发 `FileAccept/FileResult`）；未启用 `--file-dir` 时对 `FileOffer` 回 `FileReject{reason:"file_transfer_disabled"}`；启动打印 `文件接收已启用（64KB 分块 + SHA-256 校验 + 断点续传） dir=...`；`src/bin/mz-linux-host.rs` 新增 `--file-dir <目录>` 与帮助文案 |
| 测试与验证 | [x] | Windows：`cargo test -p mz-ffi` **7 passed**（新增 `sends_file_to_local_host_over_ffi_session`：真实本地 `HostRuntime` + `FileReceiver` 接收 135 KB 文件、`chunks_sent=3`、SHA-256 一致、空路径/未知会话报错）；`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过；FRB 重新生成；`flutter analyze` 无问题、`flutter test` **38 passed**（新增 `native_bridge` 文件转发/关闭后拒绝断言与 2 项文件传输面板 widget 测试）；Debian：`cargo test -p mz-ffi` **7 passed**、`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端（设备码模式连接 `mz-linux-host --file-dir /tmp/t437_recv`）经文件面板发送 100041 字节 `/tmp/t437_send.txt`，接收文件 SHA-256 `172a853e…fb1ee` 与源一致、无残留 `.part`，弹窗显示 `已完成 / 97.7 KB · 2 个分块 · SHA-256 172a853e…` 与 Toast，host 日志 `file_accept`/`file_result`，断开后 `会话结束，等待下一个主控端连接` |
| 说明与限制 | [x] | 仅支持「主控端路径输入 → 加密 `file` DataChannel → 被控端 `--file-dir` 目录」单向发送；未实现图形文件选择器、进度百分比/取消/暂停、被控端到主控端文件回传与拖拽发送；Windows 被控端沿用 T3.9 `--file-dir`（本轮未重跑 Windows 被控端 E2E）、Windows `flutter build windows` 仍受 VS 组件限制未实跑；Android 文件面板未接入；断点续传由 `mz-lan` 单测与 FFI 集成测试覆盖，E2E 未单独验证中断续传；残余风险见 `docs/security-review.md` L11 与 L16 |

**验证记录：**

- Windows（2026-12-24，`MZ_FFI_LIB_PATH=...\debug\mz_ffi.dll`）：`cargo test -p mz-ffi` → `7 passed`；`cargo clippy -p mz-ffi --all-targets -- -D warnings` → 通过；`cargo build -p mz-ffi` 重建 DLL；`flutter analyze` → `No issues found!`；`flutter test --reporter expanded` → `38 passed`（11 direct + 4 native_bridge 含 `FFI_BRIDGE_OK` + 15 native_session + 8 widget）。
- Debian（2026-12-24，10.0.0.108）：`cargo test -p mz-ffi` → `7 passed`；`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端通过（文件面板发送 `/tmp/t437_send.txt` → `/tmp/t437_recv/t437_send.txt`，SHA-256 一致，host 日志与 5 张截图见验证记录文件）。
- 验证记录文件：`docs/screenshots/desktop-file-transfer/verification.txt` 新建（含 `linux-file-transfer-session.png`、`linux-file-transfer-toolbar.png`、`linux-file-transfer-input.png`、`linux-file-transfer-done.png`、`linux-file-transfer-after-disconnect.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`crates/mz-linux/README.md`、`crates/mz-lan/README.md`、`docs/privacy.md`、`docs/security-review.md`（TB4、§5.22、L11、L16、检查表）、`docs/architecture.md`（§4.4/§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：文件传输补齐图形文件选择器、发送进度/取消/暂停、被控端到主控端文件回传与逐文件确认/磁盘空间检查（L11），接入 Android 文件面板；IME 中文组合输入（隐藏 TextInput/平台 IME）、多指手势与剪贴板文本同步；`wss://` 信令服务器真实联调与设备码模式自动重连、OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.38 执行记录：PC 主控端真实会话意外断开自动重连（T4.5/T5.6）（2026-12-24）

按 10.37 的下一步补齐 `autoReconnect` 设置项（此前仅界面开关无实际行为）与 Android T5.6 对齐的 PC 会话稳定性：真实 FFI 会话意外断开后自动重连最多 3 次，重连失败后返回连接页并提示：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 自动重连状态机 | [x] | `app_state.dart`：`maxReconnectAttempts=3`、`reconnecting`、`reconnectAttempt`、`reconnectDelay`（可注入，默认 2 秒）、`_reconnectTimer`、`_lastConnectRequest`（仅内存保存连接请求用于重放，断开/最终失败/退出/新连接清除）；`_openNativeConnection` 供首次连接与重连共用；`_onNativeClosed` 在会话意外断开且 `autoReconnect` 开启时记录历史、保留会话页并 `_beginReconnect()`（Toast `连接中断，正在重连（1/3）…`）；重连尝试失败按 `error`+`closed` 计数（`正在重连（n/3）…`），达 3 次后 `_failReconnect` 返回连接页并显示 `自动重连失败：<原因>`；重连成功 `connected` 时清零状态并 Toast `已重新连接 <对端> · SAS <6 位>`；重连期间 `connecting` 事件不弹四步握手遮罩、`error` 事件不切回连接页；`disconnect()` 取消定时器并清除请求（关闭 `autoReconnect` 或手动断开不重连） |
| 重连界面 | [x] | `session_page.dart`：新增 `_ReconnectingView`（深色背景 + 进度指示 + `连接中断，正在重连（n/3）…` + 最近错误/取消提示），会话页在 `nativeSessionActive=false && reconnecting=true` 时显示该视图而非回退模拟桌面；顶部状态条在重连期间显示 `正在重连`；底部工具栏保留「断开」用于取消重连 |
| 测试与验证 | [x] | Windows：`flutter analyze` 无问题、`flutter test` **40 passed**（新增 2 项：意外断开→重连成功→再次断开 3 次失败退出；`autoReconnect=false` 不重连与重连期间手动断开取消定时器；原异常断开用例显式关闭自动重连保留原断言）；Debian：`flutter build linux --debug` 成功；双 Xvfb 真实端到端（设备码模式连接 `mz-linux-host --bind 0.0.0.0:18084`）杀宿主并重启后应用约 17 秒检测到连接丢失并显示重连界面（截图 `linux-reconnect-reconnecting.png`），2 秒延迟后第 1 次重连成功（Toast `已重新连接 Linux 工作站 · SAS 462214`、平台纹理恢复 `RGBA 纹理 #3`、新宿主日志出现第二个 `收到主控连接请求 session_id=26b0b3e1-…`）；宿主保持不可达时 3 次重连失败后返回连接页显示 `自动重连失败：连接失败`（截图 `linux-reconnect-failed.png`） |
| 说明与限制 | [x] | 仅真实 FFI 会话自动重连（未加载动态库的模拟会话不重连）；固定 2 秒间隔、最多 3 次、无指数退避与 ICE restart（每次重连创建新 FFI 会话/WebRTC 连接）；意外断开检测依赖 WebRTC/DataChannel 状态超时（本地杀宿主实测约 17 秒）；`wss://` 信令真实部署联调、跨网络切换与 Windows 端实跑未做；重连请求含内存密码仅在会话生命周期保留；残余风险见 `docs/security-review.md` §5.23、L16 |

**验证记录：**

- Windows（2026-12-24，`MZ_FFI_LIB_PATH=...\debug\mz_ffi.dll`）：`flutter analyze` → `No issues found!`；`flutter test --reporter expanded` → `40 passed`（11 direct + 4 native_bridge 含 `FFI_BRIDGE_OK` + 17 native_session + 8 widget）；Rust 本轮无变更（沿用 `cargo test -p mz-ffi` 7 passed、clippy 通过）。
- Debian（2026-12-24，10.0.0.108）：`flutter build linux --debug` 成功；双 Xvfb 真实端到端通过（重连成功与 3 次失败退出两个场景，宿主日志两次独立会话与 4 张截图见验证记录文件）。
- 验证记录文件：`docs/screenshots/desktop-reconnect/verification.txt` 新建（含 `linux-reconnect-connected.png`、`linux-reconnect-reconnecting.png`、`linux-reconnect-reconnected.png`、`linux-reconnect-failed.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.23、L16、检查表）、`docs/architecture.md`（§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐图形文件选择器、发送进度/取消/暂停、被控端到主控端文件回传与逐文件确认/磁盘空间检查（L11），接入 Android 文件面板；IME 中文组合输入（隐藏 TextInput/平台 IME）、多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.39 执行记录：PC 主控端与 Linux 被控端剪贴板文本双向同步（T3.5/T4.4）（2026-12-24）

按 10.38 的下一步补齐剪贴板文本双向同步（此前会话工具栏「剪贴板」仅 Toast 占位，Windows 被控端已有 T3.5 剪贴板逻辑但 PC 主控端 FFI 未接入，Linux 被控端未实现）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| Rust FFI 剪贴板事件与发送 | [x] | `crates/mz-ffi/src/api.rs`：`FfiSessionEvent` 新增 `clipboard` 字段（仅 `kind="clipboard"` 时非空，不写日志）、`init_app` 能力新增 `clipboard`；控制消息循环处理 `ControlMessage::Clipboard` → `truncate_clipboard` 截断并发出事件；`SessionEntry.clipboard_tx` 与会话通道 `SessionChannels`；新增公开 API `send_clipboard(session_id, text)`（会话存在/通道已打开/非空校验，经控制 DataChannel 发送）；新增真实本地 `HostRuntime` 集成测试 `exchanges_clipboard_text_with_local_host_over_ffi_session`（双向收发、空文本/未知会话报错）；FRB 2.13.0 重新生成（Dart `sendClipboard`/`FfiSessionEvent.clipboard`） |
| Flutter 主控端同步与工具栏 | [x] | `native_bridge.dart` 新增 `NativeSessionTransport.sendClipboard`/`FrbNativeTransport.sendClipboard`/`NativeSessionConnection.sendClipboard`（无会话/已关闭抛 `StateError`）；`app_state.dart` 新增可注入 `readClipboard`/`writeClipboard`（默认 Flutter `Clipboard`）、会话 `connected` 时启动 700ms 轮询并读取基线（连接前已有内容不发送）、本地变化经 FFI 发送、收到 `clipboard` 事件写入本地并去回声、关闭设置时仅跟踪不发送且忽略远端、断开/重连/退出停止并清空状态；`toggleClipboardSync()`；`session_page.dart` 工具栏「剪贴板」改为切换开关并 Toast `剪贴板同步已开启/已关闭` |
| Linux 被控端 X11 剪贴板 | [x] | 新增 `crates/mz-linux/src/clipboard.rs`（`X11Clipboard` 后台线程：独立 X11 连接 + 隐藏窗口作为 `CLIPBOARD` 选区所有者响应 `TARGETS`/`UTF8_STRING`/`TEXT`/`STRING`，第二条只读连接 250ms 轮询外部选区并读取文本，200ms 超时/忽略 `INCR`，去回声，`Drop` 释放选区与窗口）；`host.rs` 会话内初始化并把主控文本设为选区、把本机变化以 `ControlMessage::Clipboard` 发回主控端（日志仅字符数）；`lib.rs` 导出；新增 Xvfb + xclip 集成测试 `writes_and_reads_x11_clipboard_when_display_available` |
| 测试与验证 | [x] | Windows：`cargo test -p mz-ffi` **8 passed**（含剪贴板双向集成测试）、clippy 通过、DLL 重建、FRB 重新生成；`flutter analyze` 无问题、`flutter test` **41 passed**（新增 `native_bridge` 剪贴板转发/关闭拒绝/能力断言与 1 项剪贴板同步 widget 测试）；Debian：`cargo test -p mz-linux --lib` **8 passed**（含 xclip 集成测试）、`cargo test -p mz-ffi` **8 passed**、`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb + `xclip` 真实端到端四场景通过（主控→被控 `来自主控剪贴板 2026-12-24`、被控→主控 `来自被控端剪贴板 2026-12-24`、点击工具栏关闭后忽略远端 `关闭同步后的远端剪贴板`、重新开启后同步 `重新开启后的远端剪贴板`；host 日志 `已应用主控端剪贴板文本到 Linux CLIPBOARD chars=18` / `已发送 Linux 剪贴板文本到主控端 chars=19`） |
| 说明与限制 | [x] | 仅纯文本（单条上限 8000 UTF-16 码元、超长截断）；主控轮询 700ms、Linux 被控轮询 250ms；连接前剪贴板不主动发送；关闭同步后不发送/不写入（仍跟踪基线）；Linux 被控仅请求 `UTF8_STRING` 且不支持 `INCR` 大文本；真实桌面剪贴板管理器/Wayland 与 Windows 应用 E2E 未重跑（Windows 剪贴板通道经 FFI 本地 HostRuntime 测试验证）；内容不写日志/不落盘；残余见 `docs/security-review.md` §5.24 与 L16 |

**验证记录：**

- Windows（2026-12-24，`MZ_FFI_LIB_PATH=...\debug\mz_ffi.dll`）：`cargo test -p mz-ffi` → `8 passed`；`cargo clippy -p mz-ffi --all-targets -- -D warnings` → 通过；`flutter analyze` → `No issues found!`；`flutter test --reporter expanded` → `41 passed`（11 direct + 4 native_bridge 含 `FFI_BRIDGE_OK` 与 `clipboard` 能力 + 18 native_session + 8 widget）。
- Debian（2026-12-24，10.0.0.108）：`DISPLAY=:96 cargo test -p mz-linux --lib` → `8 passed`（含 X11 剪贴板测试）；`cargo test -p mz-ffi` → `8 passed`；`flutter build linux --debug` 成功；双 Xvfb + xclip 真实端到端四场景通过（截图与日志见验证记录文件）。
- 验证记录文件：`docs/screenshots/desktop-clipboard/verification.txt` 新建（含 `linux-clipboard-connected.png`、`linux-clipboard-controller-to-host.png`、`linux-clipboard-host-to-controller.png`、`linux-clipboard-toggle-off.png`、`linux-clipboard-toggle-on.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`crates/mz-linux/README.md`、`docs/privacy.md`、`docs/security-review.md`（TB4、§5.24、L16、检查表）、`docs/architecture.md`（§4.5）、`docs/protocol.md`、`docs/development-plan.md` 本文档与 FD-5。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐图形文件选择器、发送进度/取消/暂停、被控端到主控端文件回传与逐文件确认/磁盘空间检查（L11），接入 Android 文件面板；远端画面内联输入法组合（候选词/内联组合）与多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.40 执行记录：PC 主控端文本输入面板（本地输入法组合中文/ASCII/符号/换行发送）（T4.4）（2026-12-24）

按 10.39 的下一步补齐中文/符号文本输入入口：新增会话工具栏「文本」面板，在本地使用系统输入法/粘贴完成组合后整段逐字符发送到远端当前焦点窗口：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 文本逐字符发送 | [x] | `app_state.dart`：新增 `maxTextInputRunes=4096` 与 `sendNativeText(text)`（未连接返回 0）：逐 Unicode 标量生成键事件经 `sendInput` 发出，`\n`→Return、`\t`→Tab、`\r` 与控制字符忽略；ASCII 按 US 布局发送，大写字母与 `! " # $ % & ( ) * + : < > ? @ ^ _ { | } ~` 自动发送 `Shift_L + 未 Shift 键位` 组合（按下 Shift→键、释放逆序）；非 ASCII 发送 X11 Unicode keysym（`0x01000000 + 码点`，含中文全角标点/emoji）；发送后 Toast `已发送 N 个字符到远端`，超过 4096 截断提示 |
| 文本输入面板与工具栏 | [x] | 新增 `widgets/text_input_dialog.dart`（多行 `TextField` 3–5 行、自动聚焦、支持本地输入法组合/粘贴、发送文本/关闭按钮、空文本与未连接提示、发送后清空并保持焦点、布局与 Shift/Unicode/换行/4096 字符说明）；`session_page.dart` 工具栏「剪贴板」与「诊断」之间新增「文本」按钮；快捷键说明弹窗更新「键盘」「尚未支持」行 |
| 测试与验证 | [x] | Windows：`flutter analyze` 无问题、`flutter test` **42 passed**（新增文本输入面板 widget 测试：空文本提示、`你好，World!\n` 的 24 个键事件序列含中文 Unicode keysym、Shift 组合、Return 与 Toast/清空/关闭）；Rust 本轮无变更（沿用 `mz-ffi` 8 passed/clippy）；Debian：`flutter build linux --debug` 成功；双 Xvfb + `xev` 真实端到端：`Hi!`+Return+`ok` 发送后 xev 收到 Shift_L/H/i/Shift_L/exclam/Return/o/k（state 0x1 正确）；剪贴板粘贴 `你好！中文` 发送后 xev 经空闲 keycode 248 收到 Unicode keysym `0x1004f60/0x100597d/0x100ff01/0x1004e2d/0x1006587`，Toast `已发送 5 个字符到远端` 且输入框清空 |
| 说明与限制 | [x] | 输入法组合在主控端弹窗内完成（本地输入法/粘贴提交后整段发送），不支持远端画面内联候选词/组合输入；不支持 Ctrl 组合键文本（继续用实体键盘）；ASCII 按 US 布局映射；非 ASCII 依赖被控端/应用对 X11 Unicode keysym 的支持（Windows SendInput Unicode 已实现；Linux XTEST 临时键位映射已用 xev 验证 keysym 到达，具体桌面应用兼容性未逐一验证）；单次 4096 字符截断；Windows 应用 E2E 未重跑；残余见 `docs/security-review.md` §5.25 与 L16 |

**验证记录：**

- Windows（2026-12-24，`MZ_FFI_LIB_PATH=...\debug\mz_ffi.dll`）：`flutter analyze` → `No issues found!`；`flutter test --reporter compact` → `42 passed`（11 direct + 4 native_bridge 含 `FFI_BRIDGE_OK` 与 `clipboard` 能力 + 19 native_session + 8 widget）。
- Debian（2026-12-24，10.0.0.108）：`flutter build linux --debug` 成功；双 Xvfb + xev 真实端到端通过（ASCII/Shift/换行与中文全角标点 Unicode keysym 日志见验证记录文件）。
- 验证记录文件：`docs/screenshots/desktop-text-input/verification.txt` 新建（含 `linux-text-dialog.png`、`linux-text-typed.png`、`linux-text-sent-ascii.png`、`linux-text-paste.png`、`linux-text-sent-zh.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.25、L16、检查表）、`docs/architecture.md`（§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐图形文件选择器、被控端到主控端文件回传与逐文件确认/磁盘空间检查（L11），接入 Android 文件面板；远端画面内联输入法组合与多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.41 执行记录：文件传输进度显示、暂停/继续与取消（保留断点续传）（T4.8/L11）（2026-12-24）

按 10.40 的下一步补齐文件传输的进度/暂停/取消能力：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 协议与 `mz-lan` 控制 | [x] | `mz-core::stream::ControlMessage` 新增 `FileCancel { id }`（`file_cancel`）并更新 `kind`/脱敏 `Debug`；`mz-lan::file_transfer` 新增 `FileTransferControl`（暂停/继续/取消原子标志 + 50ms `wait_cancelled`）、`FileSendProgress { total_bytes, sent_bytes, resumed_from, chunks_sent }` 与 `send_file_controlled(..., on_progress)`：等待 `FileAccept` 时 `select!` 响应取消并发送 `FileCancel`；分块循环每块前检查取消/暂停（暂停时 50ms 循环等待可被取消打断），accept 后回调初始进度、每块回调进度、发完检查取消再发 `FileComplete`；`send_file` 保持原签名转调默认控制；`FileReceiver::on_control` 处理 `FileCancel`（`sync_all`、清除活动、保留 `.part` 分片供下次同内容 offer 续传）；Win/Linux host `handle_control_message` 将 `FileCancel` 路由到文件控制消息；`lib.rs` 导出新类型 |
| Rust FFI | [x] | `FfiSessionEvent` 新增 `file_id`/`file_sent_bytes`/`file_total_bytes`/`file_chunks_sent`（`kind="file_progress"`，不写日志）；`SessionEntry.file_control` 记录活动传输（同会话拒绝并发发送）；`send_file` 传递控制句柄并在完成后清理；会话文件分支调用 `send_file_controlled` 并以 120ms 节流（首块/末块必发）发出 `file_progress`；新增 `cancel_file_transfer(session_id, file_id)` 与 `pause_file_transfer(session_id, file_id, paused)` 同步 API；FRB 2.13.0 重新生成（Dart `cancelFileTransfer`/`pauseFileTransfer` 与事件新字段） |
| Flutter 主控端进度/暂停/取消 UI | [x] | `native_bridge.dart` 新增 `NativeSessionTransport.cancelFileTransfer`/`setFileTransferPaused` 与 `NativeSessionConnection` 同名方法（无会话/已关闭抛 `StateError`）；`app_state.dart`：`FileTransferEntry` 新增 `sentBytes` 与 `cancelled` 状态，`sendFileToHost` 使用 `f-<微秒>` 文件 ID 并记录 `_activeFileTransferId`，新增 `fileTransferPaused`、`cancelFileTransfer()`、`toggleFileTransferPause()`（Toast 暂停/继续）、`_onFileProgress` 更新进度字段、取消错误标记 `cancelled` 与 Toast `已取消发送文件：<名称>`；`file_transfer_dialog.dart` 进行中记录显示 `发送中 N% / 已暂停`、`已发送 x / total · n 个分块`、`LinearProgressIndicator` 进度条与「暂停发送/继续发送」「取消发送」按钮，`cancelled` 记录显示已取消与断点续传提示 |
| 测试与验证 | [x] | `mz-lan` 新增 `receiver_cancel_keeps_partial_for_resume` 与 `transfer_control_flags_pause_resume_and_cancel`；`mz-ffi` 既有文件测试增加进度事件/未知会话取消暂停断言，新增 `cancels_pauses_and_resumes_file_transfer_over_ffi_session`（真实本地主机逐块 3ms 延迟，160 分块文件：暂停 350ms 无新进度、继续后进度增长、取消返回含「取消」错误且 `.part` 保留、新 ID 重发 `resumed_from>0` 续传完成且 SHA-256 一致）；Flutter 新增进度/暂停/取消 widget 测试；Windows：`mz-lan` **24 passed**、`file_transfer_flow` **2 passed**、`mz-ffi` **9 passed**、`mz-win-core` **40 passed**、clippy 通过、FRB/DLL 更新、`flutter analyze` 无问题、`flutter test` **43 passed**；Debian：`mz-lan` **24**、`mz-ffi` **9**、`mz-linux --lib` **8**、host 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端（384MB 稀疏文件：进度 `75.8 MB / 384.0 MB · 1207 个分块`、暂停后 `.part` 79101952 字节 1.5 秒不变、继续后增长、取消保留 88145920 字节 `.part` 与已取消 UI；24MB 文件完成 SHA-256 一致、重复发送显示 `断点续传 @ 24.0 MB · 0 个分块` 幂等完成） |
| 说明与限制 | [x] | 进度按 120ms 节流；暂停时间计入 120 秒总超时；同会话单文件发送；文件发送期间会话循环仍独占控制通道 `poll()`（既有行为）；取消时尽力发送 `FileCancel`（1s 超时），接收端保留 `.part` 不自动清理；图形文件选择器、被控端到主控端文件回传、Android 文件面板仍待后续；Debug 构建下 384MB 实测约 2–3MB/s 故 UI 未等待大文件续传完成（续传完成由 FFI 集成测试与 24MB 幂等 UI 记录覆盖）；Windows 应用 E2E 未重跑；残余见 `docs/security-review.md` §5.26 与 L11/L16 |

**验证记录：**

- Windows（2026-12-24）：`cargo test -p mz-lan --lib` → `24 passed`；`cargo test -p mz-lan --test file_transfer_flow` → `2 passed`；`cargo test -p mz-ffi` → `9 passed`；`cargo test -p mz-win-core --lib` → `40 passed`；`cargo clippy -p mz-core -p mz-lan -p mz-ffi -p mz-win-core --all-targets -- -D warnings` → 通过；`flutter analyze` → `No issues found!`；`flutter test --reporter compact` → `43 passed`（11 direct + 4 native_bridge + 20 native_session + 8 widget）。
- Debian（2026-12-24，10.0.0.108）：`cargo test -p mz-lan --lib` → `24 passed`；`cargo test -p mz-ffi` → `9 passed`；`DISPLAY=:96 cargo test -p mz-linux --lib` → `8 passed`；`flutter build linux --debug` 成功；双 Xvfb 真实端到端通过（进度/暂停/继续/取消与 `.part` 保留、24MB 完成哈希一致与幂等续传记录）。
- 验证记录文件：`docs/screenshots/desktop-file-progress/verification.txt` 新建（含 `linux-file-sending.png`、`linux-file-paused.png`、`linux-file-cancelled.png`、`linux-file-completed.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`crates/mz-lan/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.26、L11、L16、检查表）、`docs/protocol.md`、`docs/architecture.md`（§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐图形文件选择器、被控端到主控端文件回传与逐文件确认/磁盘空间检查（L11），接入 Android 文件面板；远端画面内联输入法组合与多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.42 执行记录：文件传输图形文件选择器（T4.8/L11）（2026-12-24）

按 10.41 的下一步补齐文件传输的图形文件选择器（PC 桌面原生文件对话框 + Flutter 接入）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| Dart 选择器抽象 | [x] | 新增 `apps/desktop/lib/state/native_file_picker.dart`：`NativeFilePicker`（`Future<String?> pickFile({String title})`）与 `MethodChannelNativeFilePicker`（通道 `catclaw/file_dialog`、方法 `pickFile`、参数 `{'title': ...}`；空/空白/非字符串归一化为 `null`；可注入 `channel` 供测试） |
| Flutter 接入与回填 | [x] | `AppState` 构造新增可注入 `filePicker`（默认 `MethodChannelNativeFilePicker`）与 `pickLocalFile()`（`MissingPluginException` → Toast `当前平台不支持图形文件选择器，请手动输入路径`；`PlatformException` → Toast `打开文件选择器失败：...`；取消返回 `null`）；`file_transfer_dialog.dart` 路径行改为 `Expanded(MzTextField) + MzButton('选择文件', Icons.folder_open_outlined)`，选择结果非空时回填输入框，取消/不可用/异常保持原值 |
| Linux runner 原生对话框 | [x] | 新增 `linux/runner/mz_file_dialog.h/.c`：注册 `catclaw/file_dialog` 通道，使用 GTK `gtk_file_chooser_dialog_new` + `gtk_dialog_run`（标题默认 `选择要发送的文件`、`transient_for` 绑定当前可见顶层窗口），确认返回绝对路径字符串，取消/关闭返回 `null`；`my_application.cc` 调用 `mz_file_dialog_register`（头文件含 `extern "C"` 保护）；`linux/runner/CMakeLists.txt` 加入 `mz_file_dialog.c` |
| Windows runner 原生对话框 | [x] | 新增 `windows/runner/mz_file_dialog.h/.cpp`：注册 `catclaw/file_dialog` 通道，`GetOpenFileNameW`（`OFN_FILEMUSTEXIST \| OFN_PATHMUSTEXIST \| OFN_NOCHANGEDIR \| OFN_EXPLORER`）与 UTF-8↔UTF-16 转换，取消/错误返回 `null`；`flutter_window.cpp` 调用 `RegisterMzFileDialog(engine)`；`windows/runner/CMakeLists.txt` 加入 `mz_file_dialog.cpp` 与 `comdlg32.lib` |
| 测试与验证 | [x] | Flutter 新增 `_FakeFilePicker` 与 widget 测试「文件传输面板：图形文件选择器回填路径、取消保持原值并处理不可用」（手动输入 `/tmp/manual.pdf` → 取消保持原值 → 选择回填 `/tmp/picked from dialog.pdf` → `MissingPluginException` 保持原值并 Toast → 回填路径发送成功）；Windows：`flutter analyze` 无问题、`flutter test` **44 passed**（11 direct + 4 native_bridge + 21 native_session + 8 widget）、`mz_file_dialog.cpp` MSVC `cl /W4 /WX` 语法检查通过；Debian：`flutter build linux --debug` 成功、双 Xvfb 真实端到端（点击「选择文件」弹出 GTK 文件选择器，Ctrl+L 输入 `/tmp/t442_picked.txt` 回车后路径回填，点击发送完成 `49 B · 1 个分块 · SHA-256 1c2cbed9…`，接收端 `/tmp/t442_recv/t442_picked.txt` SHA-256 与源一致 `1c2cbed929a83f4bb61fcf590f262230de95b8dc645e595921b3624e7c38f3b5`） |
| 说明与限制 | [x] | 选择器仅返回用户所选路径字符串，不读取文件内容/目录内容、不写日志或磁盘，文件读取与发送仍由既有 FFI `send_file` + 加密 `file` DataChannel 完成；无新增协议消息/Rust 代码/第三方依赖；Windows 对话框未执行 `flutter build windows` 实机验证（仅 MSVC 语法检查）；取消对话框保持原值由 widget 测试覆盖，E2E 仅覆盖选择并发送；被控端到主控端文件回传、逐文件确认/磁盘空间检查、Android 文件面板仍待后续；残余见 `docs/security-review.md` §5.27 与 L11/L16 |

**验证记录：**

- Windows（2026-12-24）：`flutter analyze` → `No issues found!`；`flutter test --reporter compact` → `44 passed`（11 direct + 4 native_bridge + 21 native_session + 8 widget）；Windows runner `mz_file_dialog.cpp` MSVC `cl /nologo /c /W4 /WX /wd4100 /EHsc /std:c++17 /DUNICODE /D_UNICODE /DNOMINMAX /D_HAS_EXCEPTIONS=0 ...` 语法检查通过；Rust 本轮无改动，沿用 `mz-lan` 24 / `file_transfer_flow` 2 / `mz-ffi` 9 / `mz-win-core` 40 与 clippy 通过；Windows 应用 E2E 未重跑。
- Debian（2026-12-24，10.0.0.108）：`flutter build linux --debug` 成功；双 Xvfb 真实端到端通过（`mz-linux-host --file-dir /tmp/t442_recv --auto-accept`，GTK 原生选择器选择 `/tmp/t442_picked.txt` → 路径回填 → 发送完成 → 接收文件 SHA-256 一致）。
- 验证记录文件：`docs/screenshots/desktop-file-picker/verification.txt` 新建（含 `linux-file-picker-dialog.png`、`linux-file-picker-typed.png`、`linux-file-picker-selected.png`、`linux-file-picker-completed.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.27、L11、L16、检查表）、`docs/architecture.md`（§4.4/§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐被控端到主控端文件回传与逐文件确认/磁盘空间检查（L11），接入 Android 文件面板；远端画面内联输入法组合与多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.43 执行记录：文件传输接收端磁盘空间预检（T4.8/L11）（2026-12-24）

按 10.42 的下一步补齐文件传输的磁盘空间预检：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 可用空间查询 | [x] | `crates/mz-core/src/file.rs` 新增 `available_space(path) -> io::Result<u64>`：Unix `libc::statvfs`（`f_bavail * f_frsize`，`f_frsize==0` 回退 `f_bsize`）、Windows `GetDiskFreeSpaceExW`（`kernel32` 原生外部函数 + `#[link_name]`，UTF-16 路径，返回 `lpFreeBytesAvailableToCaller`）、其他平台 `Unsupported`；只读查询不写文件；`crates/mz-core/Cargo.toml` 为 Unix 增加 `libc = "0.2"`（已在依赖树/Cargo.lock，无新增第三方 crate）；新增单测 `available_space_reports_temp_dir_capacity_and_rejects_missing_path` |
| 接收端预检与拒绝 | [x] | `crates/mz-lan/src/file_transfer.rs`：`FileReceiveConfig` 新增 `min_free_bytes`（默认 0）与 `with_min_free_bytes`；`FileReceiver::handle_offer` 在 `prepare_partial` 后、打开分片前计算 `needed = size - offset`（已有断点分片计入 offset）并查询可用空间，`free.saturating_sub(min_free_bytes) < needed` 时 warn 日志（仅 `file_id`/字节数，不含文件名/路径）并返回 `FileReject { id, reason: "insufficient_space" }`，不创建分片/目标文件、不进入活动状态；查询失败 debug 并跳过（fail-open）；新增单测 `receiver_rejects_when_free_space_below_required`（`with_min_free_bytes(u64::MAX)` 确定性拒绝且目录为空）与 `describes_insufficient_space_reject_reason` |
| 发送端错误提示 | [x] | `send_file_inner` 对 `FileReject` 经 `describe_file_reject` 映射：`insufficient_space` → `接收端磁盘空间不足（insufficient_space）`，其余保持 `接收端拒绝文件传输: <reason>`；FFI `send_file` 返回 `发送文件失败: 接收端磁盘空间不足（insufficient_space）`，Flutter 失败记录/Toast 直接展示；无新增协议消息（复用 `FileReject`）、无 FFI/FRB 签名变更 |
| 测试与验证 | [x] | `mz-ffi` 新增 `rejects_file_when_receiver_free_space_insufficient_over_ffi_session`（真实本地 `HostRuntime` + `FileReceiver::with_min_free_bytes(u64::MAX)`：`send_file` 报错含 `磁盘空间不足` 与 `insufficient_space`，接收目录为空且接收器非活动）；Flutter 新增 widget 测试「文件传输面板：接收端磁盘空间不足提示失败原因」；Windows：`mz-core` **56 passed**、`mz-lan` **26 passed**、`file_transfer_flow` **2 passed**、`mz-ffi` **10 passed**、clippy 通过、`flutter analyze` 无问题、`flutter test` **45 passed**（11 direct + 4 native_bridge + 22 native_session + 8 widget）；Debian：`mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端（`/tmp/t443_small` 挂载 4 MiB tmpfs，host `--file-dir /tmp/t443_small`：发送 8 MiB `/tmp/t443_big.bin` 被拒，界面记录 `失败 / 发送文件失败: 接收端磁盘空间不足（insufficient_space）`，host 日志 `WARN 接收端磁盘空间不足，拒绝 file_offer ... needed=8388608 available=4194304 min_free=0` 与 `file_reject`，目录为空；随后发送 46 字节 `/tmp/t443_small_ok.txt` 完成 `46 B · 1 个分块 · SHA-256 d1f109db…`，接收端 SHA-256 与源一致） |
| 说明与限制 | [x] | 预检为接收端 best-effort（查询失败跳过，检查后并发写入由 `io_error` 兜底；已有 `.part` 按 offset 计入，不预扣其它文件占用）；`min_free_bytes` 默认 0 且 host CLI 未暴露余量参数；Windows 应用 E2E 未重跑；逐文件确认、被控端到主控端文件回传、Android 文件面板仍待后续；残余见 `docs/security-review.md` §5.28 与 L11/L16 |

**验证记录：**

- Windows（2026-12-24）：`cargo test -p mz-core --lib` → `56 passed`；`cargo test -p mz-lan --lib` → `26 passed`；`cargo test -p mz-lan --test file_transfer_flow` → `2 passed`；`cargo test -p mz-ffi` → `10 passed`；`cargo clippy -p mz-core -p mz-lan -p mz-ffi -p mz-win-core --all-targets -- -D warnings` → 通过；`cargo build -p mz-ffi` 重建 `mz_ffi.dll`；`flutter analyze` → `No issues found!`；`flutter test --reporter compact` → `45 passed`（11 direct + 4 native_bridge + 22 native_session + 8 widget）。
- Debian（2026-12-24，10.0.0.108）：`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端通过（4 MiB tmpfs 上 8 MiB 文件被 `insufficient_space` 拒绝且目录为空，46 字节文件正常完成且 SHA-256 一致）。
- 验证记录文件：`docs/screenshots/desktop-file-space/verification.txt` 新建（含 `linux-file-space-rejected.png`、`linux-file-space-completed.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`crates/mz-lan/README.md`、`crates/mz-linux/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.28、L11、L16、检查表）、`docs/protocol.md`、`docs/architecture.md`（§4.4/§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐被控端到主控端文件回传与逐文件确认（L11），接入 Android 文件面板；远端画面内联输入法组合与多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建及 Linux 隐私屏（L9）随后续阶段跟进。

### 10.44 执行记录：Linux 被控端隐私屏（L9）（2026-12-24）

按安全评审 L9 后续计划补齐 Linux 被控端隐私屏（与 T3.6 Windows 隐私屏对齐）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 隐私屏模块 | [x] | 新增 `crates/mz-linux/src/privacy.rs`（`LinuxPrivacyScreen`，`lib.rs` 导出）：`start()` 连接 `$DISPLAY`，在根窗口创建全屏（屏幕宽高）`override_redirect` 窗口，`background_pixel` 为屏幕黑色像素、`StackMode::ABOVE` 置顶并 `sync()`；尝试 `cursor` 字体 1×1 空白 glyph cursor 隐藏本地指针（失败忽略）；`Drop` 销毁窗口并 `sync()` 恢复桌面，记录 `隐私屏已关闭`；`is_active()`/`window_id()` 供诊断测试；默认关闭，不改协议/FFI/主控端 |
| 被控端接入与 CLI | [x] | `LinuxHostOptions` 新增 `privacy_screen: bool`（默认 `false`，`Debug` 输出）；`handle_session` 会话建立时按需创建 `LinuxPrivacyScreen`（失败仅 warn 并继续无隐私屏会话），会话结束/异常返回随作用域 `Drop` 自动关闭；日志 `隐私屏已开启（本地显示器黑屏，会话结束自动关闭） width=... height=...` 与 `隐私屏已关闭`；`mz-linux-host` 新增 `--privacy-screen` 与 `--help` 说明，启动横幅输出 `隐私屏: 已启用/未启用` |
| 测试与验证 | [x] | `mz-linux` 新增 `privacy::tests::privacy_screen_blanks_capture_and_restores_when_display_available`（可用 X11 显示上先铺白色全屏测试窗口，断言隐私屏前截图非黑、开启期间全部像素 `[0,0,0]`、`Drop` 后恢复非黑）；Debian `DISPLAY=:96 cargo test -p mz-linux --lib` → **9 passed**；`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端（host `--privacy-screen`，会话前根窗口灰度均值 `0.306063` → 会话期间 `0` 且主控端远端画面全黑只保留 HUD/工具栏 → 点击「断开」后恢复 `0.306063`，host 日志 `隐私屏已开启... width=1280 height=720` / `隐私屏已关闭`，进程继续等待新连接）；Windows：`cargo check -p mz-linux --lib` 通过、`privacy.rs` clippy 无告警，共享 crate/FFI/Flutter 未改动沿用上一阶段回归（`mz-core` 56、`mz-lan` 26、`file_transfer_flow` 2、`mz-ffi` 10、Flutter 45） |
| 说明与限制 | [x] | 仅 X11/Xorg（Wayland 随 LX-8）；覆盖窗口未 grab 本地输入，本地键鼠仍可操作底层桌面；指针隐藏依赖 `cursor` 字体，失败时仍黑屏但不隐藏指针；会话在 `accept_session` 返回后即开启隐私屏（异常结束同样 `Drop` 恢复），创建失败仅降级无隐私屏；Linux 多屏幕仅覆盖当前 `$DISPLAY` 默认屏幕；Windows 应用 E2E 未重跑；残余见 `docs/security-review.md` §5.29 与 L9 |

**验证记录：**

- Windows（2026-12-24）：`cargo check -p mz-linux --lib` → 通过；`cargo clippy -p mz-linux --all-targets -- -D warnings` 对 `privacy.rs` 无告警（原有 `x11.rs` 既有测试告警不在本轮范围）；本轮未改动 Rust 共享 crate/FFI/Flutter，沿用 `mz-core` 56 / `mz-lan` 26 / `file_transfer_flow` 2 / `mz-ffi` 10 / `mz-win-core` 40 / Flutter 45 passed。
- Debian（2026-12-24，10.0.0.108）：`DISPLAY=:96 cargo test -p mz-linux --lib` → `9 passed`（含新增 X11 隐私屏测试）；`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端通过（会话前/中/后 host 根窗口灰度均值 `0.306063` → `0` → `0.306063`，主控端远端画面全黑并保留 `Rust FFI · RGBA 纹理 #78 · 1280×720` 徽标，断开后 host 日志 `隐私屏已关闭` 且桌面恢复）。
- 验证记录文件：`docs/screenshots/linux-privacy-screen/verification.txt` 新建（含 `linux-privacy-screen-host-before.png`、`linux-privacy-screen-active.png`、`linux-privacy-screen-host-blank.png`、`linux-privacy-screen-restored.png`）。
- 文档同步：`README.md`、`crates/mz-linux/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.29、L9、检查表）、`docs/architecture.md`、`docs/development-plan.md` 本文档。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐被控端到主控端文件回传与逐文件确认（L11），接入 Android 文件面板；远端画面内联输入法组合与多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建随后续阶段跟进。

### 10.45 执行记录：文件传输逐文件确认（被控端终端确认）（T4.8/L11）（2026-12-24）

按 10.43 的下一步补齐文件传输的逐文件确认（终端形态被控端）：

| 任务 | 状态 | 本轮产出 |
| --- | --- | --- |
| 共用确认提示 | [x] | `crates/mz-lan/src/host.rs` 新增并导出 `parse_file_confirmation(line)`（`y`/`yes` 大小写不敏感接受，其余含空行/EOF 拒绝）与 `prompt_file_confirmation(name, size)`（打印 `主控端请求发送文件：<名称>（<大小> 字节）`、防诈骗提醒与 `[y/N]` 提示，`spawn_blocking` 读取标准输入并打印接受/拒绝）；调用方先经 `validate_file_offer` 校验避免未校验远端文件名注入终端；`file_transfer.rs` 的 `describe_file_reject` 新增 `user_rejected` → `接收端用户拒绝接收文件（user_rejected）`；`lib.rs` 导出 |
| Linux 被控端 | [x] | `LinuxHostOptions.file_confirm: bool`（默认 `true`，`Debug` 输出）；`handle_session` 文件控制分支在 `file_confirm` 开启、无活动接收且 offer 校验合法时调用 `prompt_file_confirmation`，拒绝则记录 `用户拒绝接收远端文件` 并回复 `FileReject{id, reason:"user_rejected"}`，不调用 `FileReceiver::on_control`（不创建分片/目标文件）；`mz-linux-host` 新增 `--file-confirm`（默认与连接确认一致，`--auto-accept` 时关闭，可显式强制开启）、`--help` 说明与启动横幅 `文件接收确认: 逐文件终端确认/自动接收` |
| Windows 被控端 | [x] | `WindowsHostOptions.file_confirm: bool`（默认 `true`，`Debug` 输出）与会话循环同样的逐文件确认/拒绝逻辑；`mz-host` 新增 `--file-confirm`、默认与 `require_confirmation` 一致、`--help` 与启动横幅 `文件接收确认:`；服务/Agent 无终端，显式 `--file-confirm` 且带服务管理参数或 `--agent` 时直接报错 `Windows 服务/Agent 模式无终端交互界面，不能使用 --file-confirm（请使用 --auto-accept）`；服务安装强制 `--auto-accept` 时默认自动接收 |
| 测试与验证 | [x] | `mz-lan` 新增 `parses_file_confirmation_answers` 与 `user_rejected` 原因映射断言；Windows：`mz-lan` **27 passed**、`mz-win-core` **40 passed**、`mz-ffi` **10 passed**、clippy（`mz-lan`/`mz-ffi`/`mz-win-core`/`mz-host`）通过、`mz-host --help` 含 `--file-confirm`、`--install-service --auto-accept --file-confirm` 报错 exit 1、`cargo build -p mz-ffi -p mz-host` 成功、Flutter `flutter test` **45 passed**；Debian：`mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb + Python `pty` 真实端到端（`--auto-accept --file-confirm --file-dir /tmp/t445_recv`：发送 `t445_deny.txt` 回答 `n` → 终端 `已拒绝文件接收请求`、host 日志 `用户拒绝接收远端文件`、主控端 `失败 / 发送文件失败: 接收端用户拒绝接收文件（user_rejected）`、接收目录为空；发送 `t445_allow.txt` 回答 `y` → `已接受文件接收请求`、主控端 `已完成 51 B · 1 个分块 · SHA-256 d91b01c1…`、接收端 SHA-256 与源一致） |
| 说明与限制 | [x] | 默认 `file_confirm` 跟随连接人工确认开关（`--auto-accept` 默认关闭，`--file-confirm` 可强制）；等待确认期间会话循环暂停（`spawn_blocking` 读取终端一行，EOF/空行视为拒绝）；仅对校验通过且无活动接收的 offer 提示（并发 offer 仍由 `FileReceiver` 返回 `busy`）；Windows 服务/Agent 禁止 `--file-confirm`；仅终端被控端确认，GUI/Flutter 被控端弹窗、被控端到主控端文件回传、Android 文件面板仍待后续；无新增协议消息（复用 `FileReject` 新增 `user_rejected` 原因）与依赖；残余见 `docs/security-review.md` §5.30 与 L11/L16 |

**验证记录：**

- Windows（2026-12-24）：`cargo test -p mz-lan --lib` → `27 passed`；`cargo test -p mz-win-core --lib` → `40 passed`；`cargo test -p mz-ffi` → `10 passed`；`cargo clippy -p mz-lan -p mz-ffi -p mz-win-core -p mz-host --all-targets -- -D warnings` → 通过；`cargo build -p mz-ffi -p mz-host` 重建 `mz_ffi.dll`；`mz-host --help` 与 `--install-service --auto-accept --file-confirm` 拒绝行为验证通过；`flutter test --reporter compact` → `45 passed`。
- Debian（2026-12-24，10.0.0.108）：`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb + Python `pty` 真实端到端通过（拒绝场景目录为空且界面显示 `user_rejected` 中文原因；允许场景 51 字节文件 SHA-256 一致并显示 `已完成`）。
- 验证记录文件：`docs/screenshots/desktop-file-confirm/verification.txt` 新建（含 `linux-file-confirm-rejected.png`、`linux-file-confirm-completed.png`）。
- 文档同步：`README.md`、`apps/desktop/README.md`、`crates/mz-lan/README.md`、`crates/mz-linux/README.md`、`docs/privacy.md`、`docs/security-review.md`（§5.30、L11、L16、检查表）、`docs/protocol.md`、`docs/architecture.md`（§4.4/§4.5）、`docs/development-plan.md` 本文档与 FD-5。

下一步：`wss://` 信令服务器真实部署/证书联调（系统信任根）与跨网络/弱网自动重连稳定性；文件传输补齐被控端到主控端文件回传与 GUI 逐文件确认（L11），接入 Android 文件面板；远端画面内联输入法组合与多指手势；OS 窗口全屏/真实显示器枚举；Windows D3D11VA/GPU 共享纹理与 Windows runner 实机验证（需补齐 VS “Desktop development with C++” 组件后执行 `flutter build windows`）；真实被控端长时 H.264 帧率/时延/CPU/1080p+ 性能基准；Linux DMA-BUF/GL 零拷贝纹理；音频播放端（L12）；LX-8 Wayland；T3.8 后续（已登录用户会话/登录界面端到端/UAC/锁屏安全桌面）；安全评审残余 M1–M5 与 DDNS/ACME 真实账号联调（L7/L8）、真实多显示器/DPI 人工验证（L10）、Docker 镜像实际构建随后续阶段跟进。

## 11. 待确认问题

1. Cloudflare 账号/域名由谁提供？是否已有可托管 DNS 的域名？
2. 第一版是否确定“无账号体系”？后续要不要账号 + 设备列表云同步？
3. TURN 首发用 Cloudflare Realtime TURN 还是直接自建 coturn？预算上限？
4. 团队实际人数与角色是否与第 4 节一致？是否需要把 Beta 排期拉长到 16 周？
5. 是否需要 Windows 7/8 支持？（当前仅 Windows 10/11）
6. 商业化计划？若闭源分发，仍需保留 MIT 版权声明；如涉及 H.264 专利需要法务评估。
7. DDNS 首发支持哪些提供方？（建议：Cloudflare DNS + DuckDNS，RFC 2136 作为自建选项）
8. 直连网关默认端口用 8443 还是 443？证书优先 ACME 还是自签 + 指纹固定？
9. “IPv6/IPv4 互联”是否包含**纯 IPv6 网络访问纯 IPv4 主机**（需要双栈 TURN）？如果要求直连，需要 NAT64/双栈接入，需明确。

---

**下一步：** 按第 10 节完成第 1 周任务，并在第 3 周末用 P0 数据开 Gate 评审会。开发过程中的架构变更请新增 ADR（`docs/adr/0002-xxx.md`），不要直接改本计划的历史结论。