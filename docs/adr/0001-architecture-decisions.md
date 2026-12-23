# ADR-0001：架构决策记录

- 状态：已接受（PC 前端选型部分由 [ADR-0003](0003-pc-flutter-rust.md) 取代：WinUI 3 → Flutter Desktop + Rust）
- 日期：2026-12-23
- 决策人：猫爪远程项目组

## 背景

要开发一款配置简单的远程桌面：Windows 可被控也可主控，Android 只做主控；国内大量用户没有公网 IP；项目采用 MIT 协议。

## 决策

### 1. 范围：Windows（双角色）+ Android（仅主控）

同一个 Windows 安装包同时具备主控与被控能力；Android 作为主控端，节省 MediaProjection/无障碍被控实现，也让 MVP 聚焦。

### 2. 无公网 IP 方案：Cloudflare Tunnel 仅做信令

- 信令服务（Rust axum + WebSocket）通过 Cloudflare Named Tunnel 暴露为 `wss://`，源站不需要公网 IP、不开入站端口。
- Cloudflare Tunnel **不承载音视频**，只转发 SDP / ICE candidates / TURN 短期凭证等信令。
- 公网地址由 STUN 获取；媒体走 WebRTC ICE UDP 打洞；打洞失败回退 TURN（Cloudflare Realtime TURN 或自建 coturn）。
- 理由：Cloudflare Tunnel 支持 WebSocket，但不提供公网 UDP 入口、不能替代 STUN/TURN；其免费/普通套餐的公共主机名条款也限制视频与大文件。

### 3. 传输：标准 WebRTC，不自造协议

- Windows：Rust `webrtc-rs`（MIT/Apache-2.0）。
- Android：官方 WebRTC Android SDK（BSD-3）。
- 视频为 H.264 Track；输入、剪贴板、文件走 DataChannel；音频（P2）走 Opus Track。
- 理由：ICE/NAT 穿透、DTLS-SRTP、拥塞控制、NACK/PLI 这些“远控难点”可直接复用，避免自研。

### 4. 客户端技术栈

- Windows UI：WinUI 3（C# + Windows App SDK）。WinUI 3 无官方 Rust 绑定，Rust 核心编为 `cdylib`，通过 C ABI / P/Invoke 调用。
- Windows 被控核心：Rust。捕获用 `Windows.Graphics.Capture`，编码用 Media Foundation H.264 硬编 MFT，输入注入用 `SendInput`。
- Android：Kotlin + Jetpack Compose + WebRTC Android SDK，不强行引入 Rust。
- 理由：各平台用最稳的原生栈，共享的只是协议与 H.264 码流，降低联调成本。

### 5. 许可证：MIT，clean-room

- 项目代码采用 MIT。
- 不复制 RustDesk（AGPL-3.0）、Sunshine/Moonlight（GPL-3.0）、Deskflow（GPL-2.0）等 copyleft 项目的代码；只参考产品设计与公开协议思想。
- 新增依赖必须为 MIT / Apache-2.0 / BSD / ISC 等宽松许可；CI 使用 `cargo-deny` 拦截 GPL/AGPL。

## 后果

### 正面

- 不依赖公网 IP，家庭宽带与公司内网可部署。
- 直连成功后，媒体不经过任何服务器，延迟与带宽最优。
- 组件均为成熟方案，MVP 周期可控。

### 负面与缓解

| 风险 | 缓解 |
| --- | --- |
| 对称 NAT/CGNAT 打洞失败 | TURN 兜底；PoC 先测打洞成功率与中继延迟 |
| Cloudflare 在中国大陆的可达性/延迟 | 信令可自建节点；TURN 用境内/香港 coturn |
| WinUI 3 与 Rust 互操作复杂 | 明确 C ABI 边界；解码渲染放 Rust，UI 只做展示与输入 |
| Windows UAC/锁屏 | MVP 先支持用户会话，P2 增加 Service + 会话内 Agent |
| WebRTC 依赖体积与构建复杂度 | Android 用官方 AAR；Windows 用 webrtc-rs 纯 Rust 构建，CI 固化工具链 |
| 被用于诈骗 | 连接确认、一次性密码、SAS 码、限流、审计、防诈骗提示 |