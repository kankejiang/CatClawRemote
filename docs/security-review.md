# 安全评审报告（T6.4）

> 版本：v0.1（2026-12-24）· 适用代码：本仓库当前 `main` 工作区（v0.1.0）· 配套文档：[隐私说明](privacy.md)、[协议与安全握手](protocol.md)、[架构](architecture.md)、[第三方许可清单](../THIRD_PARTY_LICENSES.md)

## 1. 结论摘要

本次评审覆盖当前已实现的局域网/直连远程桌面链路：Rust 核心与信令（`mz-core`、`mz-lan`、`mz-signaling`、`mz-win-core`、`mz-linux`、`mz-host`）与 Android 主控端（`apps/android`）；T3.11 新增的 DDNS 更新器（`mz-ddns`）、T1.8 新增的 ACME 证书模块（`mz-acme`）与 T3.6 Windows 隐私屏（`mz-win-core::privacy`）已于后续补充评审（见 §4/§5.7/§5.8/§5.9、§6 M5/L6/L7/L8/L9）。尚未实现的模块（Windows Service/UAC、文件传输、音频、Linux 隐私屏与多显示器/DPI、Flutter Desktop FFI 诊断页）不在此次代码评审范围内，但在残余风险中标注了设计约束。

**结论：未发现未闭环的高危安全问题。** 关键控制（设备身份、SDP 指纹签名、首次配对 SAS、一次性密码校验与退避、被控端人工确认、传输加密、日志脱敏、依赖漏洞与许可、防诈骗提示）均已落地并有自动化测试与端到端验证证据；剩余中/低风险均有明确缓解或部署约束，列入第 6 节跟踪。

| 严重度 | 数量 | 状态 |
| --- | --- | --- |
| 高 | 0 | 无未闭环高危项 |
| 中 | 5 | 均有缓解/部署约束，列入后续加固计划（见 §6） |
| 低 | 9 | 已缓解或记录为可接受风险 |
| 依赖漏洞（RustSec） | 0 | `cargo audit` / `cargo deny` 通过（374 个依赖，0 漏洞） |

## 2. 系统模型与信任边界

```text
┌──────────────┐   ①信令 WebSocket（JSON）   ┌─────────────────────┐
│ 主控端        │◄───────────────────────────►│ 信令网关             │
│ Android /     │  hello / connect_request /   │ 模式 A：mz-signaling │
│ Linux 调试壳  │  offer / answer / ICE        │ （Cloudflare Tunnel  │
└──────┬───────┘                              │  或内网部署，wss）    │
       │                                      │ 模式 B：被控端内置    │
       │                                      │ 直连 WSS 网关（自签） │
       │                                      └──────────┬──────────┘
       │ ②WebRTC 媒体/控制（DTLS-SRTP / SCTP）           │ ①'
       ▼                                                 ▼
┌──────────────────────────────────────────────────────────────┐
│ 被控端（Windows `mz-host` / Linux `mz-linux-host`）            │
│ 屏幕捕获 → H.264/JPEG → 视频轨；接收键鼠/剪贴板 → 本机注入      │
│ 本地：Ed25519 身份、配对记录、直连 TLS 证书、终端确认            │
└──────────────────────────────────────────────────────────────┘
       ▲
       │ ③带外核对（终端显示 SAS / 证书指纹，用户人工比对并确认）
```

信任边界：

- **TB1 主控端 ↔ 信令网关**：模式 A 为 WSS（TLS）；模式 B 为直连 WSS（自签名证书 + SHA-256 指纹固定/TOFU）；**明文 `ws://` 仅作为局域网 PoC/隔离测试模式**（见 §6 M1）。
- **TB2 主控端 ↔ 被控端**：WebRTC DTLS-SRTP 加密媒体与 SCTP DataChannel；TURN 只中继密文。信令只转发 SDP/ICE，不接触媒体密钥。
- **TB3 被控端 ↔ 信令网关**：同 TB1；被控端只上报一次性密码哈希，不发送明文密码（`hello`/`host_register`）。
- **TB4 本地存储**：设备身份种子、配对记录、Android 与 PC 主控端 TOFU 证书指纹；依赖操作系统账户隔离与文件权限。
- **TB5 带外人工确认**：被控端终端显示主控名称/公钥标识/SAS 并读取 `y/N`；Android 首次配对弹出 SAS 确认层；Android 直连首次显示证书指纹。
- **TB6 依赖供应链**：Cargo 依赖由 `Cargo.lock` 固定，`cargo-deny` 白名单 + `cargo-audit` 校验；Android 依赖由 Gradle 锁定版本。

## 3. 资产清单

| 资产 | 存放/传输位置 | 保护目标 | 现有控制 |
| --- | --- | --- | --- |
| 设备身份 Ed25519 私钥种子（32 字节） | Windows `%LOCALAPPDATA%\CatClawRemote\identity\device-identity.key`；Linux `~/.config/catclaw-remote/identity/device-identity.key`（0600）；Android `filesDir/device-identity.key`（应用私有目录） | 机密性、完整性 | 仅本机生成与使用，不经网络传输；Unix 0600；`DeviceIdentity` 的 `Debug` 只输出 key_id/pubkey；Android `allowBackup=false`（本轮修复） |
| 一次性密码（6 位） | 仅被控端内存与启动终端输出 | 机密性、抗猜测 | 不上传明文，只上报 `SHA-256(device_id:password)` 哈希；网关恒定时间比较；默认 5 分钟 TTL（信令服务）/局域网 PoC 7 天；5 次错误指数退避；被控端默认人工确认 |
| 配对记录（公钥、名称、平台、首次/最近 SAS、时间） | Rust `paired-devices.json`（0600）；Android `SharedPreferences device_pairings`（应用私有） | 完整性、可用性 | 按对端公钥索引；不保存私钥/密码；文件/记录格式校验；重连仍必须通过指纹验签；可「忘记」 |
| 直连网关 TLS 私钥与证书 | 被控端 `direct-key.pem`（Unix 0600）/`direct-cert.pem` | 机密性、完整性 | 首次生成并持久化；客户端固定 SHA-256 指纹，指纹变化拒绝连接 |
| 直连 TOFU 指纹（Android / PC 主控端） | Android `SharedPreferences direct_tls_tofu`；PC `%LOCALAPPDATA%\CatClawRemote\direct-trust.json`（Windows）/`~/.config/catclaw-remote/direct-trust.json`（Linux，`$XDG_CONFIG_HOME` 优先）/`~/Library/Application Support/CatClawRemote/direct-trust.json`（macOS），按 `host:port` | 完整性 | 首次仅做只读 TLS 探测、不发送凭据，用户核对后保存；后续仅信任固定叶证书指纹；仅允许用户显式清除后重新确认；PC 文件仅存 `host:port` 与规范化 SHA-256、临时文件原子写入、损坏/非法条目 fail-closed（视为未信任） |
| 会话媒体（屏幕、剪贴板文本/图片）与输入事件 | 内存 / WebRTC DTLS-SRTP / DataChannel | 机密性、完整性 | 端到端 DTLS；剪贴板可关闭且上限 8000 字；不落盘；日志只记录类型/长度，不记录内容 |
| 剪贴板文本/图片同步（T3.5/T4.4/P2） | 仅进程内存与加密控制 DataChannel；本机系统剪贴板（PC 主控端 Flutter `Clipboard` 轮询/写入；Linux 被控端 X11 `CLIPBOARD` 选区） | 机密性、完整性 | 仅真实会话期间同步；连接基线与连接前内容不主动发送；可关闭（关闭后不发送且忽略远端）；单条上限 8000 UTF-16 码元；日志仅字符数；不写磁盘；Linux X11 读取 200ms 超时并忽略 `INCR` |
| 远程终端（P4） | Windows ConPTY/PowerShell 子进程内存；加密 `terminal` DataChannel；Flutter Desktop/Android 面板内存 | 机密性、完整性、可用性 | 仅已授权主控端可请求；输入/输出不落盘、不写日志；面板输出仅内存并在断开时清空；`watch_only` 忽略输入；终端进程由 Windows 用户权限启动，不自动提权 |
| 信令/TURN 凭据 | 被控端内存、信令网关环境变量 | 机密性 | TURN 短期凭证（默认 600s，HMAC-SHA1 REST）；`TurnConfig` 的 `Debug` 已脱敏（本轮修复）；网关日志不输出密码/SDP/TURN secret |
| DDNS 凭证与状态（T3.11） | Windows DPAPI 加密 `secrets.json`（`%LOCALAPPDATA%\CatClawRemote\ddns\`）；Linux 0600 `secrets.json`；状态 `state-<域名>.json`（仅公网地址/时间，0600） | 机密性、完整性 | 配置只存 `credential_name` 引用；`set-secret` 从 stdin 读取；日志/错误消息不含 Token/TSIG 密钥，HTTP 错误去掉 URL；RFC 2136 使用 TSIG 签名并验签响应；状态/凭证文件原子写入、Unix 0600 |
| ACME 账户密钥与证书私钥（T1.8） | 证书目录下 `acme-account.json`（ECDSA P-256 私钥 PEM + 账户 URL，Unix 0600）、`direct-cert.pem`（证书链）、`direct-key.pem`（TLS 私钥，Unix 0600） | 机密性、完整性 | 配置文件不含密钥；`Debug` 隐藏私钥、日志/CLI 不输出密钥；JWS ES256 账户密钥仅用于 ACME；HTTP-01 token 仅在签发期间存在；证书/私钥原子写入；直连网关可热重载证书 |
| 文件传输接收文件、临时分片与发送记录（T3.9/T4.8） | 被控端 `--file-dir` 指定目录（Linux `mz-linux-host` / Windows `mz-host`）；PC 主控端发送记录仅进程内存 | 完整性、可用性 | 仅显式启用时接收；文件名白名单/保留名拒绝/目录 canonicalize/符号链接拒绝/冲突不覆盖/SHA-256 与分块序号校验/`.mz-<hash>.part` 临时分片原子重命名；主控端发送记录（路径/文件名/大小/SHA-256/分块数/状态）仅内存，断开/新会话/退出清空；日志不打印本地路径与文件名 |
| 日志 | 各进程 stdout/stderr | 不泄露敏感数据 | `REDACTED_SECRET="<redacted>"`；敏感 payload、配置结构、控制消息 `Debug` 脱敏；输入事件只记录 `kind`；未知 DataChannel 消息只记录长度 |
| 防诈骗提示 | Android 首页横幅/「我的」卡片、Windows/Linux/局域网被控端启动横幅、被控端确认提示 | 用户知情与反诈 | 见 §5 |

## 4. 威胁建模与处置（STRIDE 摘要）

图例：**状态** = 已闭环（有实现与测试）/ 已缓解（残余风险可接受）/ 后续加固。

| ID | 类别/场景 | 威胁描述 | 严重度 | 缓解措施与证据 | 状态 |
| --- | --- | --- | --- | --- | --- |
| S1 | 伪造 | 攻击者伪造主控/被控身份，冒充合法设备 | 高 | 设备首次启动生成并持久化 Ed25519 身份；`hello.pubkey`、`connect_request.controller.pubkey`、`session_started.peer.pubkey` 使用真实公钥；签名验证使用对端公钥。`mz-core::identity` 单测含 RFC 8032 TEST 1/2 向量、文件持久化/损坏校验；Android `DeviceIdentityTest`/`Ed25519Test` 同向量。 | 已闭环 |
| S2 | 伪造/篡改 | 信令服务器或中间人替换 SDP 中 DTLS 指纹实施 MITM | 高 | `fingerprint_sig = "ed25519:" + Base64(Sign(privkey, "mz-fingerprint-v1\|<session_id>\|<offer\|answer>\|<fp>"))`；被控端验证 offer、主控端验证 answer，失败发送 `session_end{reason:"fingerprint_verify_failed"}` 并终止。`lan_flow` 集成测试 `host_rejects_offer_signed_by_other_identity_and_accepts_retry`、`controller_rejects_answer_signed_by_other_identity` 覆盖伪造签名；`mz-core` 单测覆盖篡改指纹、跨会话/跨方向重放、占位值拒绝。 | 已闭环 |
| S3 | 伪造 | 攻击者伪造信令消息/未完成 `hello` 即调用业务消息 | 中 | 网关要求先完成 `hello`；`host_register` 仅允许 host 角色、`connect_request` 仅允许 controller 角色、设备 ID 不可被其他连接抢注；协议版本不匹配返回 `unsupported_version`。`mz-signaling` `ws_flow`/`session_flow` 测试覆盖。 | 已闭环 |
| R1 | 抵赖/重放 | 旧会话的 offer/answer 或旧 SAS 被重放到新会话 | 中 | 签名消息绑定 `session_id`、方向（offer/answer）与规范化指纹；配对记录记录 `first_sas`/`last_sas` 并在界面/日志展示；确认码或公钥标识不匹配时用户可拒绝。`mz-core` 单测覆盖跨 session/跨方向重放拒绝。 | 已闭环 |
| T1 | 篡改 | 篡改运行中被控端配置/画面/输入 | 中 | 媒体/控制走 DTLS-SRTP/DTLS DataChannel；JSON 控制消息解析失败仅记录错误不执行；输入事件坐标归一化并按平台映射；`ControlMessage` 有类型白名单与长度限制（剪贴板 8000 字、帧分片上限）。 | 已闭环 |
| I1 | 信息泄露 | 窃听明文 `ws://` 信令获取一次性密码、设备码、SDP/候选地址 | 中（仅限隔离/受信网络） | 正式直连模式（`--direct`）强制 WSS + 证书指纹固定；模式 A 经 Cloudflare Tunnel 为 WSS；被控端启动明文提示安全警告（本轮新增），文档明确 `ws://` 仅用于隔离测试网；媒体始终 DTLS-SRTP 端到端加密，信令被窃听也难解媒体。**残余见 §6 M1**（后续将 TLS 作为默认）。 | 已缓解（部署约束） |
| I2 | 信息泄露 | 设备身份种子/配对记录被备份、其他应用或同机其他用户读取 | 中 | Unix 0600；Windows 用户目录 ACL；Android 应用私有目录且 `allowBackup=false`；`DeviceIdentity`/`HostConfig`/`HostInfo` 等 `Debug` 不输出种子/密码；配对文件不存私钥/密码。**残余见 §6 M3**（未接 DPAPI/Keystore/加密文件）。 | 已缓解（OS 隔离） |
| I3 | 信息泄露 | 日志打印密码、SAS 上下文之外的敏感内容、剪贴板/输入详情或未知消息原文 | 中 | `mz-core` 新增 `REDACTED_SECRET`，对 `IceServer.credential`、`HostRegisterPayload.one_time_password_hash`、`ConnectRequestPayload.password`、`TurnCredentialsPayload.credential` 手工 `Debug` 脱敏；`ControlMessage::Debug` 隐藏剪贴板文本，输入事件只输出 `kind`；`HostConfig`/`HostInfo`/`ControllerConfig`/`WindowsHostOptions`/`LinuxHostOptions`/`LinuxControllerOptions` 密码脱敏；`webrtc_lan` 未知消息只记录长度；`TurnConfig` 秘密字段脱敏（本轮修复）。回归测试：`mz-core` `sensitive_payload_debug_is_redacted`、`debug_output_redacts_clipboard_text_and_input_details`；`mz-lan` `host_config_debug_redacts_password`、`controller_config_debug_redacts_password`；`mz-win-core` `options_debug_redacts_password`；`mz-linux` `linux_options_debug_redacts_password`；`mz-signaling` `turn_config_debug_redacts_secrets`。**残余见 §6 L1**（终端主动打印一次性密码、CLI `--password` 参数可见）。 | 已闭环（残余低） |
| I4 | 信息泄露 | 剪贴板或屏幕内容被持久化/上报/被第三方分析 | 中 | 剪贴板仅在会话中经 DTLS DataChannel 传输、可关闭、不落盘；日志仅记录字符数；无遥测/分析 SDK。详见 [privacy.md](privacy.md)。 | 已闭环 |
| D1 | 拒绝服务 | 攻击者大量连接/刷消息/猜密码耗尽信令或被控端资源 | 中 | 连接级消息限流（默认 120 条/分钟，可用 `SIGNAL_RATE_LIMIT_PER_MIN` 调整）；同一主控连接连续 5 次密码错误后指数退避（30s 起翻倍、封顶 5 分钟），退避内返回 `rate_limited`；连接断开清理设备/会话并通知对端；会话期间新连接返回 `busy`；在线设备重复注册拒绝。**残余见 §6 M2**（退避只按连接、消息大小未设应用层上限）。 | 已缓解（残余中） |
| D2 | 拒绝服务 | 被控端无人值守时被恶意请求反复弹确认框/触发诈骗 | 中 | 密码校验在信令网关完成，错误密码不会进入被控端确认；通过密码后还需默认 `y/N` 人工确认；`--auto-accept` 仅在测试/受信环境使用并在启动时提示；防诈骗提示常驻。 | 已闭环（残余见 M2） |
| E1 | 权限提升 | 主控请求文件传输/剪贴板/配置等超出授权的能力 | 中 | `connection_accepted{allow_clipboard, allow_file}` 明确能力；剪贴板可关闭；文件传输由被控端 `--file-dir` 显式启用（默认关闭，未启用时拒绝 `file_offer`），且仅允许写入该目录、拒绝覆盖不同内容文件（T3.9 补充控制见 §5.11）；`ControlMessage` 侧别检查（非主机侧消息忽略并记录 `kind`）；被控端输入注入以当前用户权限运行（不申请 SYSTEM/管理员）。 | 已闭环 |
| E2 | 权限提升 | 依赖投毒、漏洞或 GPL/AGPL 许可污染进入 MIT 仓库 | 高 | `Cargo.lock` 固定版本；`cargo deny check licenses advisories bans` 通过（白名单仅宽松许可；禁止 GPL/AGPL/SSPL）；`cargo audit` 扫描 364 个依赖 0 漏洞；本轮升级 `hickory-resolver 0.25.2 → 0.26.4` 修复 hickory-proto 多个 RUSTSEC 漏洞，移除 unmaintained 的 `rustls-pemfile 2.2.0`（RUSTSEC-2025-0134）改用 `rustls-pki-types` `PemObject`；CI 增加 `cargo-audit` 检查。**残余见 §6 L2**（CI 首次运行需联网拉取 advisory-db；`multiple-versions` 仅有告警不阻断）。 | 已闭环 |
| E3 | 滥用/社会工程 | 被控端被用于电信诈骗（诱导受害者安装、开启远程控制并转账） | 高（产品合规） | Android 首页常驻「防诈骗提示」横幅与「我的」卡片（96110）；被控端确认提示与启动横幅提醒“仅在本人知情同意时允许远程控制”；不提供静默安装/隐藏运行/自动接受（默认人工确认）；确认提示展示主控名称/平台/公钥标识与密码校验状态；Android 首次配对显示 SAS 并要求用户核对；支持随时拒绝/断开。截图见 `docs/screenshots/android-windows/android-antifraud-banner.png`、`android-antifraud-settings.png`。**残余见 §6 L3**（用户仍可能被话术诱导点击信任/输入 y，需持续教育）。 | 已缓解（产品控制） |
| S4 | 伪造 | 同名/仿冒主机诱导用户配对 | 中 | 首次配对/握手展示主机名 + 6 位 SAS + 主机公钥标识（与主机日志 `local_key` 一致）；已配对记录按公钥索引；Android 已配对重连仍验证签名；用户可在「我的」中忘记设备。 | 已闭环 |

> 说明：上表“严重度”为固有风险等级（未计缓解），闭环后残余等级见 §6。

## 5. 关键安全控制与验证证据

### 5.1 身份、签名与配对

- 设备身份：`crates/mz-core/src/identity.rs`、Android `net/DeviceIdentity.kt` + 纯 Kotlin `net/Ed25519.kt`（无新增第三方加密依赖）。
- 握手规范：见 [protocol.md §3](protocol.md)；三端（Windows/Linux Rust 与 Android）互操作已实测（`docs/screenshots/device-identity/verification.txt` 第三、四、六节）。
- 首次配对：Android `PairingSheet.kt` + `PairingStore.kt`；Rust `mz-core::pairing::PairingStore`；取消配对发送 `session_end{reason:"user_rejected"}` 且主机立即恢复等待；已配对重连仍验签。

### 5.2 一次性密码、被控端确认与防滥用

- 一次性密码：`SHA-256(device_id + ":" + password)`（`mz-core::hash_one_time_password`），信令网关恒定时间比较；服务端默认 TTL 300s（`SIGNAL_HOST_PASSWORD_TTL_SECS`）；局域网 PoC 默认 7 天（仅测试模式）。
- 密码错误退避：同一主控连接 5 次错误后 30s 起指数退避（cap 5 分钟），退避内 `rate_limited`（`mz-signaling/tests/session_flow.rs::repeated_bad_passwords_trigger_backoff`、`mz-lan/tests/lan_flow.rs::wrong_passwords_trigger_rate_limited_on_same_signaling_connection`）。
- 被控端确认：默认终端 `y/N`（`parse_connection_confirmation` 仅接受 `y`/`yes`，其他/EOF 拒绝）；拒绝返回 `user_rejected` 并继续等待；会话中并发请求返回 `busy`（`lan_flow` 三项测试）。
- 主控端失败原因映射：`RemoteSession.kt::translateConnectionFailureReason` + `ConnectionReasonTest`。
- 连接级限流：默认 120 条/分钟（`SIGNAL_RATE_LIMIT_PER_MIN`），超限返回 `error{code:"rate_limited"}`（`session_flow::rate_limit_returns_error`）。

### 5.3 传输与本地存储

- 媒体/控制：WebRTC DTLS-SRTP + SCTP DataChannel；TURN 短期凭证（`mz-signaling/src/turn.rs`）；信令不参与媒体密钥分发。
- 直连 TLS：`mz-lan/src/tls.rs` 自签证书持久化、`PinnedFingerprintVerifier` 严格比对 SHA-256；Android `DirectTls.kt` 首次只读探测 + TOFU，`PinnedTrustManager` + 固定证书校验；Rust 侧 `rustls-pki-types` 解析 PEM（本轮迁移）。

### 5.4 日志脱敏与防诈骗提示（T6.5）

- 脱敏常量与结构化脱敏位置见 §4 I3；新增/更新测试全部通过（见 5.5）。
- 被控端启动与确认提示打印防诈骗提醒；Android 首页横幅、「我的」页卡片与「隐私与安全」副标题 `端到端加密 · 本地保存身份/配对 · 不采集业务数据`；截图 `android-antifraud-banner.png`、`android-antifraud-settings.png`。
- Android 清单 `android:allowBackup="false"`，避免设备身份种子、配对记录与 TOFU 指纹进入云备份。

### 5.5 依赖与许可审计（2026-12-24 本地复现）

| 检查 | 命令 | 结果 |
| --- | --- | --- |
| 许可/漏洞/禁用项 | `cargo deny check licenses advisories bans` | `advisories ok, bans ok, licenses ok`（exit 0） |
| RustSec 漏洞扫描 | `cargo audit` | 加载 1689 条安全公告，扫描 364 个 crate 依赖，**0 漏洞**（exit 0）；T3.11 新增 DDNS 依赖后复核扫描 **373** 个依赖仍 0 漏洞；T1.8 新增 ACME 依赖后复核扫描 **374** 个依赖仍 0 漏洞 |
| 依赖升级 | `crates/mz-core/Cargo.toml`、`crates/mz-lan/Cargo.toml`、`crates/mz-lan/src/tls.rs`、`crates/mz-core/src/resolver.rs` | `hickory-resolver 0.25.2 → 0.26.4`（`hickory-net`/`hickory-proto` 同步 0.26.4，特性 `tokio,system-config,https-ring,tls-ring,rustls-platform-verifier`，移除 `webpki-roots`）；移除 `rustls-pemfile 2.2.0`（RUSTSEC-2025-0134 unmaintained），改用 `rustls-pki-types 1` 的 `PemObject`；resolver 单测与 mock DNS 测试全部通过 |
| 许可清单核对 | `deny.toml`、`THIRD_PARTY_LICENSES.md` | 白名单新增 `IJG`（`jpeg-encoder`，BSD 风格宽松许可，需保留 IJG 致谢）与 `CDLA-Permissive-2.0`（`webpki-root-certs`，仅 CA 根证书数据，宽松数据许可，无 copyleft 义务）；无 GPL/AGPL/SSPL；新增 internal path 依赖 `version` 以通过 wildcard 检查 |

### 5.6 测试与构建结果

- Windows（release）：
  - `mz-core` 39 passed（含 identity/pairing/stream 脱敏测试、resolver 8 项）；
  - `mz-lan` lib 15 passed + `lan_flow` 9 passed；
  - `mz-win-core` 17 项中 13 passed；`capture` 3 项与 `input::tests::mouse_move_updates_cursor_position` 在当前 RDP 会话断开（非交互桌面）环境因 `BitBlt/GetCursorPos` 失败，属环境限制，与本次安全改动无关（会话活跃时此前 17/17 通过）；
  - `mz-signaling` 5 unit（含新增 TURN 脱敏）+ 5 `session_flow` + 1 `ws_flow` passed；
  - `cargo clippy -p mz-core -p mz-lan -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过，`mz-host` release 重建成功。
- Debian（Linux）：
  - `mz-core` 39 passed；`mz-linux` 5 passed（含 `linux_options_debug_redacts_password`）；`mz-linux` release 构建成功并更新 `/opt/mz-linux-test`。
- Android：
  - `testDebugUnitTest` 35 passed（DeviceIdentityTest 5、DirectTlsTest 9、PairingStoreTest 3、ConnectionReasonTest 2、AppStateTest 16）、`assembleDebug` 成功；
  - 新 APK 已安装到 `emulator-5554` 并截取防诈骗首页/设置页截图（见 §5.4）。

### 5.7 T3.11 DDNS 补充控制与验证（2026-12-24）

- **凭证保护**：`DdnsConfig` 只保存 `credential_name` 引用（`Debug` 不含密钥）；Windows `DpapiSecretStore` 用 `CryptProtectData`/`CryptUnprotectData` 当前用户作用域加密后保存 Base64 密文，单测 `dpapi_store_encrypts_at_rest_and_roundtrips` 验证磁盘文件不含明文且可往返；Linux `FileSecretStore` 0600 文件（测试校验权限位）；测试使用 `MemorySecretStore`。`mz-ddns set-secret` 从 stdin 读取密钥，避免命令行/进程列表泄露。
- **日志/错误脱敏**：DDNS 检查日志只输出 provider/domain/公网地址/记录摘要；Cloudflare Token 仅放 `Authorization` 头；DuckDNS Token 在 HTTPS 查询串中，所有 `reqwest` 错误统一 `without_url()` 去除 URL；集成测试在 TRACE 级捕获日志并断言不含 `test-cf-token-secret`、`duck-secret-token-xyz` 与 `Bearer`，错误路径断言不含 Token。
- **RFC 2136 / TSIG**：`hickory-proto 0.26.4` 启用 `dnssec-ring`，使用 `TSigner` 对 UPDATE 签名（`HMAC-SHA256/384/512`），并用 `TSigVerifier` 验证响应 TSIG，同时校验响应消息 ID、`OpCode::Update` 与 `ResponseCode::NoError`；错误密钥/无 TSIG 响应被拒绝（集成测试 `rfc2136_*`）。
- **STUN 安全**：事务 ID 由 `ring::SystemRandom` 生成；使用已连接 UDP 套接字过滤来源地址；严格校验 Binding Response 类型、magic cookie、事务 ID 与属性长度；不向 STUN 服务器发送域名或凭证。
- **变更才更新与状态**：状态文件保存最近成功更新的公网地址（Unix 0600、原子替换、版本/provider/domain 校验）；未变化时不调用服务商；Cloudflare 额外比对当前记录内容/TTL/proxied 避免重复 PUT；服务商失败不推进状态（下一轮重试）。
- **调度与退避**：失败退避 30s 起翻倍、封顶 15 分钟（`backoff_delay` 测试）；`run_loop` 启动立即检查、默认 300s 周期、15s 本地默认路由出口检测（变化立即触发）、取消信号退出（集成测试 `run_loop_checks_immediately_and_stops_on_cancel`）。
- **TTL 生效验证**：配置强制 TTL 60–120 秒；集成测试用 TTL=1s 的模拟权威 DNS 验证记录变化后 2 个 TTL 内解析到新地址，`force_refresh` 立即生效。
- **依赖**：新增 `reqwest 0.13.5`（`rustls-no-provider` + ring provider，不启用 aws-lc）与 `hickory-proto` `dnssec-ring`；`cargo deny check licenses advisories bans` 三项通过、`cargo audit` 扫描 373 个依赖 0 漏洞；`THIRD_PARTY_LICENSES.md` 已登记。
- **测试**：Windows `mz-ddns` 18 unit + 8 integration passed（含 DPAPI、mock Cloudflare A/AAAA 变更、DuckDNS、RFC 2136 TSIG、TTL 传播、run_loop、CLI 凭证往返）；Debian 17 unit（不含 Windows DPAPI 用例）+ 8 integration passed；`cargo clippy -p mz-ddns -p mz-host --all-targets --release -- -D warnings` 通过；`mz-host` / `mz-linux-host` 已接入 `--ddns-config`。

### 5.8 T1.8 ACME 补充控制与验证（2026-12-24）

- **账户密钥与证书私钥**：`mz-acme` 使用 ECDSA P-256 账户密钥（PKCS#8 PEM），`AccountKey`/`IssuedCertificate` 的 `Debug` 隐藏私钥；账户状态 `acme-account.json` 与 `direct-key.pem` 原子写入并设 Unix 0600，CLI 仅打印域名/有效期/路径，不打印密钥；配置 JSON 不含密钥。
- **JWS/协议校验**：flattened JWS 使用 ES256 固定 64 字节签名；`protected` 绑定 `url` 与一次性 `Replay-Nonce`；`badNonce` 刷新重试最多 3 次；授权/订单状态机异常（invalid/revoked/expired 或超时）立即失败并清理 HTTP-01 token；HTTP-01 响应器仅响应当前 token，其他路径 404。
- **CSR 与证书**：每次签发生成新的 ECDSA P-256 证书私钥；CSR SAN 仅包含配置域名；返回证书用 `x509-parser` 解析叶证书 `notAfter` 并校验 PEM；`mz-lan` 发送完整证书链（叶+中间），客户端 TOFU 仍按叶证书 SHA-256 指纹固定，不因 ACME 而放宽。
- **续期与热重载**：已有有效证书（剩余 > `renew_before_days`，默认 30 天）直接复用且不联系 CA；临近过期/损坏/私钥异常时重新签发并复用账户密钥；`mz-lan` 网关默认每 30 秒检测证书文件变化并热重载 rustls 配置（失败保留旧证书并 warn），避免长期运行主机证书过期。
- **测试证据**：`mz-acme` 6 unit + 5 integration（mock ACME CA 逐请求验证 JWS、实际 HTTP-01 GET 校验 keyAuthorization、解析 CSR 并签发叶+中间证书链、链与私钥可构造 rustls 配置、复用零 ACME 请求、续期窗口重新签发且复用账户、损坏证书重签、CLI validate）；`mz-lan` 新增证书链加载测试与热重载测试（新指纹连接成功/旧指纹失败）；Windows 与 Debian 均通过；`cargo deny check licenses advisories bans` 与 `cargo audit`（374 依赖）通过。
- **残余风险**：见 §6 M5（本地密钥文件依赖 OS 权限/0600，未接 OS 密钥库加密）与 L8（真实 Let's Encrypt 需域名/80 端口，当前以 mock CA 验证）。

### 5.9 T3.6 Windows 隐私屏补充控制与验证（2026-12-24）

- **功能与边界**：`WindowsHostOptions.privacy_screen` 默认 `false`，仅通过 `mz-host --privacy-screen` 显式开启；在 DataChannel `OnOpen` 后、会话期间由独立线程创建全黑 `WS_POPUP | WS_VISIBLE` + `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` 窗口覆盖目标显示器（默认主显示器，T3.4 起随 `--monitor` 覆盖所选显示器矩形，`start_on_rect`）；会话结束/异常/任务取消时 `WindowsPrivacyScreen::Drop` 发送 `WM_CLOSE`、销毁窗口、join 线程并注销窗口类，不残留窗口或进程。
- **抓屏排除与交互**：调用 `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` 将隐私屏从 WGC/录屏中排除，避免主控端看到黑屏；`WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`，`WM_SETCURSOR` 隐藏本地鼠标指针；调用失败或窗口创建失败仅记录告警并降级为无隐私屏/可能黑屏，不影响会话。
- **数据与日志**：隐私屏不采集/上传额外数据、不写文件；日志只记录开启/关闭、尺寸与 `excluded_from_capture`，不含敏感内容；`Debug` 只输出 hwnd。
- **测试证据**：`privacy::tests::starts_and_stops_excluded_fullscreen_overlay` 验证窗口创建、`IsWindowVisible`、`GetWindowDisplayAffinity == WDA_EXCLUDEFROMCAPTURE` 与 `Drop` 后 `IsWindow == 0`；`cargo test -p mz-win-core --release -- --test-threads=1 --skip capture::tests --skip mouse_move_updates_cursor_position` → 14 passed；`cargo clippy -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过；`mz-host --help` 显示 `--privacy-screen`；详见 `docs/screenshots/privacy/verification.txt`。
- **残余风险**：见 §6 L9（旧版 Windows 不支持 `WDA_EXCLUDEFROMCAPTURE` 时远端可能看到黑屏；真实显示器/WGC 人工观感尚未在当前无交互桌面环境截图验证；Linux 隐私屏待后续）。

### 5.10 T3.4 Windows 多显示器与 DPI 补充控制与验证（2026-12-24）

- **显示器枚举与选择**：`mz-win-core::enumerate_monitors` 仅读取系统显示信息（设备名/友好名称/矩形/主显示器标记/DPI），不采集其他数据；`MonitorSelector` 支持 `primary` 与 1 起始编号，越界/非法值在启动前报错（错误消息列出当前可用显示器摘要）；`WindowsHostOptions.monitor` 默认 `Primary`，`Debug` 输出选择但密码继续脱敏。
- **捕获与输入边界**：WGC 以所选显示器中心点 `MonitorFromPoint(..., MONITOR_DEFAULTTONEAREST)` 获取句柄并 `CreateForMonitor`；GDI 回退 `BitBlt` 使用目标显示器 `left/top` 源坐标与尺寸；鼠标事件坐标先 `clamp(0..=1)` 再映射到所选显示器物理像素，并以 `MOUSEEVENTF_VIRTUALDESK` 换算到虚拟桌面（`0..=65535` clamp），不会越出目标显示器或整张虚拟桌面；键盘映射逻辑不变。
- **DPI 感知**：进程启动早期幂等启用 Per-Monitor V2 DPI 感知（`SetProcessDpiAwarenessContext`，失败回退 `SetProcessDPIAware`），捕获尺寸与输入坐标统一使用物理像素；`GetDpiForMonitor` 失败时按 96 DPI 回退并记录 debug 日志，不阻塞会话。
- **隐私屏一致性**：`--privacy-screen` 与捕获共用所选显示器矩形（`WindowsPrivacyScreen::start_on_rect`），避免捕获副屏时只遮盖主屏导致本地旁观者看到远端操作内容；窗口排除抓屏与 `Drop` 清理逻辑保持不变。
- **测试证据**：Windows `mz-win-core` 非截屏测试 20 passed（新增多显示器选择/DPI 换算/虚拟桌面输入坐标/指定矩形隐私屏单测与真实枚举测试），`invalid_monitor_selector_reports_available_monitors` 单独通过，`cargo clippy -p mz-win-core -p mz-host --all-targets --release -- -D warnings` 通过，`mz-host --list-monitors`、`--monitor 99`/`abc` 与 `--monitor 1` 启动冒烟通过；详见 `docs/screenshots/multimonitor/verification.txt`。
- **残余风险**：见 §6 L10（当前环境单虚拟显示器，真实多显示器/高 DPI 人工验证与会话中切换显示器待后续）与 L9（隐私屏物理观感验证）。

### 5.11 T3.9 文件传输补充控制与验证（2026-12-24）

- **显式启用与边界**：Windows 被控端 `WindowsHostOptions.file_transfer_dir` 默认 `None`（关闭），仅 `mz-host --file-dir <目录>` 显式启用；未启用时对任何 `file_offer` 回复 `file_reject{reason:"file_transfer_disabled"}`（回复 ID 截断至 64 字符防反射放大）；启用后仅在当前已授权会话内接收，`FileReceiver` 将输出目录 canonicalize 并校验目标路径 parent 必须等于该目录。
- **文件名与路径安全**：`mz-core::file::sanitize_file_name` 拒绝空名、超 255 字节、首尾空白/点号、控制字符、`/` `\` `<` `>` `:` `"` `|` `?` `*`、`.`/`..` 与 Windows 保留设备名（`CON`/`PRN`/`AUX`/`NUL`/`COM1–9`/`LPT1–9`）；`partial_file_name` 使用内容哈希生成 `.mz-<sha256 前 32 位>.part`，不拼接用户文件名；拒绝符号链接/非普通文件的临时分片与目标路径。
- **完整性与防覆盖**：单文件默认上限 4 GiB（可配置）、ID 仅允许 `[A-Za-z0-9_.-]{1,64}`、SHA-256 必须 64 位十六进制；同名目标已存在时仅在其大小与 SHA-256 均匹配时按 `offset=size` 幂等完成，否则 `destination_exists` 拒绝覆盖；收齐分块后 `sync_all`、整文件 SHA-256 与大小校验通过才原子重命名，校验失败删除分片并回复 `hash_mismatch`；分块校验 ID、连续序号、单块 ≤64KB、非末块恰为 64KB、末块精确到 `size`，异常回复 `invalid_chunk`/`sequence_error`/`size_mismatch`（序号错误保留已写分片供续传）。
- **资源与传输边界**：`mz-lan` 将 SCTP `max-message-size` 设为 256KB 并设置 DataChannel 发送缓冲上限 4 MiB（大文件分块受背压约束，不无限堆内存）；接收端同一时刻仅接受一个传输（其余 `busy`），结果缓存最多 16 条；`file` 分块走独立 DTLS 加密 DataChannel，不经过信令服务器/TURN 明文；`FileOffer` 的 `Debug` 将文件名脱敏为 `<redacted>`，主机日志仅记录消息类型/数量/原因，返回给对端的 `reason` 为机器可读枚举、不泄露本地绝对路径。
- **测试与验证证据**：`mz-core` 47 passed（文件名穿越/保留名/超长/非法 ID/哈希/分块边界）；`mz-lan` lib 22 passed（`FileReceiver` 组装与哈希、跨会话续传与尾块截断、完整分片/零字节、路径穿越/冲突/超限/`busy`、序号/长度/哈希/非法分块错误）+ `file_transfer_flow` 2 passed（真实 WebRTC `control`+`file` DataChannel 64KB 分块与跨会话续传，Windows 与 Debian 均通过）；`mz-win-core` 21 passed（文件控制消息转发）；4 个 crate clippy `-D warnings` 通过；详见 `docs/screenshots/file-transfer/verification.txt`。
- **残余风险**：见 §6 L11（无逐文件确认弹窗/病毒扫描/磁盘空间预检；Android/Flutter/Linux 被控端接入待后续；单传输串行；未做 GB 级/弱网压力测试）。

### 5.12 T3.7 系统音频补充控制与验证（2026-12-24）

- **显式启用与协商边界**：Windows 被控端 `WindowsHostOptions.audio` 默认 `false`，仅 `mz-host --audio` 显式启用；且仅当主控 offer 含 `m=audio` 时通过 `HostRuntime::accept_session_with_media(..., enable_audio=true)` 协商 Opus 发送轨（`LanAnswerer::new_with_audio` / `new_with_video_and_audio`）。未启用、offer 无音频段或无默认音频输出端点时仅记录 info/warn，不中断画面与控制会话；默认关闭状态下不采集任何系统声音。
- **采集范围与最小化**：仅通过 WASAPI 共享模式 loopback 采集默认渲染端点（`eRender/eConsole`）的系统播放混音，不访问麦克风、不枚举/选择其他设备、不录制落盘。格式解析仅接受 16 位整数 PCM、32 位浮点（含 `WAVE_FORMAT_EXTENSIBLE` 对应子格式 GUID）与 1–8 声道，拒绝其他标签/24 位 PCM/64 位浮点/非法 `block_align`；PCM 仅在进程内存中降混为 48 kHz 立体声并编码 Opus 20ms 帧（默认 96 kbps，限制 16–128 kbps），不写入磁盘或日志。
- **资源与生命周期**：WASAPI 采集在独立线程（COM MTA）运行，`GetMixFormat` 指针用 `CoTaskMemFree` 释放，10ms 轮询排空采集包，`AUDCLNT_BUFFERFLAGS_SILENT`/空指针补零；采集线程到异步编码任务使用 64 块有界通道（满则丢弃并告警，避免内存无限增长），单块上限 1 秒字节数；会话结束/异常断开通过 watch 取消 + `Drop` 置位停止并 join 线程后 `CoUninitialize`，正常结束限时等待 2 秒。
- **传输与接收边界**：音频经 WebRTC `audio/opus` 轨 SRTP 加密发送，不经过信令服务器/TURN 明文；`mz_core::audio::OpusAudioDecoder` 拒绝空包与超过 `MAX_PACKET_BYTES` 的包，输出长度受 1920 样本上限约束；`mz-core` 的 PCM 转换按 8–192 kHz、1–8 声道校验输入并钳位/丢弃非有限浮点样本。
- **测试与验证证据**：`mz-core` 55 passed（新增 `audio::tests` 8 项：PCM 格式/切分/单声道/多声道降混/44.1k 重采样/非法配置/Opus 正弦编解码/码率限制与非法帧/静音）；`mz-win-core` 音频 4 passed（PCM16/Float32、Extensible 子格式、非法格式拒绝、`loopback_start` 格式或明确无设备错误 `0x80070490`），跳过 RDP 环境用例后 25 passed；`mz-lan` lib 22 + `audio_flow` 2（真实 WebRTC 音频轨端到端发送 20ms Opus 帧并解码非静音 + 视频与音频同时协商）+ `file_transfer_flow` 2 + `lan_flow` 9 passed（Windows 与 Debian 均通过）；4 个 crate clippy `-D warnings` 通过；`mz-host --help` 与 `--audio` 启动冒烟通过；详见 `docs/screenshots/audio/verification.txt`。
- **残余风险**：见 §6 L12（当前环境无默认音频输出端点，真实 WASAPI loopback 采集/音画同步未验证；主控端播放端与音频开关 UI 待接入；Opus 未启用 FEC/DTX/自适应码率；仅采集默认播放设备，无设备选择/音量/麦克风）。

### 5.13 T3.8 Windows Service 补充控制与验证（2026-12-24）

- **显式安装与最小权限边界**：服务仅通过管理员执行 `mz-host --install-service` 显式安装，注册为 `SERVICE_WIN32_OWN_PROCESS`、`SERVICE_AUTO_START`、`SERVICE_ERROR_NORMAL`、LocalSystem（`CreateServiceW` 无用户名/密码）；安装强制要求显式 `--auto-accept`（后台无终端确认，拒绝静默默认接受）；`--uninstall-service` 停止并删除服务；`--service-status` 只读查询。服务以 `--service` 由 SCM 启动（直接终端运行会因 1063 拒绝），在枚举显示器前分支；本机已安装服务列表无残留（临时测试服务均在同一命令 `finally` 中停止/删除并验证 `sc query` 1060）。
- **凭据与配置保护**：`ServiceConfig` 仅保存 `agent_args` 与 DPAPI 机器作用域密文 `password_dpapi`，不保存明文密码；`Debug` 对密文输出 `<redacted>`；`agent_args` 校验拒绝 `--service`/`--agent`/`--install-service`/`--uninstall-service`/`--service-status`/`--service-name`/`--service-config`/`--password`（含 `--password=`）；配置文件先写 `.tmp` 再替换，默认路径 `%ProgramData%\CatClawRemote\service.json` 安装时用 `icacls /inheritance:r /grant:r *S-1-5-18:F *S-1-5-32-544:F` 限制为 SYSTEM/Administrators 完全控制；Agent 密码经 `CreateEnvironmentBlock` 注入 `MZ_HOST_PASSWORD`（不进命令行），Agent 启动读取后立即 `remove_var`；服务/Agent 日志不记录密码。残留风险：DPAPI 为机器作用域（同机管理员可解密），自定义 `--service-config` 路径由管理员自行保证目录 ACL。
- **会话隔离与进程边界**：服务监督器每 250ms 通过 WTS 枚举选择目标会话（排除 Session 0；选择 `WTSActive` 与活动控制台 `WTSConnected` 预登录会话），对已登录用户使用 `WTSQueryUserToken`+`DuplicateTokenEx` 启动 `User` Agent 到 `winsta0\default`；对无用户令牌的登录界面使用复制服务 SYSTEM 令牌 + `SetTokenInformation(TokenSessionId)` 启动 `SystemFallback` Agent 到 `winsta0\Winlogon`。仅当会话活跃且 Agent 身份与当前登录状态一致时保持运行，会话结束/身份变化即终止重建；`CreateProcessAsUserW` 使用 `CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW`，Agent 环境继承目标用户令牌并通过环境变量仅获必要配置；退出/启动失败按 2–30s 指数退避（稳定运行 ≥30s 重置），避免崩溃风暴；服务停止时终止全部 Agent 并等待 3 秒、关闭句柄。
- **测试与 SCM 实测证据**：`service::tests` 9 项单测通过（DPAPI 加解密/配置无明文/Debug 脱敏、控制参数与空密码拒绝、Windows 参数引用、Agent/服务命令行构建、环境块注入/替换与非法输入、WTS 会话选择、退避、状态标签、WTS 枚举）；`mz-win-core` 跳过 RDP 环境用例 34 passed（完整 35 passed/4 failed 为环境限制）、`mz-core` 55、`mz-lan` 全量回归通过、4 crate clippy 通过；真实 SCM 实测临时服务安装/自动启动/RUNNING、Session 2 以 `SystemFallback`+`winsta0\Winlogon` 拉起 Agent（SessionId=2、命令行无密码、Agent 日志注册网关/GDI 捕获 1024×768/监听端口）、端口冲突下 2s/4s 退避后恢复、收官卸载后服务不存在且无残留进程/端口；详见 `docs/screenshots/service/verification.txt`。
- **残余风险**：见 §6 L13（当前环境无已登录用户会话，`User` 路径未实测；未从主控端实际连接验证登录界面画面/输入；UAC consent 安全桌面与已登录用户锁屏桌面切换/uiAccess 输入未实现/未验证；停止为 `TerminateProcess`、无 SCM 失败自动重启、日志无轮转、卸载保留配置/日志；服务部署默认 `%LOCALAPPDATA%` 路径在用户 Agent 与 SYSTEM 回退 Agent 间可能不一致）。

### 5.14 T4.6/T4.7 PC 前端多显示器与域名直连补充评审（2026-12-24）

- **输入与地址校验**：`DirectEndpoint.parse` 仅接受 `wss://`（裸输入默认补 `wss://`）、默认端口 8443/路径 `/ws`，支持域名/IPv4/方括号 IPv6；拒绝 `ws://`/`http://` 等非 TLS 协议、URL 中携带用户名/密码、查询参数/片段、包含空白/非法字符的主机与超出 1–65535 的端口，并返回中文错误；临时密码沿用 6 位数字校验。
- **解析与指纹确认（TOFU）**：解析使用系统 DNS（`InternetAddress.lookup`，可注入测试替身），过滤 IPv6 link-local 并去重；证书探测通过 `SecureSocket.connect(onBadCertificate: (_) => true)` 进行只读 TLS 握手并读取叶证书 DER，用纯 Dart SHA-256 计算指纹，**不发送密码或应用数据**，5 秒超时；首次连接强制弹出确认弹窗，展示主机地址、A/AAAA 与按 8 位分组的 SHA-256 指纹供与被控端终端指纹逐位核对，用户确认后才记录 TOFU 并开始握手；同一主机再次连接命中 TOFU 直接开始；指纹变化时弹出「证书指纹已变化，已拒绝连接」展示期望/实际指纹，仅允许取消或清除信任记录，不建立连接、不更新信任记录。
- **敏感数据与边界**：直连输入与解析结果、TOFU 记录（`host:port -> fingerprint`）仅保存在 Flutter 进程内存，应用退出即清空；不写入磁盘/日志、不上传；`DirectPrompt`/`DirectEndpoint` `Debug` 不输出密码。T4.6 显示器列表/切换与全屏布局为前端演示状态（仅内存），不采集真实远端显示器信息。（T4.7 后续已将 TOFU 信任记录持久化至用户目录 `direct-trust.json`，见 5.18。）
- **测试证据**：`flutter analyze` 无问题；`flutter test` 14 项通过，其中 7 项纯逻辑（直连 URL 解析与非法输入、A/AAAA 分离/过滤/去重、无记录/异常错误、SHA-256 已知向量、指纹规范化与分组、TOFU 三态）+ 3 项新增 widget（多显示器/全屏/适配；域名直连解析/首次确认/TOFU 命中/连接；指纹变化拒绝与清除信任记录），原有 4 项回归通过；详见 `docs/screenshots/desktop-t4-6-7/verification.txt`。
- **残余风险**：见 §6 L14（PC 前端确认信任后的会话/握手仍为模拟，真实直连 WSS/TLS 指纹固定与配对需 T4.2 Rust FFI；TOFU 记录仅内存不持久；TLS 探测使用 `onBadCertificate` 仅为读取证书供人工核对，正式 Rust 连接需严格指纹固定；显示器列表/全屏为前端演示，OS 级窗口全屏与真实显示器枚举待 FFI/窗口控制接入）。

### 5.15 T4.2 Rust FFI 边界补充评审（2026-12-24）

- **凭据与日志边界**：`FfiConnectRequest` 仅在内存中经 FFI 传递密码，自定义 `Debug` 将 `password` 脱敏为 `<redacted>`（新增单测断言）；`FfiSessionEvent`/`FfiFrame`/错误事件不包含密码；会话日志不打印请求结构；与既有 `ControllerConfig`（`Debug` 脱敏）一致。Dart `NativeBridge` 不持久化密码或事件流；身份/配对文件仍按既有 `identity_path`/`pairing_path` 或默认路径（已有安全评审 M3/L1 约束）加载。
- **FFI 输入与输出校验**：`send_input` 要求会话存在且控制 DataChannel 已打开，`convert_input` 校验事件类型与取值（`mouse_move` 有限坐标并钳位 0–1、`mouse_button` 1–5、`wheel` 有限增量、`key` keysym 非 0），拒绝未知类型/NaN/非法按键；`read_latest_frame` 仅返回内存中当前会话最新帧（JPEG 回退或 H.264 Annex-B），会话关闭/移除后返回 `None`；`close_session` 移除会话注册表并发送关闭信号，任务结束中止媒体任务并调用 `session.close()`。
- **动态库加载**：Dart `locateNativeLibrary` 仅接受显式路径、`MZ_FFI_LIB_PATH` 或可执行文件同目录的 `mz_ffi.dll`/`libmz_ffi.so`，**不搜索当前工作目录或相对开发构建路径**，降低 DLL 替换/劫持风险；发布时应将动态库与可执行文件放在可信安装目录（建议签名）；`flutter_rust_bridge` 固定为 2.13.0（Rust/Dart/codegen 同版本），生成文件不手改。
- **依赖与许可**：新增 `flutter_rust_bridge 2.13.0`（MIT）及 26 个传递 crate（总 401 个依赖）；`cargo deny check licenses advisories bans` 输出 `advisories ok, bans ok, licenses ok`，`cargo audit` 扫描 401 依赖 0 漏洞；`THIRD_PARTY_LICENSES.md` 已登记。
- **测试与验证证据**：`cargo test -p mz-ffi` 3 项通过（含真实本地 `HostRuntime` 会话：connected/frame/JPEG 读取/输入转发/关闭与 `Debug` 脱敏；Windows 与 Debian 均通过）；`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过；`flutter analyze` 无问题；`flutter test` 17 项通过（含 `native_bridge_test.dart` 3 项与真实 `mz_ffi.dll` 加载冒烟 `FFI_BRIDGE_OK`）；详见 `docs/screenshots/ffi/verification.txt`。
- **残余风险**：见 §6 L15（`AppState` 尚未接入 `NativeBridge`；帧缓冲区为内存拷贝与序号句柄而非共享内存/平台纹理；H.264 原始访问单元未解码、音频轨未播放；Flutter runner 原生库构建/打包尚未自动化；Dart 侧真实会话端到端与性能未测）。

### 5.16 T4.3 阶段一 / T4.4 PC 前端真实 FFI 会话与键鼠采集补充评审（2026-12-24）

- **真实 FFI 连接路径**：仅当 `locateNativeLibrary()` 找到 `mz_ffi` 动态库时 `main()` 注入 `NativeBridge`，且仅「域名/IP 直连」使用真实 Rust 会话（`wsUrl`、设备码、临时密码、`tlsFingerprint`、`enableVideo=false`/`enableAudio=false`）；其余情况仍为模拟握手。密码在 TOFU 首次确认弹窗期间暂存于 Dart 内存，确认、取消、错误或断开后立即清除；`FfiConnectRequest.Debug` 对密码脱敏，事件/诊断/历史/日志不含密码。连接复用既有 Rust 控制器的 TLS 指纹固定、Ed25519 SDP 验签、SAS 与配对记录校验。
- **画面数据边界**：`frame` 事件触发 `readLatestFrame` 读取 JPEG 回退帧字节，经 Flutter `Image.memory` 本地软件解码显示；不写入磁盘、不上传；H.264 原始访问单元不直接显示（提示待解码），避免把未解码码流渲染到界面。事件中真实统计（RTT/码率/fps/丢包/路径/候选/IP 族/编解码）替换原模拟诊断；关闭/异常断开清理帧、SAS 与订阅并记录历史。
- **输入安全与限制**：鼠标坐标按实际画面内容区域换算并钳位 0–1；按键仅 1–5；滚轮有限增量；键盘仅映射 ASCII 可打印字符与常用特殊键到 X11 keysym（大写字母归一为小写 keysym 由显式 Shift 事件处理），未知键忽略；所有输入经加密控制 DataChannel 发送并在 Rust `send_input` 再次校验；Windows 下 Ctrl+Alt+Del 为安全注意序列，应用无法捕获或注入，锁屏/UAC 安全桌面仍受 T3.8 L13 限制；未支持 IME/Unicode/CapsLock/相对指针/多指手势。
- **测试证据**：`flutter analyze` 无问题；`flutter test` 20 项通过（新增 `native_session_test.dart` 3 项：真实 FFI 会话事件/JPEG 帧/统计/鼠标与键盘/滚轮/右键/断开，连接错误，异常断开历史；原有 17 项回归）；Rust `cargo test -p mz-ffi` 3 项（真实本地 HostRuntime）与 Debian 验证保持通过；详见 `docs/screenshots/desktop-ffi-session/verification.txt`。
- **残余风险**：见 §6 L16（H.264 解码与共享内存/平台纹理/Flutter 纹理组件未实现，JPEG 帧经 FFI 拷贝 + 软件解码未做性能基准；设备码模式真实会话与 TOFU 持久化未做；键盘 IME/Unicode/CapsLock、相对指针/手势、OS 全屏/真实多显示器未做；Flutter runner 自动构建打包缺失；Dart 侧真实会话端到端仅用 fake transport 测试）。

### 5.17 T4.3 阶段二 H.264 软件解码补充评审（2026-12-24）

- **解码路径与许可**：`mz-ffi` 使用 `openh264 0.9.10`（BSD-2-Clause，已在依赖树/许可清单，无新增 crate；源码构建，Windows 无 nasm 时构建脚本自动回退纯 C++，可设 `OPENH264_NO_ASM=1`）从 WebRTC H.264 视频轨（RTP 解包为 Annex-B 访问单元）软件解码为 RGBA；仅在内存 `StoredFrame` 缓存最新帧，随会话关闭/替换释放，不落盘/不上传；首帧解码前每 2 秒发送 RTCP PLI 请求关键帧，解码失败/等待关键帧仅记 debug 日志。
- **帧边界与显示**：`frame` 事件返回 `format="rgba"` 与真实宽高；`read_latest_frame` 仍按序号句柄拷贝最新帧字节（上限由解码分辨率决定）；Flutter `NativeRemoteView` 通过 `ui.decodeImageFromPixels` 生成 `ui.Image` 并用 `RawImage` 显示，校验帧序号匹配后替换并 `dispose` 过期/旧图，避免悬挂帧复用；诊断 codec 按实际帧格式更新为 `H.264 (FFI 软件解码)` 或 `JPEG 回退 (DataChannel)`；真实 FFI 直连请求 `enableVideo=true` 优先 H.264 视频轨，被控端不支持时仍回退 JPEG DataChannel。
- **测试证据**：Rust `cargo test -p mz-ffi` 4 项通过（新增 `decodes_h264_annexb_to_rgba`：OpenH264 编码 64×48 RGB → 解码 RGBA，断言宽高/长度/alpha/颜色；Windows 与 Debian 均通过）、`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过、`mz_ffi.dll` 重建；Flutter `flutter analyze` 无问题、`flutter test` 21 项通过（新增 `H.264 软件解码 RGBA 帧显示并更新诊断`：2×2 RGBA 帧→`RawImage`/codec/分辨率/徽标；含真实 `mz_ffi.dll` 加载冒烟与全部既有回归）；`cargo deny`/`audit` 401 依赖 0 漏洞；详见 `docs/screenshots/desktop-ffi-h264/verification.txt`。
- **残余风险**：见 §6 L16（仍未实现共享内存/平台纹理（D3D11VA 共享纹理、Linux 软件纹理）与 Flutter 原生纹理组件，RGBA 帧经 FFI 字节拷贝 + 软件转 `ui.Image`；真实 H.264 视频轨端到端与帧率/时延/CPU/大分辨率基准未执行；设备码模式/TOFU 持久化/IME/自动打包等沿用）。

### 5.18 T4.3 H.264 视频轨端到端 / T4.7 TOFU 持久化补充评审（2026-12-24）

- **真实 H.264 端到端验证**：`mz-ffi` 新增真实本地 `HostRuntime` 视频会话集成测试（`connects_to_local_host_decodes_h264_track_to_rgba`）：被控端以 `enable_video=true` 协商 H.264 视频发送轨，OpenH264 编码 64×48 测试图经 `VideoSampleSender::write_h264` 走真实 WebRTC RTP/SRTP 视频轨；主控端 FFI 以 `enable_video=true` 连接，`video_track_loop` RTP 解包为 Annex-B 后经 OpenH264 解码为 RGBA，验证 `frame` 事件（`frame_format="rgba"`、真实宽高与字节数）、`read_latest_frame` RGBA 长度/alpha/颜色、`close_session` 后 `closed` 事件与主机任务结束；测试数据仅合成图，不涉及真实屏幕内容。
- **TOFU 持久化边界（T4.7）**：`FileDirectTrustStore` 以 JSON `{"version":1,"hosts":{"host:port":"<64位SHA-256>"}}` 保存在平台用户配置目录（Windows `%LOCALAPPDATA%\CatClawRemote\direct-trust.json`、Linux `$XDG_CONFIG_HOME/catclaw-remote/direct-trust.json` 或 `~/.config/catclaw-remote/direct-trust.json`、macOS `~/Library/Application Support/CatClawRemote/direct-trust.json`）；仅保存主机键与规范化叶证书指纹，**不保存密码、私钥或会话数据**；临时文件 + 原子重命名写入，读取时文件损坏/非对象/条目指纹非法一律按未信任处理（fail-closed，下次连接重新要求人工确认），保存时跳过非法指纹；写入失败仅保留本次运行内存记录并向用户提示；`main()` 注入平台默认文件存储，测试/无法确定路径时回退内存存储；`clearDirectTrustAndClose` 同步移除持久化条目；文件未做应用层加密（与身份/配对/Android TOFU 同属 M3 残余风险，依赖 OS 用户目录权限/ACL）。
- **测试证据**：Rust `cargo test -p mz-ffi` **5 项**通过（新增真实 H.264 视频轨端到端；Windows 与 Debian 均通过）、`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过、`cargo build -p mz-ffi` 重建 `mz_ffi.dll`（更新视频轨 info 文案）；Flutter `flutter analyze` 无问题、`flutter test` **26 项**通过（新增 `DirectTrustStore` 4 项与 TOFU 持久化 widget 1 项，含真实 `mz_ffi.dll` 加载冒烟 `FFI_BRIDGE_OK` 与既有回归）；`cargo deny check licenses advisories bans` 通过、`cargo audit` 401 依赖 0 漏洞（本轮无新增 Rust 依赖）；详见 `docs/screenshots/desktop-ffi-e2e-tofu/verification.txt`。
- **残余风险**：见 §6 L16（仍未实现共享内存/平台纹理（D3D11VA 共享纹理、Linux 软件纹理）与 Flutter 原生纹理组件，帧仍经 FFI 字节拷贝 + 软件显示；真实被控端长时 H.264 会话的帧率/时延/CPU/1080p+ 大分辨率基准未做；设备码模式真实会话、IME/Unicode/CapsLock、相对指针/手势、OS 全屏/真实显示器枚举与 runner 自动打包沿用）。

### 5.19 T4.3 平台纹理 / runner 自动构建 / Linux 被控端直连补充评审（2026-12-24）

- **FFI C ABI 边界**：`crates/mz-ffi/src/c_api.rs` 导出 `mz_ffi_copy_latest_rgba`（`#[no_mangle] extern "C"`），仅只读拷贝调用方指定会话的最新 RGBA 帧到调用方缓冲区：校验空指针、非 UTF-8 会话 ID、目标指针与长度，缓冲区不足返回所需尺寸（-2）由原生侧扩容重试，无帧/非 RGBA/会话不存在返回 1，不跨 FFI 抛出 panic；不暴露密码、身份/配对或输入数据；Dart 侧 FRB 接口不变，`init_app` 新增 `platform-texture` 能力。
- **原生纹理数据流与加载边界**：Flutter 原生 runner 仅从 `MZ_FFI_LIB_PATH`、可执行文件同目录/`lib/` 子目录加载 `mz_ffi` 动态库并解析上述符号（与 Dart `locateNativeLibrary` 一致，不搜索当前工作目录），同一个进程内 `dlopen`/`LoadLibrary` 与 Dart 动态库共享 Rust 会话注册表；纹理回调只读取最新 RGBA 像素并在原生侧拷贝到 Flutter 像素缓冲，不写入磁盘、不上传、不新增第三方数据流；`markFrame`/`unregisterTexture` 校验 `textureId`，注销时释放原生缓冲；无帧时返回 1×1 透明占位，拉取失败复用上一帧避免闪烁。
- **Dart 回退与生命周期**：`MethodChannelNativeTextureBridge` 在通道缺失/平台异常时注册返回 `null`、其余调用忽略，`AppState` 保留 `RawImage`/`Image.memory` 软件显示路径；平台纹理激活后 RGBA 帧不再调用 `readLatestFrame`（减少一次 FFI 字节拷贝与 `ui.decodeImageFromPixels`）；会话关闭/断开/切换时注销纹理并重置单会话状态，注册竞态（完成前会话已切换）立即注销防止泄漏；TOFU 持久化在 Linux 应用重启后指纹变化拒绝已在真实直连中复核。
- **Linux 被控端直连（新增 `--direct`）**：复用 `mz-lan` `HostRuntime::start_direct`（自签 TLS 证书持久化、SHA-256 指纹固定、WSS 网关），CLI 校验/打印 WSS 地址与指纹；证书目录默认用户配置目录 `~/.config/catclaw-remote/direct-tls`（`$XDG_CONFIG_HOME` 优先），仍需要主控核对终端/界面显示的 SHA-256 指纹；`--auto-accept` 仅测试/受信环境。
- **验证证据**：Windows `cargo test -p mz-ffi` **6 项**、clippy 通过、`cl /W4 /WX` 语法检查 Windows 纹理桥通过、Flutter `flutter analyze` 无问题与 `flutter test` **29 项**通过、`cargo deny`/`cargo audit` 401 依赖 0 漏洞；Debian `cargo test -p mz-ffi` 6 项、`cargo test -p mz-linux --lib` 5 项、`flutter build linux --debug` 自动构建并打包 `libmz_ffi.so`，双 Xvfb 真实直连端到端显示远程桌面（`RGBA 纹理 #109 · 1280×720`）、日志 `MZ_PLATFORM_TEXTURE register/unregister`、H.264 视频轨就绪、鼠标/按键注入（远程指针与 xev 事件）与断开清理；详见 `docs/screenshots/desktop-platform-texture/verification.txt`。
- **残余风险**：见 §6 L16（Linux 为软件像素缓冲纹理非零拷贝；Windows runner 纹理/CMake 自动打包未实跑且 D3D11VA/GPU 共享纹理未实现；真实被控端长时/1080p+ 性能基准、设备码模式真实会话、IME/Unicode/CapsLock、相对指针/手势、OS 全屏/真实显示器枚举等沿用）。

### 5.20 设备码模式真实 FFI 会话与信令服务器配置补充评审（2026-12-24）

- **信令地址校验与存储**：`AppState.signalingUrl` 默认 `ws://127.0.0.1:8080/ws`，仅保存在 Flutter 进程内存（不写入磁盘/日志/配置）；`validateSignalingUrl`/`parseSignalingUrl` 仅接受 `ws://` 或 `wss://`，拒绝空值、非法格式、非 ws/wss 协议、URL 中用户名/密码、查询参数与片段，无路径时补齐 `/ws`，IPv6 字面量保持方括号；设置页输入框实时更新并明确提示「不写入磁盘」「仅支持 ws:// 或 wss://」。
- **设备码真实会话边界**：动态库可用时 `tryConnect` 校验设备码/密码后使用配置的信令地址启动真实 Rust FFI 会话（`FfiConnectRequest { wsUrl, deviceId, password, controllerName:'猫爪远程 PC 主控', enableVideo:true, enableAudio:false, tlsFingerprint:null }`）；信令地址非法时报错且**不发起 FFI 连接**（`connectCount == 0`）；密码仅在内存中经 FFI 传递且 `FfiConnectRequest.Debug` 脱敏、事件/诊断/历史不含密码；未加载动态库时保持本地模拟握手。`ws://` 为明文信令（仅本机/隔离受信网络，沿用 M1 约束与启动告警）；`wss://` 由 Rust 控制器按系统信任根做 TLS 校验（不同于直连模式的 TOFU 指纹固定）；被控端密码校验/错误退避、终端确认、SAS 配对与 SDP Ed25519 验签保持不变。诊断 `ipFamily` 按信令主机字面量标记 IPv4/IPv6/信令服务器，`remoteCandidate` 为信令主机；修复 `stats` 事件覆盖平台纹理/软件解码 codec 标记的问题。
- **验证证据**：Windows `flutter analyze` 无问题、`flutter test` **33 项**通过（新增 4 项：地址校验与规范化、设备码真实 FFI+平台纹理+stats codec 保持、非法信令地址拒绝且不发起连接、设置页编辑信令地址）；Debian `flutter build linux --debug` 成功并完成真实设备码模式端到端：`mz-linux-host --bind 0.0.0.0:18080` 明文本地网关，设置页配置 `ws://127.0.0.1:18080/ws`，设备码 `MZ-CODE-LX`/`123456` 连接后显示 `远端电脑 MZ-CODE-LX · Rust FFI`、`P2P 直连 54 ms`、`Rust FFI · RGBA 纹理 #87 · 1280×720`，被控端 `password_ok=true`、H.264 视频轨就绪、鼠标/按键注入（远程指针 `x:600 y:235`）与断开清理，日志 `MZ_PLATFORM_TEXTURE register/unregister`；详见 `docs/screenshots/desktop-device-code/verification.txt`。
- **残余风险**：见 §6 L16（信令地址仅内存不持久化；`wss://` 信令服务器真实部署/证书联调与跨网络重连稳定性未做（PC 自动重连已于 10.38 完成，见 §5.23）；Windows 平台纹理实机验证、D3D11VA/GPU 共享纹理、Linux 零拷贝纹理与性能基准等沿用）。

### 5.21 T4.4 输入完善（扩展键位/Unicode/相对指针/快捷键说明）补充评审（2026-12-24）

- **输入事件边界**：主控端仅新增键位 keysym 映射（CapsLock/NumLock/ScrollLock/PrintScreen/Pause/ContextMenu、数字小键盘、F13–F24）与单码点 Unicode keysym（`0x01000000 + 码点`，含代理对 emoji）；不新增数据采集类型、不记录按键文本内容到日志（主机输入日志仍仅记录 `event.kind()`）；多码点组合字符忽略。
- **窗口内安全注意说明**：快捷键弹窗明确 Ctrl+Alt+Del 为 Windows 安全注意序列、应用无法捕获/注入，锁屏/UAC 安全桌面受 T3.8 限制；弹窗仅本地静态说明，不引入新权限或后台行为。
- **Windows 注入**：`mz-win-core::input` 将 Unicode keysym 经 `SendInput` `KEYEVENTF_UNICODE` 以 UTF-16 码元发送（`unicode_units_from_keysym` 校验码点范围/控制字符，释放事件忽略），扩展键位映射到 VK_CAPITAL/VK_NUMLOCK/VK_SCROLL/VK_SNAPSHOT/VK_PAUSE/VK_APPS/VK_NUMPAD0–9/VK_ADD/VK_SUBTRACT/VK_MULTIPLY/VK_DIVIDE/VK_DECIMAL/VK_F13–F24；纯函数单测覆盖映射与代理对，未在真实 Windows 桌面做按键注入验证。
- **Linux 注入**：`mz-linux::x11` 连接时记录最高位全零空闲 keycode；Unicode 或 keymap 未覆盖 keysym（如 F13–F24）仅在 X 服务器内存中经 `change_keyboard_mapping` 临时映射该空闲 keycode（保留至下一次不同 keysym 以让客户端按事件 keycode 解析 keysym），`X11Screen::drop` 恢复映射；无空闲 keycode 时仅 debug 日志忽略；Xvfb 集成测试与真实 xev 日志验证 CapsLock（切换后 `a`→`A`）、Num_Lock/KP_1、F13（keycode 248 → `keysym 0xffca`）到达焦点窗口。
- **相对指针与快捷键说明**：相对指针为会话级本地开关（`relativePointer`，新会话/断开重置），开启时远端指针重置 0.5/0.5 并按内容区域归一化位移增量累加钳位（不改变协议与主机注入逻辑）；快捷键弹窗为本地静态说明。
- **验证证据**：Windows `cargo test -p mz-win-core input::tests` **5 项**、clippy 通过、`flutter analyze` 无问题、`flutter test` **36 项**通过；Debian `DISPLAY=:96 cargo test -p mz-linux --lib` **7 项**（含 Xvfb Unicode 注入测试）、`flutter build linux --debug` 成功与双 Xvfb 真实端到端（扩展键位 xev 日志、相对指针远端坐标 640,360→659,369、快捷键弹窗截图、断开清理）；详见 `docs/screenshots/desktop-input/verification.txt`。
- **残余风险**：见 §6 L16（IME 中文组合输入/多指手势/剪贴板文本同步未做；Windows 真实按键注入未验证；`wss://` 信令真实联调与自动重连、Windows 平台纹理实机/D3D11VA、Linux 零拷贝纹理与性能基准沿用）。

### 5.22 T4.8/L11 文件传输面板与 Linux 被控端文件接收补充评审（2026-12-24）

- **发送边界**：仅当 PC 主控端已建立真实 FFI 会话（动态库可用、会话已连接）时启用发送；空路径/未知会话/未连接直接拒绝并显示中文错误；Flutter `sendingFile` 互斥避免并发传输；复用 T3.9 的 `mz_lan::send_file`（64KB 分块、SHA-256 校验、断点续传、120 秒超时）与独立 `file` DataChannel（DTLS 加密），不经过信令服务器明文；发送记录（本地路径、文件名、大小、SHA-256、分块数、状态）仅保存在 Flutter 进程内存，断开/新会话/应用退出即清空；日志不打印本地路径与文件名。
- **FFI 边界**：`crates/mz-ffi/src/api.rs` 新增 `send_file(session_id, path, file_id?)`，仅读取用户指定路径文件（不递归目录、不遍历文件系统），`file_id` 为空时生成本地 UUID；通过会话级 `mpsc::UnboundedSender<FileSendCommand>` 与 `oneshot` 回执交给会话引擎执行，会话结束时通道关闭；`FfiFileSendResult` 仅含文件 ID/名称/大小/SHA-256/续传偏移/分块数，不含文件内容；`init_app` 能力声明新增 `file-transfer`；FRB 绑定重新生成（2.13.0、生成文件不手改、无新增 Rust 依赖）。
- **Linux 被控端接收**：`LinuxHostOptions.file_transfer_dir` 默认 `None`；未启用时对 `FileOffer` 回复 `FileReject{reason:"file_transfer_disabled"}`（沿用 T3.9，ID 截断 64 字符）；启用时复用 `mz_lan::FileReceiver`（输出目录 canonicalize、文件名白名单/保留名/控制字符拒绝、符号链接拒绝、冲突不覆盖、单文件 4 GiB 上限、SHA-256 与分块/序号校验、`.mz-<hash>.part` 临时分片与原子重命名）；仅当前已授权会话内 `file` DataChannel 处理分块；启动日志打印接收目录路径（不含文件名）。
- **UI 边界**：文件传输弹窗仅提供路径输入与本次记录展示（不调用系统文件选择器，不读取剪贴板/相册/其他应用数据）；说明文案提示经加密 DataChannel 发送、仅支持路径输入、尚未支持图形选择器与接收端回传；快捷键弹窗移除已落地的文件传输占位条目。
- **验证证据**：Windows `cargo test -p mz-ffi` **7 项**（含真实本地 `HostRuntime` + `FileReceiver` 接收 135 KB 文件、`chunks_sent=3`、SHA-256 一致、空路径/未知会话报错）、`cargo clippy -p mz-ffi --all-targets -- -D warnings` 通过、`flutter analyze` 无问题、`flutter test` **38 项**通过（含 `sendFile` 转发与关闭后拒绝、2 项文件传输面板测试）；Debian `cargo test -p mz-ffi` **7 项**、`cargo build -p mz-linux --bin mz-linux-host` 与 `flutter build linux --debug` 成功、双 Xvfb 真实端到端（设备码模式连接 `mz-linux-host --file-dir /tmp/t437_recv`，发送 100041 字节文件，接收文件 SHA-256 一致、无残留 `.part`，host 日志 `file_accept`/`file_result`，断开后会话结束）；详见 `docs/screenshots/desktop-file-transfer/verification.txt`。
- **残余风险**：见 §6 L11（仍无图形文件选择器、进度百分比/取消/暂停、被控端到主控端文件回传、逐文件确认弹窗/病毒扫描/磁盘空间预检；Android 文件面板未接入；Windows 被控端沿用 T3.9 未重跑 E2E、Windows `flutter build windows` 未实跑；异常中断后保留的 `.mz-*.part` 临时分片需用户清理）。

### 5.23 PC 主控端真实会话意外断开自动重连补充评审（2026-12-24）

- **重连参数与凭据边界**：自动重连复用本次会话的 `FfiConnectRequest`（含信令地址、设备码、一次性密码、`tlsFingerprint`、身份/配对路径），该请求以私有字段 `_lastConnectRequest` 仅保存在 Flutter 进程内存，不写入磁盘、不进入日志/事件；`FfiConnectRequest` 的 `Debug` 已对密码脱敏；主动断开、最终失败、应用退出与重新发起连接均清除该引用与重连定时器；重连仍走真实 Rust FFI 校验（设备码/密码与 TOFU 指纹固定不变）。
- **触发与次数控制**：仅当真实 FFI 会话此前已连接（`wasSession`）且设置项 `autoReconnect` 为真时触发；最多 3 次尝试、固定 2 秒间隔（无无限重试），每次尝试为独立新 FFI 会话与新 `NativeSessionConnection`；失败达到上限清理会话状态、清空内存请求并回到连接页显示 `自动重连失败：<原因>`；手动「断开」调用 `disconnect()` 取消定时器、关闭当前连接并清除请求；关闭 `autoReconnect` 时保持原行为（记录历史并返回连接页）。
- **界面与状态隔离**：重连期间保留会话页并显示 `_ReconnectingView`（最近错误来自 FFI `error` 事件文本，不包含密码）；`connecting` 事件不弹出初次连接四步握手遮罩；重连成功 `connected` 后才恢复 `nativeSessionActive` 并更新诊断/Toast，旧平台纹理在 `closed` 时注销、新会话重新注册，不出现跨会话像素复用；应用退出/断开后无挂起定时器（测试覆盖）。
- **验证证据**：Windows `flutter analyze` 无问题、`flutter test` **40 项**通过（新增 2 项自动重连状态机/取消重试与 1 项原异常断开用例显式关闭自动重连，共 17 项 `native_session_test.dart`）；Debian `flutter build linux --debug` 成功、双 Xvfb 真实端到端验证宿主重启后重连成功（约 17 秒检测丢失 + 2 秒延迟后第 1 次重连成功，Toast `已重新连接 Linux 工作站 · SAS 462214`、新宿主日志第二个 `收到主控连接请求 session_id=26b0b3e1-…`）与 3 次失败退出（`自动重连失败：连接失败`）；详见 `docs/screenshots/desktop-reconnect/verification.txt`。
- **残余风险**：见 §6 L16（仅真实 FFI 会话重连；固定间隔/次数、无指数退避与 ICE restart；意外断开检测依赖 WebRTC/DataChannel 超时，本地杀宿主实测约 17 秒；`wss://` 信令真实部署联调、跨网络切换与 Windows 端实跑未做；重连期间内存保留密码仅在会话生命周期内，需在后续安全评审中持续复核）。

### 5.24 PC 主控端与 Linux 被控端剪贴板文本双向同步补充评审（2026-12-24）

- **FFI 边界**：`FfiSessionEvent` 新增 `clipboard` 字段仅用于 `kind="clipboard"` 事件；`send_clipboard(session_id, text)` 校验会话存在、控制 DataChannel 已打开与非空文本，统一经 `mz_core::stream::truncate_clipboard` 截断至 8000 UTF-16 码元；发送失败仅 warn 不输出文本；事件与日志不记录剪贴板内容；`init_app` 能力声明新增 `clipboard`；FRB 2.13.0 重新生成、无新增 crate/依赖。
- **主控端同步边界**：仅真实 FFI 会话期间轮询本地剪贴板（700ms）；连接建立时读取当前剪贴板仅作基线不发送，避免把连接前已有内容泄露到被控端；本地变化须与上次本地/远端文本不同且设置开启才发送；收到远端 `clipboard` 事件时仅在设置开启且与本地不同时写入本地剪贴板并更新追踪避免回声；关闭开关后不发送本地变化、忽略远端文本（仍轮询跟踪基线，重新开启仅同步后续变化）；断开/最终失败/退出/新连接停止定时器并清空追踪值；Dart 测试可注入剪贴板读写函数避免测试依赖平台通道。
- **Linux 被控端 X11 边界**：`X11Clipboard` 工作线程持有独立 X11 连接与隐藏窗口，仅作为 `CLIPBOARD` 选区所有者响应 `TARGETS`/`UTF8_STRING`/`TEXT`/`STRING`（其它目标拒绝），不请求任意目标；读取外部选区仅请求 `UTF8_STRING`，200ms 超时、忽略 `INCR`/非 8-bit，避免挂起；主控写入文本仅在内存持有并设为选区（会话结束 `Drop` 释放选区与销毁窗口）；启动失败仅 warn 禁用同步，不影响画面会话；日志仅记录字符数。
- **验证证据**：Windows `cargo test -p mz-ffi` **8 项**（新增本地 HostRuntime 剪贴板双向集成测试）、clippy 通过、FRB 重新生成、`flutter analyze` 无问题、`flutter test` **41 项**通过（新增 `native_bridge` 剪贴板转发/关闭拒绝/能力断言与剪贴板同步 widget 测试）；Debian `DISPLAY=:96 cargo test -p mz-linux --lib` **8 项**（含 xclip 真实读写 Xvfb CLIPBOARD 集成测试）、`cargo test -p mz-ffi` **8 项**、`flutter build linux --debug` 成功、双 Xvfb + xclip 真实端到端四场景（主控→被控、被控→主控、关闭开关忽略远端、重新开启恢复同步）；详见 `docs/screenshots/desktop-clipboard/verification.txt`。
- **残余风险**：见 §6 L16（仅纯文本 8000 上限；关闭同步后主控端仍轮询本地剪贴板以跟踪基线，但不上传/不写入；Linux 不支持 `INCR` 大文本与其他目标类型，Wayland/真实桌面剪贴板管理器未验证；Windows 应用 E2E 未重跑，仅 FFI 本地 HostRuntime 测试；所有剪贴板内容仅内存，需持续复核无日志/持久化泄露）。

### 5.25 PC 主控端文本输入面板补充评审（2026-12-24）

- **输入边界**：文本输入面板仅在本地 Flutter 弹窗内读取/暂存用户输入（支持系统输入法组合与粘贴），点击「发送文本」后由 `AppState.sendNativeText` 在内存中逐 Unicode 标量转换为既有 `sendInput` 键事件发送到远端当前焦点窗口，不新增 FFI API/协议字段/数据采集类型；文本与按键内容不写入日志或磁盘，发送后清空输入框；单次上限 `maxTextInputRunes = 4096`，超出截断并提示；`\r` 与其它控制字符忽略。
- **键位映射边界**：ASCII 按 US 布局发送，仅大写字母与需 Shift 的符号（`! " # $ % & ( ) * + : < > ? @ ^ _ { | } ~`）发送 `Shift_L + 未 Shift 键位` 组合并在键释放后释放 Shift，其余 ASCII 直接发送对应 keysym；`\n` → Return、`\t` → Tab；非 ASCII 发送 X11 Unicode keysym（`0x01000000 + 码点`），由被控端既有 Windows `SendInput KEYEVENTF_UNICODE` / Linux XTEST 空闲键位临时映射处理；不发送 Ctrl/Alt/Meta 组合键。
- **UI 边界**：弹窗说明明确本地输入法组合后整段发送、ASCII 布局假设、4096 上限与 Ctrl 组合键需使用实体键盘；空文本/未连接给出中文提示；快捷键说明同步更新，「尚未支持」不再误报剪贴板/文件传输未实现。
- **验证证据**：Windows `flutter analyze` 无问题、`flutter test` **42 项**通过（新增文本输入面板测试：空文本提示、`你好，World!\n` 的 24 个键事件序列含 Unicode keysym/Shift/Return、Toast/清空/关闭）；Debian `flutter build linux --debug` 成功、双 Xvfb + `xev` 真实端到端：ASCII `Hi!`+Return+`ok` 收到 `Shift_L/H/i/Shift_L/exclam/Return/o/k`（state 0x1 正确），剪贴板粘贴 `你好！中文` 收到空闲 keycode 248 的 Unicode keysym `0x1004f60/0x100597d/0x100ff01/0x1004e2d/0x1006587`，Toast 与实际字符数一致且输入框清空；详见 `docs/screenshots/desktop-text-input/verification.txt`。
- **残余风险**：见 §6 L16（输入法组合在主控端弹窗而非远端画面内联候选词上屏；ASCII 按 US 布局，非 US 键盘符号可能不同；Linux 具体应用/工具包对 Unicode keysym 文本解析兼容性未逐一验证；Windows 应用 E2E 未重跑；仅键事件发送、无文本剪贴板/富文本/组合键文本）。

### 5.26 文件传输进度、暂停/继续与取消（保留断点续传）补充评审（2026-12-24）

- **协议与接收端边界**：`ControlMessage` 新增 `FileCancel { id }`（`file_cancel`，发送方 → 接收方），仅携带文件 ID；接收端 `FileReceiver::handle_cancel` 仅在活动传输 ID 匹配时 `sync_all` 并清除活动状态，保留 `.mz-<hash>.part` 分片与磁盘长度、不写入失败结果，避免重放/伪造取消影响其它文件；Win/Linux 被控端仅将 `FileCancel` 交给当前会话的 `FileReceiver`，不新增数据采集或日志内容。
- **发送端控制与超时**：`FileTransferControl` 仅使用进程内原子标志（暂停/取消），不增加持久化或共享状态；`send_file_controlled` 在等待 `FileAccept` 时 `select!` 取消并发送 `FileCancel`（1 秒超时），分块循环每块前检查取消/暂停、暂停时 50ms 等待可被取消打断，发完检查取消后再发 `FileComplete`；暂停时间计入 120 秒总超时；进度回调只含字节/分块计数不含文件内容；`FileSendProgress` 仅在发送循环同步读取。
- **FFI 边界**：`FfiSessionEvent` 新增 `file_id`/`file_sent_bytes`/`file_total_bytes`/`file_chunks_sent`（仅 `kind="file_progress"`，不写日志）；会话级 `file_control` 互斥记录当前活动传输（拒绝并发发送），`send_file` 无论如何都清理活动记录；`cancel_file_transfer`/`pause_file_transfer` 校验会话存在且文件 ID 匹配，错误返回中文原因；进度事件按 120ms 节流（首块/末块必发），避免大文件事件风暴；取消错误文本保留「文件传输已取消」，无文件内容/路径泄露；FRB 2.13.0 重新生成、无新增依赖。
- **Flutter 互斥与界面**：会话工具栏文件面板显示进行中记录进度条/百分比/字节/分块与「暂停发送/继续发送」「取消发送」按钮；`AppState` 使用本地 `f-<微秒>` 文件 ID（满足 `validate_file_id`）跟踪活动传输，进度事件仅更新匹配的 `sending` 记录，取消错误标记 `cancelled` 并保留内存记录；同一时刻仅允许一个发送任务；断开/新会话/退出清空发送记录与暂停状态，不写入磁盘/日志。
- **验证证据**：Windows `cargo test -p mz-lan --lib` **24 项**（含取消保留分片续传与控制标志）、`file_transfer_flow` **2 项**、`cargo test -p mz-ffi` **9 项**（含真实本地 HostRuntime 逐块 3ms 延迟的暂停/继续/取消/断点续传集成测试）、`mz-win-core --lib` **40 项**、clippy 通过、`flutter analyze` 无问题、`flutter test` **43 项**通过（新增进度/暂停/取消 widget 测试）；Debian `mz-lan` **24 项**、`mz-ffi` **9 项**、`mz-linux --lib` **8 项**、`flutter build linux --debug` 成功、双 Xvfb 真实端到端（384MB 稀疏文件进度 1207 分块、暂停后 `.part` 79101952 字节 1.5 秒稳定、继续增长、取消保留 88145920 字节 `.part` 与 UI 已取消提示；24MB 文件完成 SHA-256 一致且重复发送显示 `断点续传 @ 24.0 MB` 幂等完成）；详见 `docs/screenshots/desktop-file-progress/verification.txt`。
- **残余风险**：见 §6 L11/L16（暂停时间计入 120 秒总超时；取消保留的 `.part` 不自动清理；文件发送期间会话循环仍独占控制通道 `poll()`；Debug 构建大文件吞吐约 2–3MB/s，UI 未等待 384MB 续传完成；Windows 应用 E2E 未重跑；图形文件选择器、被控端到主控端文件回传、Android 文件面板仍待后续）。

### 5.27 文件传输图形文件选择器补充评审（2026-12-24）

- **最小权限边界**：选择器仅实现 `pickFile({title}) -> String?`，由用户在系统原生对话框中主动选择单个文件；原生桥只返回所选路径字符串（或 `null`），不读取文件内容、不枚举目录内容、不记录文件名/路径日志、不写磁盘；文件读取与发送仍完全由既有 FFI `send_file` 在用户点击发送后执行。
- **通道与参数校验**：Dart `MethodChannelNativeFilePicker` 使用固定通道 `catclaw/file_dialog` 与固定方法 `pickFile`；原生侧忽略未知方法返回 `NotImplemented`；返回空/空白/非字符串时 Dart 归一化为 `null`；标题参数仅作为对话框标题文本，不参与路径或命令拼接。
- **平台实现**：Linux runner（`mz_file_dialog.c`）使用 GTK `gtk_file_chooser_dialog_new`/`gtk_dialog_run`，`transient_for` 绑定当前可见顶层窗口，仅在对话框确认后取 `gtk_file_chooser_get_filename` 结果并复制为 Flutter 字符串后 `g_free`；取消/关闭销毁对话框返回 `null`；Windows runner（`mz_file_dialog.cpp`）使用 `GetOpenFileNameW`（`OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER`）与 UTF-8↔UTF-16 转换，取消/错误返回 `null`；两端均不新增网络、权限或动态库加载行为。
- **Flutter 互斥与异常处理**：`AppState.pickLocalFile()` 捕获 `MissingPluginException`（Toast `当前平台不支持图形文件选择器，请手动输入路径`）与 `PlatformException`（Toast `打开文件选择器失败：...`），保持原输入路径不变；弹窗「选择文件」按钮与发送按钮互不影响，选择结果仅在非空时回填 `_pathController`；选择器仅在用户点击按钮时调用，不在连接/启动/定时任务中触发。
- **验证证据**：Windows `flutter analyze` 无问题、`flutter test` **44 项**通过（新增文件选择器 widget 测试：手动输入 → 取消保持原值 → 选择回填 → `MissingPluginException` 保持原值并 Toast → 回填路径发送成功）；Windows runner `mz_file_dialog.cpp` MSVC `cl /W4 /WX` 语法检查通过；Debian `flutter build linux --debug` 成功、双 Xvfb 真实端到端（点击「选择文件」弹出 GTK 文件对话框，`Ctrl+L` 输入 `/tmp/t442_picked.txt` 回车后路径回填，发送完成并显示 `49 B · 1 个分块 · SHA-256 1c2cbed9…`，接收端文件 SHA-256 与源一致）；详见 `docs/screenshots/desktop-file-picker/verification.txt`。
- **残余风险**：见 §6 L11/L16（Windows 对话框未执行 `flutter build windows` 实机验证；真实 E2E 未覆盖取消对话框与无 GTK/无显示环境；被控端到主控端文件回传、逐文件确认/磁盘空间检查与 Android 文件面板仍待后续）。

### 5.28 文件传输接收端磁盘空间预检补充评审（2026-12-24）

- **最小查询边界**：`mz_core::file::available_space` 仅只读查询目录所在文件系统可用字节数（Unix `statvfs`、Windows `GetDiskFreeSpaceExW`），不读取文件内容/枚举目录/写入或修改文件；查询失败只记 debug 日志并跳过预检（不阻断正常接收，后续写入失败由 `io_error` 兜底）；Windows 使用 `kernel32` 原生外部函数与 `#[link_name]`，无新增第三方 crate；Unix 新增 `libc = "0.2"` 直接依赖（已在依赖树与 `Cargo.lock` 中，许可兼容）。
- **拒绝协议与接收端状态**：在 `prepare_partial` 之后、打开/写入分片之前按 `size - offset` 计算待接收字节数并扣除 `min_free_bytes` 余量；空间不足时返回既有 `FileReject{reason:"insufficient_space"}`（不新增消息类型），不创建 `.part`/目标文件且不进入活动接收状态；日志仅含 `file_id`、`needed`、`available`、`min_free`，不含文件名与本地路径；已有断点分片按 offset 计入，不预扣同目录其它文件占用。
- **发送端错误与 UI**：`send_file_inner` 将 `insufficient_space` 映射为中文 `接收端磁盘空间不足（insufficient_space）`（其余原因保持原有错误格式），FFI `send_file` 原样返回 `发送文件失败: ...`，Flutter 失败记录与 Toast 仅展示该原因，不新增日志/磁盘写入；无 FFI/FRB 签名变更。
- **验证证据**：Windows `mz-core` **56 项**（新增 `available_space` 测试）、`mz-lan` **26 项**（新增空间不足拒绝与原因映射测试）、`file_transfer_flow` **2 项**、`mz-ffi` **10 项**（新增真实本地 `HostRuntime` + `FileReceiver::with_min_free_bytes(u64::MAX)` 拒绝集成测试）、clippy 通过、`flutter analyze` 无问题、`flutter test` **45 项**（新增磁盘空间不足失败记录测试）；Debian `mz-linux-host` 与 `flutter build linux --debug` 成功、双 Xvfb 真实端到端（4 MiB tmpfs 上 8 MiB 文件被拒且目录为空、host 日志 `WARN ... needed=8388608 available=4194304` 与 `file_reject`，46 字节文件正常完成且 SHA-256 一致）；详见 `docs/screenshots/desktop-file-space/verification.txt`。
- **残余风险**：见 §6 L11/L16（预检为 best-effort，检查后并发写入由 `io_error` 兜底；`min_free_bytes` 默认 0 且 host CLI 未暴露余量参数；Windows 应用 E2E 未重跑；逐文件确认、被控端到主控端文件回传、Android 文件面板仍待后续）。

### 5.29 Linux 被控端隐私屏补充评审（L9，2026-12-24）

- **设计边界**：默认关闭，需被控端显式 `--privacy-screen` 启用；`mz-linux::privacy::LinuxPrivacyScreen` 在当前 `$DISPLAY` 根窗口创建全屏 `override_redirect` 黑色覆盖窗口（`background_pixel` 为屏幕黑色像素、`StackMode::ABOVE`），不抓取/上传额外数据、不写文件、不修改协议或输入注入路径；日志仅记录开启（宽高）与关闭，不含窗口内容或输入。
- **画面一致性**：X11 根窗口 `XGetImage`/截屏包含该覆盖窗口，因此被控端本地显示器与主控端远端画面同时为黑色（主控端不会看到真实桌面，也无需像 Windows 那样依赖抓屏排除 API）；`LinuxHostOptions` 新增 `privacy_screen: bool`（默认 `false`，`Debug` 输出），`handle_session` 创建失败仅 warn 并降级为无隐私屏会话，不阻断连接。
- **生命周期与清理**：`LinuxPrivacyScreen::start()` 创建并置顶后 `sync()`；`Drop` 销毁覆盖窗口并 `sync()` 恢复桌面；会话正常结束、DataChannel 关闭、WebRTC 失败或异常返回均由作用域 `Drop` 关闭；本地指针隐藏为 best-effort（`cursor` 字体 1×1 空白 glyph cursor，字体缺失时仍黑屏但不隐藏指针）；不 grab 本地输入，本地键鼠仍可操作底层桌面。
- **验证证据**：`mz-linux` 新增 `privacy::tests::privacy_screen_blanks_capture_and_restores_when_display_available`（白色全屏测试窗口上：开启前截图非黑、生效期间全部像素 `[0,0,0]`、`Drop` 后恢复非黑），Debian `DISPLAY=:96 cargo test -p mz-linux --lib` **9 项**通过；`mz-linux-host` 与 `flutter build linux --debug` 成功；双 Xvfb 真实端到端（host `--privacy-screen`：会话前/中/后根窗口灰度均值 `0.306063` → `0` → `0.306063`，主控端远端画面全黑并保留 HUD 徽标，断开后日志 `隐私屏已关闭` 且桌面恢复）；详见 `docs/screenshots/linux-privacy-screen/verification.txt`。
- **残余风险**：见 §6 L9（仅 X11/Xorg，Wayland 随 LX-8；未 grab 本地输入；指针隐藏依赖字体；多屏幕仅覆盖当前默认屏幕；Windows 应用 E2E 未重跑）。

### 5.30 文件传输逐文件确认（被控端终端确认）补充评审（2026-12-24）

- **默认与开关**：终端形态被控端（Linux/Windows）新增 `file_confirm`（默认 `true`，`Debug` 输出），默认跟随连接人工确认开关：正常启动逐文件提示 `[y/N]`，`--auto-accept` 时默认关闭，显式 `--file-confirm` 可在 `--auto-accept` 下单独强制开启；Windows 服务/Agent 无终端界面，显式 `--file-confirm` 在服务管理参数/`--agent` 下直接拒绝（exit 1），安装服务仍强制 `--auto-accept` 且默认自动接收。
- **提示与终端注入防护**：`prompt_file_confirmation(name, size)` 仅在 `FileOffer` 通过 `validate_file_offer`（ID/文件名/哈希合法，拒绝控制字符/路径穿越/保留名）且当前无活动接收时调用，避免未校验的远端文件名直接输出到终端；提示文案含文件名、字节数、防诈骗提醒与 `[y/N]`；`parse_file_confirmation` 仅 `y`/`yes`（大小写不敏感）接受，空行/EOF/其他拒绝；拒绝记录 `用户拒绝接收远端文件`（不含路径/文件内容），回复既有 `FileReject{reason:"user_rejected"}`，不调用 `FileReceiver::on_control`、不创建 `.part`/目标文件。
- **发送端与 UI**：`describe_file_reject` 将 `user_rejected` 映射为 `接收端用户拒绝接收文件（user_rejected）`（其余原因格式不变），FFI `send_file` 与 Flutter 失败记录/Toast 仅展示该原因；无新增协议消息/FFI 签名/依赖；等待用户输入期间会话循环暂停（`spawn_blocking` 同步读取标准输入一行），并发 offer 仍由 `FileReceiver` 返回 `busy`（不重复提示）。
- **验证证据**：Windows `mz-lan` **27 项**（新增解析与原因映射测试）、`mz-win-core` **40 项**、`mz-ffi` **10 项**、clippy（`mz-lan`/`mz-ffi`/`mz-win-core`/`mz-host`）通过、`mz-host --help` 含 `--file-confirm`、`--install-service --auto-accept --file-confirm` 拒绝（exit 1）、Flutter **45 项**回归；Debian `mz-linux-host` 与 `flutter build linux --debug` 成功，双 Xvfb + Python `pty` 真实端到端（`t445_deny.txt` 回答 `n` → 终端拒绝、日志 `用户拒绝接收远端文件`、界面失败含中文原因、目录为空；`t445_allow.txt` 回答 `y` → 界面 `已完成 51 B · 1 个分块 · SHA-256 d91b01c1…`、接收端 SHA-256 一致）；详见 `docs/screenshots/desktop-file-confirm/verification.txt`。
- **残余风险**：见 §6 L11/L16（等待确认时画面/控制消息暂停；仅终端形态确认，GUI/Flutter 被控端弹窗与被控端到主控端文件回传、Android 文件面板待后续；Windows 应用 E2E 未重跑）。

## 6. 残余风险与后续计划

| ID | 等级 | 风险描述 | 当前缓解 | 后续动作 |
| --- | --- | --- | --- | --- |
| M1 | 中 | 明文 `ws://` 局域网 PoC 模式会明文传输一次性密码/SDP（媒体仍 DTLS 加密）；若在不可信网络使用可被窃听 | 仅隔离/受信网络使用；启动横幅与 README 明确警示；直连模式 `--direct` 提供 WSS + 证书指纹固定；默认不对外暴露端口（模式 A 走 Tunnel）；被控端默认人工确认 + SAS 配对 | T1.8/T3.12/T6 后续：让 TLS/ACME 成为默认信令与直连入口，评估关闭明文 `ws://` 或增加显式 `--insecure-lan` 开关；Android 随之下线 `usesCleartextTraffic=true` |
| M2 | 中 | 密码错误退避按连接计数，攻击者重连可获得新的 5 次尝试；信令消息大小未设置应用层上限（依赖 axum/tungstenite 默认） | 一次性密码仅 5 分钟 TTL（信令服务）、密码校验通过后仍需被控端人工确认与 SAS 配对；连接级限流 120 条/分钟；连接断开即清理会话；局域网模式需可达主机端口；建议不对公网端口映射直连模式 | 后续：引入按设备/IP 的跨连接失败计数与退避（需同步调整/确认不破坏 `lan_flow` 现有“新连接可立即恢复”用例与合法用户恢复体验）；为 WebSocketUpgrade 增加 `max_message_size`/`max_frame_size` 与连接数上限；在 Tunnel/反代层加连接限速与 WAF |
| M3 | 中 | 设备身份种子、配对记录、TOFU 指纹以明文文件/SharedPreferences 保存（仅 0600/应用私有目录/用户配置目录，无应用层加密）；同机恶意软件或已 root/越权用户可读取 | Unix 0600（PC 主控端 `direct-trust.json` 权限随系统 umask/用户配置目录）；Windows 用户目录 ACL；Android `allowBackup=false`；配对/TOFU 不含私钥/密码；种子不网络传输；PC TOFU 损坏/非法条目 fail-closed | 后续：Windows 接 DPAPI/Credential Manager、Android 接 Keystore 加密存储、Linux 提供 keyring 选项与 TOFU 文件 0600 加固；提供密钥轮换/迁移流程 |
| M4 | 中 | 少数场景默认关闭人工确认：`--auto-accept` 用于测试/受信环境；已配对设备重连跳过 SAS 弹层（仍验签、仍显示设备信息） | 启动横幅提示自动接受模式；已配对按公钥索引并经签名校验，公钥变化会触发验签失败/重新配对；「我的」可忘记设备 | 后续：正式 GUI 被控端仍需默认弹窗确认（T6.3 GUI 待 Flutter FFI）；`--auto-accept` 增加更醒目标识，避免打包为默认行为 |
| L1 | 低 | 被控端终端按设计打印一次性密码与配对 SAS；CLI `--password` 会出现在进程列表/命令历史（PoC） | 一次性密码仅在本地终端显示、服务端仅存哈希；日志不打印密码；`Debug` 脱敏 | 后续：支持从环境变量/交互输入读取密码，默认不把密码写入命令行；正式 GUI 以界面显示替代终端打印 |
| L2 | 低 | 依赖审计依赖联网更新 advisory-db；`multiple-versions="warn"` 仅告警；`CDLA-Permissive-2.0`（根证书数据）与 `IJG`（JPEG 编码）不在最初 MIT/Apache/BSD/ISC 简表内 | `deny.toml` 显式白名单 + 注释说明；`THIRD_PARTY_LICENSES.md` 登记 IJG 致谢与 CDLA 说明；CI 增加 `cargo-audit`；无 GPL/AGPL/SSPL | 后续：评估固定 advisory-db 镜像/离线模式；逐步收敛 `webrtc-rs` 传递依赖的多版本告警；新增依赖坚持 PR 核对清单 |
| L3 | 低 | 防诈骗提示无法完全阻止社会工程（用户仍可能被诱导信任/输入 y/泄露 SAS） | 首页横幅、设置卡片、被控端确认提示、启动提示、96110 提示；不提供静默运行/隐藏图标；SAS 与主控公钥标识可见；可随时拒绝 | 后续：T7.4 用户文档补充诈骗场景与自检清单；被控端 GUI 确认框增加醒目防诈骗文案与倒计时；发布页/安装包增加提示 |
| L4 | 低 | Android 仍允许明文流量（`usesCleartextTraffic=true`）以支持局域网 `ws://` | 仅用于局域网 PoC；`wss://` 直连走 TLS + 固定指纹；Android 仅主控端、不开放被控 | 随 M1 一起收敛：默认只允许 `wss://`，局域网明文模式改为显式调试选项 |
| L5 | 低 | 信令/TURN 仍可观察元数据（设备名、平台、IP、连接时间），开发用信令服务状态仅存内存 | 信令日志不记录密码/SDP/TURN 凭据；TURN 只转发密文；明确无账号/无遥测 | 后续：生产部署文档明确日志保留周期与最小化字段；支持自建信令/TURN |
| M5 | 中 | 本地凭证文件保护依赖 OS 账户隔离：DDNS 在 Linux 为 0600 文件回退（Windows 已 DPAPI 加密）；ACME 账户密钥/证书私钥在双平台均为 0600/用户目录文件（未接 DPAPI/Keystore/keyring）；同机越权或 root 用户可读取 Token/TSIG/账户私钥 | DDNS Windows 使用 DPAPI；所有密钥文件 Unix 0600；配置只存引用；`set-secret` 从 stdin 读；日志/错误/`Debug` 不含密钥；ACME 私钥仅签发时使用 | 后续：Linux 接系统 keyring（Secret Service/keyctl）、Windows ACME 账户密钥纳入 DPAPI、提供凭证轮换指引；评估 Windows 同时支持 Credential Manager |
| L6 | 低 | 启用 DDNS 时，公网 IP 与记录域名会暴露给 STUN 服务器（默认 `stun.cloudflare.com`）与所选 DNS 服务商（Cloudflare/DuckDNS/自建 RFC 2136）；必要时服务商可见更新请求来源 IP | 仅显式配置 `--ddns-config` 后启用；支持自建 RFC 2136 与自定义 `stun_ipv4/stun_ipv6`/关闭 IPv6；隐私说明已披露第三方通信；不发送设备身份/配对/内容数据 | 后续：文档推荐自建 STUN/DNS 选项；评估在配置中支持关闭公网探测/仅使用本地地址 |
| L7 | 低 | Cloudflare / DuckDNS 真实账号联调需要用户 Token 与域名，当前仅通过本地模拟 API 完成协议级验证 | 模拟测试覆盖 A+AAAA 更新、鉴权头/查询参数、变更才更新、失败/恢复与日志脱敏；代码路径与真实 API 一致 | 获得用户 Token/域名后执行 `mz-ddns once` 真实账号验证并更新 `docs/screenshots/ddns/verification.txt` |
| L8 | 低 | 真实 Let's Encrypt 签发/续期需要公网域名解析到本机且 80 端口入站；当前仅通过本地模拟 ACME CA 完成协议级验证；HTTP-01 期间需临时在 80 端口暴露随机 token/keyAuthorization（标准 ACME 机制，签发后立即移除） | 模拟测试覆盖 JWS 验签、HTTP-01 校验、CSR 签发、链验证、复用/续期/热重载；HTTP-01 响应器仅响应当前 token 且签发结束清理；真实 ACME 目录与 CA 通过 HTTPS + 系统信任库校验 | 获得域名/80 端口后执行 `mz-acme issue` / `mz-lan-host --acme-config` 真实 Let's Encrypt（或 staging）验证并更新 `docs/screenshots/acme/verification.txt`；评估支持 TLS-ALPN-01/DNS-01 |
| L9 | 低 | Windows 隐私屏依赖 `WDA_EXCLUDEFROMCAPTURE`（Windows 10 2004+）；旧系统/驱动失败时降级为 warn，主控端可能看到黑屏；当前无交互桌面环境未做真实显示器/WGC 抓屏画面人工对比；Linux 隐私屏已于 10.44 实现（X11 全屏 override-redirect 黑色覆盖窗口，本地与主控端同样看到黑色画面，仅覆盖当前 `$DISPLAY` 默认屏幕、未 grab 本地输入、指针隐藏 best-effort）；T3.4 起隐私屏覆盖所选显示器（默认主显示器），但每次仅遮盖当前捕获的单个显示器 | `--privacy-screen` 默认关闭且为被控端显式开关；失败 warn 不影响会话；`Drop` 确保窗口/线程清理并隐藏本地指针；单测验证窗口可见性、抓屏排除亲和性、指定矩形覆盖与销毁；`--monitor` 选择与捕获/隐私屏共用同一显示器矩形 | 在物理显示器或连接中的桌面会话人工验证本地黑屏与 WGC 画面正常；失败时提示用户关闭 `--privacy-screen`；评估多显示器同时遮罩与 Linux 多屏幕/Wayland 隐私屏（DPMS/遮罩/portal） |
| L10 | 低 | 当前 Windows 验证环境仅 1 台断开的 RDP 虚拟显示器（`WinDisc 2300x1080`），真实多显示器跨屏抓屏/输入与不同 DPI 缩放未做人工验证；`BitBlt` 在无交互桌面下失败导致 3 项截屏测试跳过/失败；显示器选择仅在启动时生效（会话中切换需重启） | 显示器解析/选择、DPI 百分比、虚拟桌面输入坐标（单屏/右副屏/负坐标副屏）与指定矩形隐私屏均有单测；越界编号启动前报错并列出可用显示器；WGC/GDI 捕获与隐私屏按所选显示器几何实现；WGC 失败回退 GDI 并记录显示器摘要 | 在物理双屏/高 DPI 桌面会话执行 `mz-host --list-monitors`、`--monitor 1/2` 与 `--privacy-screen` 人工验证并补充截图；会话中多屏切换由 T4.6 与协议扩展处理 |
| L11 | 低 | 文件传输在已授权会话内接收（终端形态被控端已支持默认开启的 `file_confirm` 逐文件 y/N 确认，`--auto-accept` 时默认关闭、`--file-confirm` 可强制，无 GUI 确认弹窗），允许向 `--file-dir` 目录写入安全文件名（不覆盖不同内容文件、单文件上限 4 GiB、串行单传输），多文件/大文件可能占用磁盘与带宽；无被控端到主控端文件回传、病毒扫描（PC 主控端图形文件选择器已于 10.42 接入、接收端磁盘空间预检已于 10.43 接入）；暂停时间计入 120 秒总超时、取消后接收端 `.part` 分片需后续成功传输或手动清理；Android 文件面板未接入；当前环境未能完成 Windows 被控端真实会话端到端文件传输（Linux 被控端已实测） | 被控端默认关闭，需显式 `--file-dir` 启用（Windows `mz-host`/Linux `mz-linux-host`）；输出目录 canonicalize + 文件名白名单/保留名拒绝 + 符号链接拒绝；冲突不覆盖、大小上限、SHA-256 校验、分块/序号校验、临时分片按哈希命名并原子重命名；`Debug`/日志脱敏文件名且不泄露本地路径；主控端发送记录/进度/暂停状态仅进程内存并在断开/新会话清空；单测覆盖路径穿越/冲突/超限/哈希/序号错误，真实 WebRTC DataChannel 端到端测试（Windows/Debian）覆盖 64KB 分块与跨会话续传，FFI 真实本地主机集成测试（Windows/Debian）与 Debian 双 Xvfb 真实文件面板端到端（设备码模式发送 100041 字节文件、SHA-256 一致）通过；进度/暂停/继续/取消（`FileCancel` 保留 `.part` 续传）经 `mz-lan`/`mz-ffi` 测试（Windows/Debian）与 Debian 双 Xvfb UI 端到端（进度 1207 分块暂停后 `.part` 稳定、取消保留分片、24MB 完成与幂等续传记录）验证；图形文件选择器经 Flutter 44 项测试（含取消保持原值/不可用提示）与 Debian 双 Xvfb 真实 GTK 对话框选择 `/tmp/t442_picked.txt` 回填并发送完成（接收 SHA-256 一致，10.42）验证；接收端磁盘空间预检（`mz-core::available_space`、`FileReceiveConfig::min_free_bytes`、`FileReject{reason:"insufficient_space"}` 中文提示）经 `mz-core` 56 项/`mz-lan` 26 项/`mz-ffi` 10 项/Flutter 45 项测试与 Debian 双 Xvfb 真实 4 MiB tmpfs 拒绝 8 MiB 文件（目录为空）并成功发送 46 字节文件验证（10.43）；逐文件确认（`parse_file_confirmation`/`prompt_file_confirmation`、`FileReject{reason:"user_rejected"}`、发送端中文提示、Windows 服务/Agent 禁止 `--file-confirm`）经 `mz-lan` 27 项/`mz-win-core` 40 项/`mz-ffi` 10 项与 Debian 双 Xvfb + PTY 真实端到端（拒绝目录为空、允许 51 字节文件 SHA-256 一致）验证（10.45） | 增加 GUI 被控端逐文件确认弹窗，并支持被控端到主控端文件回传；评估可选的扩展名/病毒扫描策略并按 `allow_file`/设置关闭文件能力；接入 Android 文件面板；在连接中的桌面会话验证 Windows 被控端真实会话文件传输并补充记录；评估暂停不计入总超时与取消后临时分片清理策略 |
| L12 | 低 | 当前 Windows 验证环境 RDP 断开且无默认音频输出端点（`GetDefaultAudioEndpoint` 返回 `0x80070490 找不到元素`），真实 WASAPI loopback 采集（系统播放 PCM 分块/静音补零/停止清理）、`mz-host --audio` 真实主控会话端到端与音画同步未验证；Android/Flutter Desktop/Linux 主控端音频播放与关闭音频 UI 尚未接入；Opus 未启用 in-band FEC/DTX 与动态码率自适应，弱网音频质量未压测；仅采集默认播放设备，无设备选择/音量控制/麦克风采集 | Windows 被控端默认关闭需显式 `--audio` 启用，且仅在 offer 含 `m=audio` 时采集发送，无音频端点仅 warn 不影响画面会话；PCM/Opus 仅在内存中处理不落盘、不采集麦克风；有界 64 块采集通道 + 独立采集线程 Drop 停止 join + COM 清理；`mz-core::audio` 8 项单测与 `mz-win-core::audio` 4 项单测（含格式解析与明确错误路径）；`mz-lan` 真实 WebRTC 音频轨端到端测试 2 项（音频单独与视频+音频，Windows/Debian 均通过）覆盖 Opus 编解码与 SRTP 传输；`--audio` 启动冒烟通过 | 在带物理/虚拟音频输出且连接中的桌面会话启动 `mz-host --audio` + 主控端播放端，验证系统声音采集、音画同步与停止清理并补充记录；Android/Flutter Desktop/Linux 接入音频轨接收/Opus 播放与音频开关；评估 in-band FEC/DTX/自适应码率、设备选择与音量控制 |
| L13 | 中 | Windows 服务化后，`LocalSystem` 可启动交互会话 Agent，但当前环境无已登录用户会话：`WTSQueryUserToken` + `winsta0\default` 的 `User` 路径未实测；未从主控端实际连接验证登录界面画面/输入；UAC consent 安全桌面与已登录用户锁屏桌面（WTS 仍返回用户令牌但输入桌面切为 Winlogon）未实现自动桌面切换/uiAccess 签名 Agent，锁屏/UAC 远程输入未闭环；服务停止用 `TerminateProcess` 非优雅关闭、未配置 SCM 失败自动重启、日志无轮转、卸载保留配置/日志；默认 `%LOCALAPPDATA%` 身份/配对/证书路径在用户 Agent 与 SYSTEM 登录界面 Agent 间可能不同；机器作用域 DPAPI 密文可被同机管理员解密 | 仅显式 `--install-service`（管理员、强制 `--auto-accept`）安装 LocalSystem 自动启动服务；配置仅存参数与 DPAPI 密文、拒绝控制/密码参数、`Debug` 脱敏、`icacls` 限制 SYSTEM/Administrators；密码经环境变量注入且 Agent 读取后移除；Agent 不接收密码命令行；会话选择排除 Session 0，仅在 `WTSActive`/活动控制台预登录会话启动，身份变化或会话结束即终止重建；失败按 2–30s 退避；服务停止终止全部 Agent 并关闭句柄；9 项单测 + 真实 SCM 安装/启动/Session 2 登录界面 SYSTEM 回退 Agent 启动/端口冲突退避恢复/干净卸载实测（Windows），`cargo deny`/`audit` 通过 | 在存在已登录用户会话与物理/虚拟安全桌面的机器上验证 `User` Agent、真实登录界面主控端画面/输入与锁屏/UAC 流程；评估 SYSTEM/签名 `uiAccess=true` 安全桌面 Helper 或桌面切换方案并补充威胁建模；配置 SCM failure actions、服务停止先发送可控退出信号再兜底终止、日志轮转与卸载清理选项；服务部署文档要求显式共享 `--identity`/`--pairing`/`--tls-cert-dir`；评估机器作用域 DPAPI 替代（服务专用密钥/凭据管理器） |
| L14 | 低 | PC Flutter 前端 T4.6/T4.7 为前端交互层：直连地址解析与只读 TLS 证书指纹探测已实现（真实系统 DNS/`SecureSocket`），确认信任后在动态库可用时经 T4.2–T4.4 Rust FFI 建立真实 WSS 固定指纹会话（无动态库/设备码模式仍为模拟），TOFU 信任记录已持久化到本机用户目录 `direct-trust.json`（见 5.18）；只读探测使用 `onBadCertificate` 读取证书供人工核对（正式会话由 Rust 严格固定指纹校验）；多显示器列表/切换与全屏为前端演示，OS 级窗口全屏与真实远端显示器枚举/切换待后续 | 直连地址严格校验、A/AAAA 分离与 link-local 过滤、纯 Dart SHA-256 已知向量测试；首次连接强制指纹人工确认、指纹变化默认拒绝且仅可清除信任记录；探测不发送密码/应用数据；解析数据仅内存，TOFU 仅保存主机键与叶证书指纹并写入用户目录文件（见 5.18）；`flutter analyze` 无问题、`flutter test` 14 项通过（后续阶段见 L16） | 动态库可用时的真实 WSS/TLS 固定指纹连接与配对已由 T4.2–T4.4 接入（见 5.16–5.18），TOFU 已持久化并更新隐私说明/安全评审；剩余：设备码模式真实会话、将前端显示器列表与全屏切换接到真实显示器枚举/窗口插件；端到端协议与 FFI 测试完成后复评 |
| L15 | 低 | （历史阶段项，已由 T4.3/T4.4/T4.7 与 L16 覆盖）T4.2 完成时 PC 前端 `AppState` 尚未接入 `NativeBridge`、H.264 未解码、runner 未自动打包；现已完成真实 FFI 会话/H.264 解码与平台纹理/键鼠输入/TOFU 持久化/Linux runner 自动构建，残余项见 L16；新增 26 个 FRB 传递依赖需随升级复评 | 仅内存传递密码且 `Debug` 脱敏、事件/日志不含密码；输入事件校验与会话关闭清理；动态库定位不搜索当前工作目录/相对路径；Rust 3 项单测含真实本地 HostRuntime 会话帧/输入/关闭（Windows/Debian），Dart 3 项含真实 DLL 加载冒烟，`flutter analyze` 无问题、`flutter test` 17 项通过，`cargo deny`/`audit` 401 依赖 0 漏洞；FRB 版本固定 2.13.0、生成文件不手改 | T4.3 将 `AppState` 接入真实 FFI 事件流，实现 H.264 解码与共享内存/平台纹理（替代逐帧字节拷贝）并接入 Flutter 纹理组件；T4.4 接入 Flutter 键鼠采集→`send_input`；为 Windows/Linux runner 增加 `mz_ffi` 自动构建/打包与签名校验；在 Dart 侧补真实会话端到端与帧率/时延/内存基准并复评 FRB 依赖升级 |
| L16 | 中 | T4.3 已完成阶段一（直连模式真实 FFI 会话 + JPEG 回退帧软件显示）、阶段二（OpenH264 软件解码 H.264 视频轨为 RGBA 帧 + Flutter `RawImage` 显示）与端到端验证（真实本地 HostRuntime H.264 视频轨 → FFI 解码 RGBA），T4.4 已完成鼠标/键盘采集→FFI 输入，T4.7 TOFU 信任记录已文件持久化（`direct-trust.json`，仅主机键与叶证书指纹），T4.3 阶段三已完成 FFI C ABI `mz_ffi_copy_latest_rgba` 与原生平台纹理（Linux `FlPixelBufferTexture` 真实端到端验证，Windows 软件像素缓冲纹理桥仅 `cl /W4 /WX` 语法检查；Linux runner 已自动构建/打包 `libmz_ffi.so`，Windows CMake 自动打包未实跑）；T4.5 已完成设备码模式真实 FFI 会话与信令服务器地址配置（仅内存、ws/wss 校验）并在 Linux 回环 `ws://` 真实网关验证；T4.8 已完成文件传输面板与 Linux 被控端 `--file-dir` 文件接收（Rust FFI `send_file`、发送记录仅内存、Linux 双 Xvfb 真实端到端）；T4.5/T5.6 已完成 PC 主控端真实会话意外断开自动重连（最多 3 次、重连界面、遵循 `autoReconnect`、手动断开取消、Linux 双 Xvfb 真实端到端，10.38）；T3.5/T4.4 已完成 PC 主控端与 Linux 被控端剪贴板文本双向同步（FFI `send_clipboard`/`clipboard` 事件、主控轮询基线/去回声/开关、Linux X11 `CLIPBOARD` 选区，Linux 双 Xvfb + xclip 真实端到端，10.39）与文本输入面板（本地输入法组合后逐字符发送 ASCII/Shift/Unicode keysym，Linux 双 Xvfb + xev 真实端到端，10.40）；T4.8/L11 已完成文件传输进度显示、暂停/继续与取消保留断点续传（`FileCancel`、`FileTransferControl`、FFI `file_progress`/`cancel_file_transfer`/`pause_file_transfer`，Linux 双 Xvfb 真实端到端，10.41）与图形文件选择器（`NativeFilePicker`/`catclaw/file_dialog` 通道、Linux runner GTK 文件对话框、Windows runner `GetOpenFileNameW` 对话框，Windows 44 项测试与 Linux 双 Xvfb 真实 GTK 选择并发送验证，10.42）；T4.8/L11 已完成接收端磁盘空间预检（`mz-core::available_space` Unix `statvfs`/Windows `GetDiskFreeSpaceExW`、`FileReceiveConfig::min_free_bytes`、`FileReject{reason:"insufficient_space"}` 与发送端中文错误，`mz-ffi` 真实会话拒绝集成测试、Windows 45 项 Flutter 测试与 Linux 双 Xvfb 小 tmpfs 真实拒绝/正常发送验证，10.43）；T4.8/L11 已完成被控端终端逐文件确认（`file_confirm` 默认跟随人工确认开关、`--file-confirm` 可强制，`prompt_file_confirmation` 校验后 y/N，拒绝 `user_rejected` 且不创建分片，发送端中文提示，Windows 服务/Agent 禁止 `--file-confirm`，`mz-lan` 27 项等回归与 Debian PTY 真实端到端拒绝/允许验证，10.45）；**仍未实现 Windows D3D11VA/GPU 共享纹理与 Linux DMA-BUF/GL 零拷贝纹理**，未做真实被控端长时 H.264 会话的帧率/时延/CPU/1080p+ 大分辨率基准；Windows 平台纹理运行验证缺失；未加载动态库时仍为模拟会话，`wss://` 信令真实部署联调与跨网络重连稳定性未做；T4.4 已支持 CapsLock/NumLock/小键盘/F13–F24 与单码点 Unicode（Windows SendInput Unicode/Linux 空闲键位临时映射）、相对指针模式与文本输入面板（本地输入法组合后整段发送），仍不支持远端画面内联输入法候选词上屏/多指手势；Ctrl+Alt+Del 无法捕获/注入（锁屏/UAC 见 L13），真实远端多显示器与 OS 级窗口全屏仍为前端演示；Linux runner 已自动构建/打包 `mz_ffi`，Windows runner 自动打包未实跑；Dart 侧真实会话端到端以 fake transport 测试（Linux 真实应用直连端到端与 Rust 会话/解码测试另行覆盖） | 真实 FFI 直连仅在动态库可用时启用，默认 `enableVideo=true`（H.264 优先、JPEG 回退），密码确认/取消/断开即清除并 `Debug` 脱敏；帧仅内存解码/显示不落盘；OpenH264 为 BSD-2 许可已登记，视频轨按 Annex-B 访问单元解码、RGBA 图像校验序号匹配并释放旧图；输入坐标钳位/按键校验/键盘映射限制未知键忽略，经加密 DataChannel 发送并在 Rust 再校验；关闭/异常断开清理订阅与帧并记录历史；`flutter analyze` 无问题、`flutter test` 45 项通过（含平台纹理/回退/通道单测、DirectTrustStore/TOFU 持久化、设备码模式真实 FFI/信令地址校验/设置页、T4.4 扩展键盘/Unicode/相对指针/快捷键弹窗/文本输入面板、T4.8 文件传输面板与进度/暂停/取消/图形文件选择器/磁盘空间不足失败提示、T4.5/T5.6 自动重连与 T3.5/T4.4 剪贴板同步测试），Rust `mz-ffi` 9 项（含真实本地主机文件发送/暂停取消续传与剪贴板双向交换）、`mz-lan` 24 项（含取消保留分片续传）、`mz-win-core input` 5 项、`mz-linux --lib` 8 项（含 Xvfb Unicode 注入与 xclip 剪贴板读写），`cargo deny`/`audit` 401 依赖 0 漏洞；TOFU 文件原子写入且损坏/非法条目 fail-closed；Linux 平台纹理、runner 自动打包、设备码模式（回环 `ws://` 自定义信令地址）、T4.4 扩展键位/相对指针与文本输入面板（xev 收到 Shift/ASCII/Return 与 Unicode keysym）、T4.8 文件传输面板（Linux 被控端 `--file-dir`）与进度/暂停/取消（双 Xvfb UI 端到端）、T4.5/T5.6 自动重连（宿主重启恢复会话/3 次失败退出）与 T3.5/T4.4 剪贴板文本双向同步（双 Xvfb + xclip 主控↔被控/关闭开关/重新开启）经真实端到端验证，Windows 纹理桥仅语法检查（见 5.19–5.26） | 实现 Windows D3D11VA/GPU 共享纹理与 Linux DMA-BUF/GL 零拷贝纹理（当前为软件像素缓冲平台纹理），并完成 Windows runner 实机验证与真实被控端 H.264 会话帧率/时延/CPU/内存与长时间基准；完成 `wss://` 信令服务器真实部署/证书联调与跨网络/弱网自动重连稳定性（信令地址持久化需同步复评隐私；PC 自动重连已于 10.38 完成，固定间隔/次数与 ICE restart 待增强）；完善远端画面内联输入法与多指手势（单码点 Unicode/扩展键位/相对指针/快捷键说明已于 10.36 完成；剪贴板文本双向同步已于 10.39 完成；本地输入法组合的文本输入面板已于 10.40 完成）；文件传输补齐图形文件选择器、逐文件确认与磁盘空间检查、被控端到主控端文件回传并接入 Android 文件面板（PC 桌面面板与 Linux 被控端接收已于 10.37 完成；进度/暂停/取消已于 10.41 完成）；接入真实显示器枚举/OS 全屏；为 runner 自动打包增加签名校验与 Windows 打包实跑；补弱网/长时间测试后复评 |

## 7. 合规与发布检查表

## 7. 合规与发布检查表

- [x] 无 GPL/AGPL/SSPL 依赖；`cargo deny check licenses advisories bans` 通过（`deny.toml`、`THIRD_PARTY_LICENSES.md` 已更新）。
- [x] `cargo audit` 通过（0 漏洞）；高危 RUSTSEC 依赖已升级/替换（hickory-resolver 0.26.4、移除 rustls-pemfile）。
- [x] 威胁建模与安全评审报告完成，未闭环高危项为 0。
- [x] 隐私说明发布（`docs/privacy.md`）。
- [x] 防诈骗提示上线（Android 首页/「我的」、Windows/Linux/局域网被控端启动与确认提示，截图与实测证据见 `docs/screenshots/device-identity/verification.txt` §八）。
- [x] 日志脱敏完成并覆盖成单测（敏感 payload/配置/控制消息/事件/未知消息/TURN 配置）。
- [x] Android `allowBackup=false`，身份种子/配对/TOFU 不出现在云备份。
- [x] T3.11 DDNS 补充评审：凭证 DPAPI/0600、日志与错误不含 Token、RFC 2136 TSIG 验签、STUN 事务随机化、变更才更新与退避；本地模拟端到端测试通过（真实 Cloudflare/DuckDNS 账号联调待 Token，见 L7）。
- [x] T1.8 ACME 补充评审：账户/证书私钥 0600 与 `Debug`/日志脱敏、JWS ES256/nonce 重试、HTTP-01 token 临时暴露与清理、证书链发送与 30s 热重载；本地模拟 CA 端到端测试通过（真实 Let's Encrypt 域名/80 端口联调待补，见 L8）。
- [x] T3.6 Windows 隐私屏补充评审：默认关闭、会话生命周期自动开关、`WDA_EXCLUDEFROMCAPTURE` 排除抓屏、隐藏本地指针、无额外数据采集；单测验证可见性/亲和性/销毁通过（真实显示器人工验证与 Linux 隐私屏见 L9）。
- [x] T3.9 文件传输补充评审：默认关闭需 `--file-dir` 显式启用、文件名/路径穿越/保留名/符号链接拒绝、冲突不覆盖、4 GiB 上限、SHA-256 与分块/序号校验、临时分片哈希命名与原子重命名、文件名日志脱敏；单元与真实 WebRTC DataChannel 端到端测试通过（无逐文件确认/病毒扫描与后续面板接入见 L11）。
- [x] T3.7 音频补充评审：默认关闭需 `--audio` 且 offer 含 `m=audio` 才采集发送、仅 WASAPI loopback 默认播放设备混音不采集麦克风、PCM/Opus 仅内存不落盘、有界采集通道与独立线程 Drop 停止/COM 清理、编解码输入校验、Opus 纯 Rust BSD-3-Clause 许可登记、`cargo deny`/`cargo audit` 375 依赖 0 漏洞；`mz-core::audio` 8 项 + `mz-win-core::audio` 4 项单测与 `mz-lan` 真实 WebRTC 音频轨 2 项集成测试通过（真实音频端点采集/主控播放端见 L12）。
- [x] T3.8 Windows 服务补充评审：仅管理员显式 `--install-service`（强制 `--auto-accept`）安装 LocalSystem 自动启动服务、配置仅存参数+DPAPI 机器作用域密文并 `icacls` 限权、拒绝控制/密码参数、`Debug` 脱敏、密码经环境变量注入且读取后清除、Agent 命令行不含密码、WTS 会话选择排除 Session 0、身份/会话变化重建、2–30s 退避、服务停止终止全部 Agent；9 项单测与真实 SCM 安装/启动/Session 2 登录界面回退 Agent/退避恢复/卸载实测通过（已登录用户路径、登录界面主控端与 UAC/锁屏安全桌面见 L13）。
- [x] T4.6/T4.7 PC 前端补充评审：直连地址严格校验（仅 `wss://`/默认 8443/`/ws`/方括号 IPv6/拒绝用户信息与查询参数）、A/AAAA 解析与 link-local 过滤、只读 TLS 证书探测 + 纯 Dart SHA-256、首次指纹人工确认、指纹变化拒绝与清除信任记录、解析结果仅内存、多显示器/全屏/适配为演示状态；`flutter analyze` 无问题、`flutter test` 14 项通过（后续真实 FFI/WSS 连接与 TOFU 文件持久化见 5.18 与 L16）。
- [x] T4.2 Rust FFI 边界补充评审：`FfiConnectRequest` 密码 `Debug` 脱敏、事件流/日志不含密码、输入校验与会话清理、动态库定位仅显式/环境变量/可执行文件同目录（不搜索 cwd/相对路径）、FRB 2.13.0 版本固定与生成文件管理、401 依赖 `cargo deny`/`audit` 通过；Rust 3 项（含真实本地 HostRuntime 会话帧/输入/关闭，Windows/Debian）与 Flutter 17 项（含真实 `mz_ffi.dll` 加载冒烟）通过；UI 接线/纹理/自动打包见 L15）。
- [x] T4.3 阶段一/T4.4 补充评审：直连模式真实 FFI 会话（密码确认/取消/断开即清除、`Debug` 脱敏、事件/历史不含密码）、JPEG 回退帧仅内存软件显示、H.264 原始码流不直接渲染、鼠标坐标钳位与按键/键鼠映射限制、输入经加密 DataChannel 发送并在 Rust 再校验、关闭/异常断开清理；`flutter analyze` 无问题、`flutter test` 20 项通过；H.264 解码/共享内存与平台纹理/IME/设备码真实会话/自动打包等见 L16）。
- [x] T4.3 阶段二 H.264 软件解码补充评审：`mz-ffi` OpenH264 源码解码（BSD-2 已登记、无新增 crate）Annex-B→RGBA 仅内存最新帧、PLI 首帧请求、`RawImage` 序号匹配解码并释放旧图、诊断 codec 按实际帧格式更新、`enableVideo=true` 优先视频轨/JPEG 回退；Rust 4 项（含编码→解码 RGBA，Windows/Debian）与 Flutter 21 项通过；共享内存/平台纹理/真实 H.264 端到端性能等见 L16）。
- [x] T4.3 端到端 / T4.7 TOFU 持久化补充评审：真实本地 HostRuntime H.264 视频轨往返（OpenH264 编码→WebRTC RTP/SRTP→FFI RTP 解包+OpenH264 解码 RGBA，`frame`/`read_latest_frame` 校验与关闭清理）；`FileDirectTrustStore` 仅保存主机键与叶证书 SHA-256（临时文件原子写入、损坏/非法条目 fail-closed、写入失败提示、`main()` 默认文件存储、清除信任同步删除）；Rust 5 项（Windows/Debian）与 Flutter 26 项通过，`cargo deny`/`audit` 401 依赖 0 漏洞；共享内存/平台纹理与性能基准等见 L16）。
- [x] T4.3 平台纹理 / runner 自动构建 / Linux 被控端直连补充评审：FFI C ABI `mz_ffi_copy_latest_rgba` 只读拷贝最新 RGBA 帧并校验指针/会话/缓冲区、不跨 FFI panic；原生 runner 仅从 `MZ_FFI_LIB_PATH`/可执行文件目录/`lib/` 加载动态库，纹理回调不落盘/不上传；Dart 注册/通知/注销与失败回退、关闭/竞态清理；Linux `FlPixelBufferTexture` 经 CMake 自动构建并打包 `libmz_ffi.so` 且双 Xvfb 真实直连端到端验证（`RGBA 纹理` 显示、H.264 视频轨、键鼠注入、断开清理、TOFU 指纹变化拒绝）；Windows 像素缓冲纹理桥与 `mz_ffi_build.cmake` 完成 `cl /W4 /WX` 语法检查但未实跑 Flutter Windows 构建；`cargo deny`/`audit` 401 依赖 0 漏洞；D3D11VA/GPU 共享纹理、零拷贝与性能基准等见 L16）。
- [x] T4.5 设备码模式真实 FFI 会话与信令服务器配置补充评审：`signalingUrl` 仅内存、仅 `ws://`/`wss://` 校验（拒绝用户名/查询/片段、补齐 `/ws`、IPv6 方括号），设置页实时编辑并提示不写入磁盘；动态库可用时设备码连接经真实 FFI（密码内存传递/Debug 脱敏/非法地址不发起连接），未加载动态库仍模拟；诊断信令主机与 codec 保持；Windows Flutter 33 项通过；Debian 回环 `ws://` 真实端到端（`RGBA 纹理 #87 · 1280×720`、H.264 视频轨、键鼠注入与断开清理）；`wss://` 信令真实联调/自动重连与 Windows 平台纹理实机等见 L16。
- [x] T4.4 输入完善补充评审：扩展键位（CapsLock/NumLock/锁键/小键盘/F13–F24）与单码点 Unicode keysym 映射；Windows `SendInput Unicode`（UTF-16 代理对、控制字符拒绝）与 Linux X11 空闲 keycode 内存临时映射（保留至下一次不同 keysym、Drop 恢复、无空闲时忽略）、xev/Xvfb 真实注入验证；相对指针会话级开关与位移累加钳位；快捷键弹窗明确 Ctrl+Alt+Del 不可捕获注入与未支持项；Windows 单测 5 项/clippy、Flutter 36 项与 Debian `mz-linux` 7 项通过；IME 组合输入/多指手势/Windows 真实按键注入待后续。
- [x] T4.8/L11 文件传输面板与 Linux 被控端接收补充评审：FFI `send_file` 仅读取会话已连接时用户指定路径文件、返回结果不含文件内容、能力声明 `file-transfer`、FRB 2.13.0 重新生成且无新增依赖；主控端路径输入与发送记录仅内存、断开/新会话清空、日志不打印路径与文件名；Linux 被控端 `--file-dir` 默认关闭、复用 `FileReceiver` 安全校验且未启用时回 `file_transfer_disabled`；Windows `cargo test -p mz-ffi` 7 项/clippy、Flutter 38 项与 Debian `mz-ffi` 7 项/`flutter build linux --debug` 通过；双 Xvfb 真实端到端发送 100041 字节文件 SHA-256 一致；图形选择器/进度取消/文件回传/Android 面板与 Windows 被控端 E2E 见 L11/L16）。
- [x] T4.5/T5.6 PC 主控端真实会话自动重连补充评审：`_lastConnectRequest` 仅在内存保存连接请求（密码 `Debug` 脱敏，断开/最终失败/退出/新连接清除并取消定时器）；最多 3 次固定 2 秒重试、无无限重试，重连期间不弹握手遮罩、平台纹理注销后由新会话重新注册、手动断开取消重连、`autoReconnect=false` 保持原行为；Windows `flutter analyze` 无问题、`flutter test` 40 项通过，Debian `flutter build linux --debug` 与双 Xvfb 真实端到端（宿主重启后第 1 次重连成功、3 次失败退出并提示）通过；`wss://` 信令真实联调/跨网络重连与 Windows 实跑见 L16。
- [x] T3.5/T4.4 剪贴板文本双向同步补充评审：`send_clipboard` 校验会话/通道/非空并统一截断 8000 UTF-16 码元；事件/日志不记录内容（仅字符数）；主控端连接基线不发送、700ms 轮询去回声、关闭开关后不发送且忽略远端、断开/退出停止定时器并清空追踪；Linux 被控端 X11 选区仅响应 4 类目标、读取 UTF8_STRING 带 200ms 超时并忽略 INCR、Drop 释放选区与销毁窗口、初始化失败仅 warn；Windows `mz-ffi` 8 项/clippy、Flutter 41 项与 Debian `mz-linux` 8 项/`mz-ffi` 8 项/双 Xvfb + xclip 四场景真实端到端通过；仅纯文本/INCR 与 Wayland 局限见 §5.24/L16。
- [x] T4.4 文本输入面板补充评审：文本仅在本地弹窗与内存中转换为既有 `sendInput` 键事件（不新增 FFI/协议/采集类型、不写日志/磁盘、发送后清空）；ASCII 按 US 布局且仅大写/需 Shift 符号使用 Shift_L 组合、`\n`/`\t` 映射 Return/Tab、非 ASCII 发送 Unicode keysym、控制字符忽略、4096 字符上限；`flutter analyze` 无问题、`flutter test` 42 项通过，Debian 双 Xvfb + xev 验证 ASCII/Shift/Return 与中文 Unicode keysym 到达焦点窗口；内联输入法与桌面应用兼容性限制见 §5.25/L16。
- [x] T4.8/L11 文件传输进度/暂停/取消补充评审：新增 `FileCancel` 协议消息与接收端保留 `.part` 分片取消语义；`FileTransferControl` 内存原子标志、`send_file_controlled` 暂停/取消/进度回调（120ms FFI 节流、首末必发）；FFI 活动传输互斥记录与 `cancel_file_transfer`/`pause_file_transfer` 会话/ID 校验、无内容日志、无新增依赖；Flutter 进度条/暂停继续/取消状态与 `f-<微秒>` 文件 ID；Windows `mz-lan` 24 项/`mz-ffi` 9 项/`mz-win-core` 40 项/clippy、Flutter 43 项与 Debian `mz-lan` 24 项/`mz-ffi` 9 项/`mz-linux` 8 项/双 Xvfb 真实端到端（暂停 `.part` 稳定、取消保留分片、24MB 完成哈希一致与幂等续传记录）通过；超时/清理/Windows E2E 限制见 §5.26/L11/L16。
- [x] T4.8/L11 图形文件选择器补充评审：`NativeFilePicker`/`MethodChannelNativeFilePicker` 仅经固定通道 `catclaw/file_dialog` 的 `pickFile` 返回用户所选路径字符串（空/空白归一化为 `null`），不读取文件内容/目录内容、不写日志或磁盘；Linux runner `GTK gtk_file_chooser_dialog` 绑定可见顶层窗口并在确认后复制路径释放，Windows runner `GetOpenFileNameW`（`OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER`）UTF-8/UTF-16 转换，取消/错误返回 `null`；`AppState.pickLocalFile()` 捕获 `MissingPluginException`/`PlatformException` 并 Toast 保留手动输入，弹窗仅在用户点击「选择文件」时调用且取消保持原值；无新增协议/Rust 代码/第三方依赖；Windows `flutter analyze` 无问题、`flutter test` 44 项通过、`mz_file_dialog.cpp` MSVC `/W4 /WX` 语法检查通过，Debian `flutter build linux --debug` 与双 Xvfb 真实 GTK 对话框选择 `/tmp/t442_picked.txt` 回填并发送完成（SHA-256 一致）通过；Windows 实机 E2E/取消对话框 E2E 与文件回传/Android 面板限制见 §5.27/L11/L16。
- [x] T4.8/L11 文件传输接收端磁盘空间预检补充评审：`mz_core::file::available_space` 只读查询目录可用空间（Unix `statvfs`/Windows `GetDiskFreeSpaceExW`，查询失败跳过不阻断），`FileReceiveConfig::min_free_bytes`（默认 0）与 `FileReceiver::handle_offer` 在写入分片前校验 `size - offset`，不足时回复既有 `FileReject{reason:"insufficient_space"}` 且不创建分片/不进入活动状态，日志仅 `file_id`/字节数不含文件名与路径；发送端映射为中文 `接收端磁盘空间不足（insufficient_space）`，无 FFI/FRB 变更；Windows `mz-core` 56 项/`mz-lan` 26 项/`mz-ffi` 10 项/clippy、Flutter 45 项与 Debian 双 Xvfb 真实 4 MiB tmpfs 拒绝 8 MiB 文件且目录为空、46 字节文件正常完成验证通过；best-effort 限制与后续见 §5.28/L11/L16。
- [x] L9 Linux 隐私屏补充评审：默认关闭需显式 `--privacy-screen`；`mz-linux::privacy::LinuxPrivacyScreen` 在当前 X11 根窗口创建全屏 override-redirect 黑色覆盖窗口（`StackMode::ABOVE`）并可选空白光标隐藏本地指针，不抓取/上传数据、不写文件、不改协议/FFI；`Drop` 销毁并 `sync()` 恢复，异常结束同样清理，创建失败仅 warn 降级；`mz-linux` 新增 X11 单元测试（白底测试窗口：开启前非黑、生效全黑、关闭恢复），Debian `mz-linux --lib` 9 项与双 Xvfb 真实端到端（根窗口灰度均值 0.306063 → 0 → 0.306063，主控端远端画面全黑且断开后恢复、日志 `隐私屏已关闭`）通过；X11-only/未 grab 输入/指针隐藏 best-effort/多屏限制见 §5.29/L9。
- [x] T4.8/L11 逐文件确认补充评审：终端被控端新增 `file_confirm`（默认 `true`，随连接确认开关，`--auto-accept` 默认关闭，`--file-confirm` 可强制；Windows 服务/Agent 显式 `--file-confirm` 直接拒绝）；`prompt_file_confirmation` 仅在 `validate_file_offer` 通过且无活动接收时提示 y/N（避免未校验远端文件名注入终端），拒绝回复 `FileReject{reason:"user_rejected"}` 且不调用 `FileReceiver`、不创建分片，日志仅 `用户拒绝接收远端文件`；发送端映射中文原因，无新增协议/FFI/依赖；Windows `mz-lan` 27 项/`mz-win-core` 40 项/`mz-ffi` 10 项/clippy/`mz-host` 帮助与服务模式拒绝、Flutter 45 项回归与 Debian 双 Xvfb + PTY 真实端到端（拒绝目录为空、允许 51 字节文件 SHA-256 一致）通过；等待确认暂停会话/GUI 弹窗/回传限制见 §5.30/L11/L16。
- [ ] 后续阶段（Beta 前）：M1–M5 加固项复评并更新本报告；音频主控播放端、Windows 服务锁屏/UAC 安全桌面与登录界面端到端、Windows 平台纹理实机验证/D3D11VA 共享纹理、`wss://` 信令真实联调、远端画面内联输入法与多指手势、文件传输出口完善（GUI 逐文件确认/回传/Android）与真实 H.264 性能完善等上线前补充威胁建模。
