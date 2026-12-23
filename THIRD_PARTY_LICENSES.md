# 第三方依赖许可清单

项目采用 **MIT** 许可证。只允许引入 MIT / Apache-2.0 / BSD-2-Clause / BSD-3-Clause / ISC 等宽松许可依赖；**禁止 GPL / AGPL / SSPL**。

下表为已引入与计划引入的依赖，引入版本时需结合 `cargo-deny`（Rust）与 Android 依赖报告逐项复核，并在 PR 中更新本表。`webrtc` 的传递依赖（`ring`、`rustls`、`rcgen`、`x509-parser`、`rtc-*` 等）均为 Apache-2.0/MIT/ISC/BSD 系宽松许可，最终以 `cargo-deny` 结果为准。

## Rust（计划）

| 依赖 | 用途 | 预期许可 | 状态 |
| --- | --- | --- | --- |
| tokio | 异步运行时 | MIT | 已引入（1.55） |
| serde / serde_json | 信令 JSON 编解码 | MIT / Apache-2.0 | 已引入（serde 1.0 / serde_json 1.0） |
| axum | 信令 HTTP/WebSocket 服务 | MIT | 已引入（0.8.9，含 ws） |
| futures-util / tokio-tungstenite | WebSocket 流处理 / 集成测试客户端 | MIT / Apache-2.0 | 已引入（0.3.34 / 0.30.0） |
| tracing / tracing-subscriber | 结构化日志 | MIT | 已引入（0.1 / 0.3） |
| uuid | 信令会话 ID | Apache-2.0 / MIT | 已引入（1.30，v4） |
| sha2 | 一次性密码哈希 | MIT OR Apache-2.0 | 已引入（0.11） |
| hmac / sha1 | TURN REST HMAC-SHA1 凭证 | MIT OR Apache-2.0 | 已引入（hmac 0.12 / sha1 0.10） |
| subtle | 恒定时间比较（hmac 传递依赖） | BSD-3-Clause | 已引入（2.6，传递依赖） |
| base64 | TURN 凭证编码 | MIT OR Apache-2.0 | 已引入（0.22） |
| webrtc | 局域网 PoC 的 WebRTC（ICE/DTLS/SCTP/DataChannel） | MIT/Apache-2.0 | 已引入（0.21.5，`mz-lan`） |
| anyhow / async-trait | 错误处理 / 异步事件回调 | MIT OR Apache-2.0 | 已引入（1 / 0.1） |
| bytes | DataChannel 二进制帧缓冲区 | MIT | 已引入（1，`mz-linux`） |
| x11rb | Linux X11 截屏（GetImage）与 XTEST 输入注入 | MIT OR Apache-2.0 | 已引入（0.14，`mz-linux`） |
| minifb | Linux 主控端轻量窗口与键鼠采集（仅 x11 feature） | MIT OR Apache-2.0 | 已引入（0.29.1，`mz-linux`） |
| jpeg-decoder | 主控端 JPEG 解码 | MIT OR Apache-2.0 | 已引入（0.3.2，`mz-linux`） |
| jpeg-encoder | 被控端 JPEG 编码 | (MIT OR Apache-2.0) AND IJG | 已引入（0.7.1，`mz-linux`）；IJG 为 BSD 系宽松许可，分发二进制时需保留 IJG 致谢声明（见下） |
| webrtc-rs | Windows WebRTC（ICE/DTLS/SRTP/DataChannel） | MIT / Apache-2.0 | 待引入 |
| windows-rs | Windows API（SendInput、WinRT 等） | MIT / Apache-2.0 | 待引入 |
| openh264 | H.264 软件编码回退 | BSD-2-Clause | 待引入 |
| hickory-resolver | 域名 A/AAAA 解析、TTL 缓存、可选 DoH（MIT OR Apache-2.0） | MIT / Apache-2.0 | 待引入（已核对 crates.io：MIT OR Apache-2.0） |
| rustls / tokio-rustls | 直连网关 TLS、证书校验 | Apache-2.0 / MIT / ISC（以实际版本为准） | 待引入，引入时复核 |
| cargo-deny / cargo-audit | CI 许可与漏洞检查 | MIT / Apache-2.0 | 工具链 |

## Android（计划）

| 依赖 | 用途 | 预期许可 | 状态 |
| --- | --- | --- | --- |
| WebRTC Android SDK | ICE/DTLS/SRTP/解码 | BSD-3-Clause | 待引入（核对具体制品） |
| Jetpack Compose | UI | Apache-2.0 | 待引入 |
| OkHttp | 信令 WebSocket | Apache-2.0 | 待引入 |
| Kotlin 标准库 / Coroutines | 语言与并发 | Apache-2.0 | 待引入 |

## 基础设施（部署时可选）

| 组件 | 用途 | 许可 | 说明 |
| --- | --- | --- | --- |
| cloudflared | Cloudflare Tunnel 连接器 | Apache-2.0 | 仅信令，不随客户端分发 |
| coturn | 自建 TURN 中继 | BSD-3-Clause | 仅中继密文 |

## 特别说明：IJG 许可致谢（jpeg-encoder）

`jpeg-encoder` 0.7.1 采用 `(MIT OR Apache-2.0) AND IJG` 组合许可；其中 IJG（Independent JPEG Group）条款属于宽松的 BSD 风格许可，允许商用、修改与再分发，要求在文档中致谢。按 IJG 要求，本项目的文档/关于页面需包含：

> This software is based in part on the work of the Independent JPEG Group.

若后续引入 `cargo-deny`，需将 `IJG` 加入 allow 列表并核对 `jpeg-encoder` 版本；若合规要求只允许 MIT/Apache/BSD/ISC，可在 LX-9 切换 H.264 视频轨时移除 `jpeg-encoder` 依赖。

## 明确禁止复制代码的项目

以下项目仅可作为产品与协议思路参考，**不得复制任何源码或直接链接其代码**：

- RustDesk（AGPL-3.0）
- Sunshine / Moonlight（GPL-3.0）
- Deskflow（GPL-2.0）
- 其他 GPL / AGPL / SSPL 项目