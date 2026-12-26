# 第三方依赖许可清单

项目采用 **MIT** 许可证。只允许引入 MIT / Apache-2.0 / BSD-2-Clause / BSD-3-Clause / ISC 等宽松许可依赖；**禁止 GPL / AGPL / SSPL**。当前两个宽松许可例外已登记于下表并加入 `deny.toml` 白名单：`jpeg-encoder` 的 `IJG`（BSD 风格，需致谢）与 `webpki-root-certs` 的 `CDLA-Permissive-2.0`（仅 CA 根证书数据的宽松许可，无 copyleft 义务）。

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
| base64 | TURN 凭证编码、设备身份公钥/签名 Base64（`mz-core` 直接依赖） | MIT OR Apache-2.0 | 已引入（0.22） |
| ring | Ed25519 设备身份签名/验签与 HMAC（`mz-core` 直接依赖；`mz-lan` TLS/证书与 `mz-ddns` STUN/TSIG 随机数/TLS provider 亦复用） | Apache-2.0 AND ISC | 已引入（0.17.14，`mz-core` / `mz-lan` / `mz-ddns`） |
| webrtc | 局域网 PoC 的 WebRTC（ICE/DTLS/SCTP/DataChannel） | MIT/Apache-2.0 | 已引入（0.21.5，`mz-lan`） |
| anyhow / async-trait | 错误处理 / 异步事件回调 | MIT OR Apache-2.0 | 已引入（1 / 0.1） |
| bytes | DataChannel 二进制帧缓冲区 | MIT | 已引入（1，`mz-linux`） |
| x11rb | Linux X11 截屏（GetImage）与 XTEST 输入注入 | MIT OR Apache-2.0 | 已引入（0.14，`mz-linux`） |
| minifb | Linux 主控端轻量窗口与键鼠采集（仅 x11 feature） | MIT OR Apache-2.0 | 已引入（0.29.1，`mz-linux`） |
| jpeg-decoder | 主控端 JPEG 解码 | MIT OR Apache-2.0 | 已引入（0.3.2，`mz-linux`） |
| jpeg-encoder | 被控端 JPEG 编码 | (MIT OR Apache-2.0) AND IJG | 已引入（0.7.1，`mz-linux`）；IJG 为 BSD 系宽松许可，分发二进制时需保留 IJG 致谢声明（见下） |
| webrtc-rs / rtc | 局域网/Windows/Linux WebRTC（ICE/DTLS/SRTP/DataChannel；`mz-linux` 直接使用 `rtc` 的 H.264 RTP 解包与 PLI） | MIT / Apache-2.0 | 已引入（0.21.5，`mz-lan` / `mz-win-core` / `mz-linux`） |
| windows-sys | Windows API（GDI 截屏、SendInput、剪贴板；`mz-ddns` 的 DPAPI `CryptProtectData`/`CryptUnprotectData` 凭证加密） | MIT / Apache-2.0 | 已引入（0.61.2，`mz-win-core` / `mz-ddns`） |
| windows | Windows COM/WinRT 绑定（Media Foundation `ICodecAPI` / `IMFTransform` H.264 编码与 `ICodecAPI` 属性） | MIT / Apache-2.0 | 已引入（0.62.2，`mz-win-core`） |
| openh264 / openh264-sys2 | H.264 编解码：Linux 被控端编码与 Linux 主控端解码（`mz-linux`）；PC 主控端经 Rust FFI 的 H.264 软件解码（`mz-ffi`，OpenH264 2.6 源码构建，不使用 GPL 的 libx264） | BSD-2-Clause | 已引入（0.9.10，`mz-linux`、`mz-ffi`；Windows 无 nasm 时回退纯 C++ 构建）；OpenH264 为 Cisco BSD-2-Clause 许可，分发时需保留其版权与许可声明 |
| opus-pure | 纯 Rust Opus 音频编解码（RFC 6716，`mz-core::audio` 48kHz 立体声 20ms 帧编码/解码；零传递依赖、无 C/系统库构建依赖） | BSD-3-Clause | 已引入（0.2.7，`mz-core`）；宽松 BSD-3-Clause 许可 |
| hickory-resolver / hickory-net / hickory-proto | 域名 A/AAAA 并发解析、TTL 缓存、失败强制刷新、可选 DoH（`mz-core::resolver`）；`mz-ddns` 使用 hickory-proto `dnssec-ring` 构造/验签 RFC 2136 TSIG 更新 | MIT OR Apache-2.0 | 已引入（0.26.4，`mz-core` / `mz-ddns`；`mz-core` 启用 `tokio`、`system-config`、`https-ring`、`tls-ring`、`rustls-platform-verifier`，`mz-ddns` 启用 `dnssec-ring`；由 0.25.2 升级以修复 hickory-proto 的多个 RUSTSEC 漏洞，并移除 `webpki-roots`；传递依赖 moka/ipconfig/resolv-conf/h2 等均为 MIT/Apache/BSD 系） |
| rustls / tokio-rustls | 直连网关 WSS TLS 服务端/客户端与证书校验；`mz-ddns` / `mz-acme` HTTPS（`rustls-no-provider` + ring provider） | Apache-2.0 OR ISC OR MIT / MIT OR Apache-2.0 | 已引入（rustls 0.23.49 / tokio-rustls 0.26.6，`mz-lan` / `mz-ddns` / `mz-acme`；ring provider 复用 webrtc 传递依赖） |
| rcgen | 直连网关自签名证书生成（TOFU 指纹）；ACME 证书私钥/CSR 生成与模拟 CA 测试（`x509-parser` feature） | MIT OR Apache-2.0 | 已引入（0.14.12，`mz-lan` / `mz-acme`；原为 webrtc 传递依赖） |
| x509-parser / nom | ACME 证书有效期解析与 CSR 解析（`mz-acme` 直接依赖及 `rtc`/`rcgen` 传递依赖；`nom` 为 x509-parser 传递依赖） | MIT OR Apache-2.0 / MIT | 已引入（x509-parser 0.18.1 / nom 7.1.3） |
| rustls-pki-types | 解析直连证书与私钥 PEM（`PemObject` API，替代已 unmaintained 的 `rustls-pemfile 2.2.0`，见 RUSTSEC-2025-0134） | MIT OR Apache-2.0 | 已引入（1.x，`mz-lan` 直接依赖；同时为 webrtc/rustls 传递依赖） |
| rustls-platform-verifier / rustls-native-certs / webpki-root-certs | hickory DoH 与 `mz-ddns` HTTPS 的 TLS 证书校验（操作系统根证书存储 + 备用 Mozilla CA 根证书数据） | MIT OR Apache-2.0 / Apache-2.0 OR ISC OR MIT / CDLA-Permissive-2.0 | 传递依赖（hickory-resolver 0.26.4 / reqwest 0.13.5 → rustls-platform-verifier 0.7.1）；`webpki-root-certs 1.0.12` 仅包含 Mozilla CA 根证书数据，CDLA-Permissive-2.0 为宽松数据许可（无 copyleft 义务），已加入 `deny.toml` 白名单并在此登记 |
| reqwest | DDNS 与 ACME HTTPS 客户端（Cloudflare DNS API / DuckDNS / ACME 目录与 API；`rustls-no-provider` + `http2`/`system-proxy`） | MIT OR Apache-2.0 | 已引入（0.13.5，`mz-ddns` / `mz-acme`）；传递依赖 hyper-rustls 0.27.x、hyper 1.13、hyper-util 0.1.x、h2 0.4.x、tower-http 0.6.x、encoding_rs 0.8.x、serde_urlencoded 0.7.x、sync_wrapper 1.x、url 2.5.x 等均为 MIT/Apache/BSD/ISC 宽松许可（无 aws-lc，统一使用 ring） |
| cargo-deny / cargo-audit | CI 许可与漏洞检查 | MIT / Apache-2.0 | 工具链（本地 0.22.3 / 0.23.0；CI 执行 `cargo deny check licenses advisories bans` 与 `cargo audit`） |

## Android

| 依赖 | 用途 | 预期许可 | 状态 |
| --- | --- | --- | --- |
| WebRTC Android SDK（io.github.webrtc-sdk:android 125.6422.07） | ICE/DTLS/SCTP/DataChannel | BSD-3-Clause | 已引入（`apps/android`） |
| Jetpack Compose（BOM 2026.09.00） | UI | Apache-2.0 | 已引入（`apps/android`） |
| Material Icons Extended | 图标 | Apache-2.0 | 已引入（1.7.8，`apps/android`） |
| AndroidX Core / Activity / Lifecycle | 基础组件 | Apache-2.0 | 已引入（`apps/android`） |
| OkHttp | 信令 WebSocket | Apache-2.0 | 已引入（4.12.0，`apps/android`） |
| Kotlin 标准库 | 语言运行时（AGP 内置 Kotlin） | Apache-2.0 | 已引入 |
| Android Emulator / Gradle 工具链 | 本地构建与调试 | Apache-2.0 | 工具链 |

Android 设备身份 Ed25519 使用纯 Kotlin/JVM 实现（`Ed25519.kt`，`java.math.BigInteger` + `MessageDigest`，无新增第三方加密依赖）；SAS 使用 JDK/Android 内置 `HmacSHA256`。

## Flutter / PC 前端

| 依赖 | 用途 | 许可 | 状态 |
| --- | --- | --- | --- |
| Flutter SDK | PC 端跨平台前端与渲染 | BSD-3-Clause | 已引入（stable 3.50.4，`apps/desktop`） |
| material_ui | Flutter Material 组件库 | BSD-3-Clause | 已引入（1.14.0，`apps/desktop`） |
| desktop_drop | Flutter Desktop OS 文件/文件夹拖拽 | Apache-2.0 | 已引入（0.9.2，`apps/desktop`）；传递依赖 `cross_file`、`crypto`、`ffi`、`mime` 等由 `flutter pub` 管理 |
| cpal | Windows PC 主控端音频输出（WASAPI） | Apache-2.0 | 已引入（0.16，`crates/mz-ffi`，仅 Windows 目标） |
| flutter_lints | 静态检查规则 | BSD-3-Clause | 已引入（开发依赖） |
| flutter_rust_bridge | Flutter ↔ Rust FFI 桥接（Rust 2.13.0 + Dart 2.13.0，`crates/mz-ffi` + 生成的 Dart 绑定；含 codegen 生成工具） | MIT | 已引入（2.13.0，T4.2）；传递依赖由 `cargo deny` 白名单校验（新增 26 个 crate，总 401 个） |

## 基础设施（部署时可选）

| 组件 | 用途 | 许可 | 说明 |
| --- | --- | --- | --- |
| cloudflared | Cloudflare Tunnel 连接器 | Apache-2.0 | 仅信令，不随客户端分发 |
| coturn | 自建 TURN 中继 | BSD-3-Clause | 仅中继密文 |

## 特别说明：IJG 许可致谢（jpeg-encoder）

`jpeg-encoder` 0.7.1 采用 `(MIT OR Apache-2.0) AND IJG` 组合许可；其中 IJG（Independent JPEG Group）条款属于宽松的 BSD 风格许可，允许商用、修改与再分发，要求在文档中致谢。按 IJG 要求，本项目的文档/关于页面需包含：

> This software is based in part on the work of the Independent JPEG Group.

`cargo-deny` 已引入，`deny.toml` 的 `[licenses].allow` 已加入 `IJG`（并核对 `jpeg-encoder 0.7.1`）；Linux 端接入 H.264 视频轨后仍保留 JPEG over DataChannel 回退（旧版主控/不支持视频时使用），因此 `jpeg-encoder` 暂时保留。

## 依赖许可与漏洞核对结果（T6.4/T6.5，2026-12-24）

- `cargo deny check licenses advisories bans`：`advisories ok, bans ok, licenses ok`（exit 0）。允许列表：`MIT`、`MIT-0`、`Apache-2.0`、`Apache-2.0 WITH LLVM-exception`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0`、`IJG`、`CDLA-Permissive-2.0`；无 GPL/AGPL/SSPL。
- `cargo audit`：加载 1689 条 RustSec 安全公告，扫描 364 个 crate 依赖，0 漏洞（exit 0）。
- 本轮依赖变更：`hickory-resolver 0.25.2 → 0.26.4`（修复 hickory-proto RUSTSEC 漏洞）；移除 `rustls-pemfile 2.2.0`（RUSTSEC-2025-0134 unmaintained）改用 `rustls-pki-types`；移除 `webpki-roots`，改由 `rustls-platform-verifier` 使用系统信任库（含 `webpki-root-certs` 数据）。
- T3.11 补充（2026-12-24）：新增 `mz-ddns` 与 `reqwest 0.13.5`（`rustls-no-provider` + ring，不启用 aws-lc），传递新增 hyper-rustls/tower-http/encoding_rs/serde_urlencoded/sync_wrapper 等均为宽松许可；`hickory-proto` 启用 `dnssec-ring`（TSIG）。复核 `cargo deny check licenses advisories bans` 仍为 `advisories ok, bans ok, licenses ok`，`cargo audit` 扫描 **373** 个依赖、0 漏洞。
- T1.8 补充（2026-12-24）：新增 `mz-acme`，直接使用 `x509-parser 0.18.1`（MIT OR Apache-2.0）解析证书有效期，`rcgen 0.14.12` 启用 `x509-parser` feature 解析 CSR（测试/生产同源），传递引入 `nom 7.1.3`（MIT）；其余复用 `reqwest`/`ring`/`rustls`/`sha2`/`base64`。复核 `cargo deny check licenses advisories bans` 三项通过，`cargo audit` 扫描 **374** 个依赖、0 漏洞。
- T3.7 补充（2026-12-24）：新增 `opus-pure 0.2.7`（BSD-3-Clause，纯 Rust、零传递依赖，用于 `mz-core::audio` 的 Opus 编码/解码）；`windows 0.62.2` 新增启用 `Win32_Media_Audio` 与 `Win32_System_Com_StructuredStorage` feature（同一 crate，无新增依赖）。复核 `cargo deny check licenses advisories bans` 三项通过（`advisories ok, bans ok, licenses ok`），`cargo audit` 扫描 **375** 个依赖、0 漏洞。
- T3.8 补充（2026-12-24）：未新增第三方 crate；`windows-sys 0.61.2` 新增启用 `Win32_Security`、`Win32_Security_Cryptography`、`Win32_System_Environment`、`Win32_System_RemoteDesktop`、`Win32_System_Services`、`Win32_System_Threading` feature（同一 crate）；`mz-host` 显式依赖依赖树中已有的 `tracing 0.1.45`。复核 `cargo deny check licenses advisories bans` 三项通过（`advisories ok, bans ok, licenses ok`），`cargo audit` 扫描 **375** 个依赖、0 漏洞。
- T4.6/T4.7 补充（2026-12-24）：未新增 Flutter/Dart 或 Rust 依赖；PC 前端证书指纹 SHA-256 使用纯 Dart 实现（不引入 `crypto` 包），直连解析/探测使用 Dart SDK 内置 `dart:io`。
- T4.2 补充（2026-12-24）：新增 `flutter_rust_bridge 2.13.0`（MIT，Rust crate 与 Dart 包，用于 `mz-ffi` ↔ `apps/desktop` 生成绑定，codegen 工具版本同为 2.13.0 已于 `docs/dev-setup.md` 登记安装要求）；传递引入 `allo-isolate`、`dart-sys`、`atomic`、`threadpool`、`md-5`/`digest`、`flutter_rust_bridge_macros` 等 26 个 crate（均为 MIT/Apache-2.0 等宽松许可，`cargo deny check licenses advisories bans` 通过）。复核 `cargo deny check licenses advisories bans` 为 `advisories ok, bans ok, licenses ok`，`cargo audit` 扫描 **401** 个依赖、0 漏洞。
- T4.3 阶段二补充（2026-12-24）：`mz-ffi` 新增使用依赖树已有的 `openh264 0.9.10`（BSD-2-Clause，已在 `mz-linux` 登记；无新增 crate，`cargo audit` 仍为 401 依赖 0 漏洞）；`cargo deny check licenses advisories bans` 仍为 `advisories ok, bans ok, licenses ok`。
- 内部 path 依赖（`mz-core`、`mz-lan`、`mz-win-core`、`mz-linux`、`mz-signaling` 等）补充 `version = "0.1.0"` 以通过 `bans.wildcards="deny"` 检查。
- 完整威胁建模、残余风险与测试证据见 [docs/security-review.md](docs/security-review.md)。

## 明确禁止复制代码的项目

以下项目仅可作为产品与协议思路参考，**不得复制任何源码或直接链接其代码**：

- RustDesk（AGPL-3.0）
- Sunshine / Moonlight（GPL-3.0）
- Deskflow（GPL-2.0）
- 其他 GPL / AGPL / SSPL 项目
