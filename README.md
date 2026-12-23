# 猫爪远程

开源、免公网 IP、配置简单的远程桌面：**Windows 控制 Windows / Android 控制 Windows**。

- 项目代号：猫爪远程（Maozhua Remote）
- 许可证：[MIT](LICENSE)
- 当前阶段：M0/M1 进行中——信令服务 T1.1–T1.5 与**局域网直连 PoC（不依赖 Cloudflare）**已实现并通过测试；Windows / Android 客户端待开发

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
Windows 主控端 ┘                         │
                                         └─ 交换 SDP / ICE candidates / TURN 凭证

主控端 ◄──── WebRTC ICE 打洞成功：UDP 直连 ────► Windows 被控端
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
| Windows 界面 | WinUI 3（C#）+ Windows App SDK |
| Windows 核心/被控端 | Rust（`cdylib` + Windows Service / 会话内 Agent） |
| Android 主控端 | Kotlin + Jetpack Compose + WebRTC Android SDK |
| 信令服务 | Rust（axum + WebSocket） |
| 媒体与传输 | WebRTC（H.264 视频 + DataChannel） |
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
    adr/0001-architecture-decisions.md
  crates/
    mz-core/                      # 协议、信令客户端、会话状态
    mz-lan/                       # 局域网直连 PoC：本地信令网关 + WebRTC DataChannel
    mz-win-core/                  # Windows 捕获/编码/输入/解码/webrtc-rs
    mz-host/                      # Windows 被控端入口
  server/
    signaling/                    # Rust 信令服务
  apps/
    windows/                      # WinUI 3 工程（Windows 上生成）
    android/                      # Kotlin 工程（Android Studio）
  infra/
    cloudflare/                   # cloudflared Named Tunnel 示例配置
```

## 本地局域网连接（PoC，已可用，不依赖 Cloudflare）

被控端在局域网内启动本地信令网关；主控端通过 `ws://<主机局域网IP>:8080/ws` 直连，双方用 WebRTC host candidate 建立 DTLS + DataChannel（`control`），并完成 `ping/pong` 验证。

```bash
# 终端 1：被控端（会打印局域网地址、设备码和随机密码，并给出主控命令）
cargo run -p mz-lan --bin mz-lan-host -- --bind 0.0.0.0:8080

# 终端 2（同一局域网另一台机器）：主控端
cargo run -p mz-lan --bin mz-lan-connect -- \
  --url ws://<主机局域网IP>:8080/ws --device-id MZ-LAN --password <主机打印的密码>
```

当前 PoC 限制：明文 `ws://`、自动确认连接、单会话、CLI 验证；TLS/8443 直连网关、局域网自动发现、WinUI 3 / Android 接入待后续完成。详见 [crates/mz-lan/README.md](crates/mz-lan/README.md)。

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
- [开发环境搭建](docs/dev-setup.md)
- [架构决策记录 ADR-0001](docs/adr/0001-architecture-decisions.md)
- [架构决策记录 ADR-0002：IPv4/IPv6 双栈、域名直连与 DDNS](docs/adr/0002-dual-stack-domain-ddns.md)

## 开发状态

- [x] 仓库骨架、MIT LICENSE、README
- [x] 架构文档、协议草案、开发计划
- [x] ADR-0002：IPv4/IPv6 双栈、域名直连与客户端 DDNS 方案
- [x] 信令服务 T1.1–T1.5：hello/心跳、设备注册与一次性密码、会话房间与 SDP/ICE 转发、TURN 短期凭证、限流与密码退避
- [x] 局域网直连 PoC：本地信令网关 + WebRTC host candidate + DataChannel `ping/pong`（两个独立进程通过局域网 IP 验证通过）
- [ ] T0.4：用真实域名/账号验证 Cloudflare Named Tunnel（已按用户要求暂缓）
- [ ] 局域网直连完善：TLS 直连网关（T1.7/T1.8）、自动发现、WinUI 3 / Android 接入
- [ ] P0：WebRTC 打洞 + 双栈候选 PoC
- [ ] P1：Windows 被控 + Windows 主控 + Android 主控 MVP
- [ ] P2：Service/UAC、音频、文件传输、自动更新
- [ ] v1.0：安全评审与公测

## 贡献

提交前请阅读 `docs/development-plan.md` 中的任务编号与模块边界。由于项目采用 MIT 协议，**禁止复制 GPL/AGPL 项目的代码**（包括 RustDesk、Sunshine、Moonlight、Deskflow 等），只可参考公开的产品思路与协议思想；新增依赖须为 MIT/Apache-2.0/BSD 等宽松许可，并在 `THIRD_PARTY_LICENSES.md` 中登记。

## 许可证

[MIT](LICENSE) © 2026 猫爪远程 contributors