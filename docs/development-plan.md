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
- [ ] 域名解析器：A + AAAA 并发查询、TTL 缓存、连接时强制刷新、Happy Eyeballs 生效。
- [ ] Windows 主控 ↔ Windows 被控、Android 主控 → Windows 被控 均可用。
- [ ] 输入延迟可接受：鼠标移动/点击/滚轮、常用快捷键、文本输入、中文输入法（被控端本机输入法）可用。
- [ ] 连续 60 分钟会话不掉线；断线 ≤ 3 秒自动重连。
- [ ] 被控端 1080p30 编码（硬编）CPU ≤ 15%（4 核现代 CPU 参考值）；内存 ≤ 200 MB。
- [ ] 安全自测通过：DTLS-SRTP 生效、错误密码被拒、SDP 指纹篡改被拒、SAS 确认码可见。
- [ ] 无 GPL/AGPL 依赖；`cargo deny`、`cargo audit` 通过。

### 8.3 Beta Gate（第 14 周末）

- [ ] Windows Service 支持开机自启、锁屏/UAC 远程输入（至少验证登录界面）。
- [ ] 音频远程播放可用（可关闭）；文件传输可用；隐私屏可用。
- [ ] 安装包可安装/升级/卸载；Android APK 可正常安装。
- [ ] 域名/IP 直连可用：A-only、AAAA-only、A+AAAA 域名均可连接；自签名/ACME 证书路径均验证；直连端口默认关闭、按需放行。
- [ ] DDNS 更新器可用：Cloudflare DNS（A/AAAA）与 DuckDNS 至少各验证 1 种；记录变化后 2 个 TTL 内生效；凭证不落明文日志。
- [ ] 安全评审无高危未闭环项；隐私说明与防诈骗提示上线。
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
- [ ] **LP-4 直连网关 TLS/证书**：WSS（T1.7/T1.8），当前 PoC 为明文 `ws://`。
- [ ] **LP-5 局域网自动发现与确认交互**：mDNS/UDP 广播发现、Flutter Desktop/Android 确认弹窗与 SAS 码（当前主机自动确认）。
- [ ] **LP-6 客户端接入**：Flutter Desktop（Windows/Linux 双角色）与 Android Kotlin 主控端接入 LAN 直连；开发机环境待补。
- [ ] **LP-7 视频管线**：Windows WGC 捕获 + H.264 编码 + WebRTC video track 与 Android 解码渲染（T3.1/T3.2/T2.2）。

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
| LX-9 | H.264 视频轨替代 JPEG over DataChannel | [ ] | Linux 捕获 → H.264 编码 → WebRTC video track；HUD 统计、码率控制 |
| LX-10 | Linux 桌面壳与完整体验 | [ ] | 正式 PC 壳统一由 `apps/desktop` Flutter Desktop 替代 `minifb`（ADR-0003，见 10.4）；多显示器、剪贴板、文件传输、音频 |
| LX-11 | 安全与直连网关 | [ ] | WSS/TLS（T1.7/T1.8）、确认弹窗、SAS/证书校验、局域网自动发现；与 Windows/Android 共用 |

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
| FD-3 | Rust FFI 桥接 | [ ] | 接入 `flutter_rust_bridge`，暴露连接/事件/会话 API；Dart 封装与最小示例 |
| FD-4 | 画面纹理渲染 | [ ] | Rust 解码帧写入共享内存/平台纹理 → Flutter 纹理组件显示（替代 minifb 主控窗口） |
| FD-5 | 主控与被控界面 | [ ] | 设备码/历史、连接页、被控设置/确认弹窗、全屏/多屏、输入采集、诊断 HUD |
| FD-6 | 构建与打包 | [ ] | Windows 安装包与 Linux 构建脚本；CI 增加 Flutter 静态检查与构建 |

**对排期与任务的影响：**

- E4 的 T4.1–T4.7 改为 Flutter Desktop + Rust 方案；不再需要 WinUI 3 与 C# 工程，也不再维护 `apps/windows` 的 WinUI 实现。
- `apps/desktop` 是 PC 端唯一正式前端工程；`apps/windows` 仅保留历史占位说明。
- 现有 `crates/mz-linux` / `mz-lan` Rust 后端能力直接复用，后续以 FFI 暴露给 Flutter；`mz-linux-controller` 的 `--headless --save-frame` 继续用于 CI/无桌面验证。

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