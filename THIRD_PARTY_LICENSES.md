# 第三方依赖许可清单

项目采用 **MIT** 许可证。只允许引入 MIT / Apache-2.0 / BSD-2-Clause / BSD-3-Clause / ISC 等宽松许可依赖；**禁止 GPL / AGPL / SSPL**。

下表为计划引入的依赖，引入版本时需结合 `cargo-deny`（Rust）与 Android 依赖报告逐项复核，并在 PR 中更新本表。

## Rust（计划）

| 依赖 | 用途 | 预期许可 | 状态 |
| --- | --- | --- | --- |
| tokio | 异步运行时 | MIT | 待引入 |
| serde / serde_json | 信令 JSON 编解码 | MIT / Apache-2.0 | 待引入 |
| axum | 信令 HTTP/WebSocket 服务 | MIT | 待引入 |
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

## 明确禁止复制代码的项目

以下项目仅可作为产品与协议思路参考，**不得复制任何源码或直接链接其代码**：

- RustDesk（AGPL-3.0）
- Sunshine / Moonlight（GPL-3.0）
- Deskflow（GPL-2.0）
- 其他 GPL / AGPL / SSPL 项目