# 隐私说明

> 版本：v0.1（2026-12-24）· 适用产品：猫爪远程（CatClawRemote）v0.1.0 · 配套文档：[安全评审报告](security-review.md)、[架构](architecture.md)、[协议](protocol.md)

## 1. 我们的原则

猫爪远程是 **MIT 开源、无账号体系、本地优先** 的远程桌面工具：

- **不采集业务数据、不做用户画像、不接入遥测/统计/广告/崩溃上报 SDK**。
- **不设置云端账号，不上传设备列表、连接历史或通讯录**。设备码仅用于当前会话寻址。
- **屏幕、输入、系统声音（可选）与剪贴板内容只在主控端与被控端之间端到端传输**（WebRTC DTLS-SRTP / DTLS DataChannel），不经过信令服务器，不落盘保存。
- **身份与配对信息仅保存在本机**；私钥种子永不上传。
- **隐私屏（可选，Windows T3.6/T3.4 与 Linux L9）**：被控端加 `--privacy-screen` 后，Windows 在远端会话期间于目标显示器（默认主显示器，可用 `--monitor` 指定所选显示器）显示全黑置顶窗口，并通过 `WDA_EXCLUDEFROMCAPTURE` 从抓屏/录屏排除，使本地旁观者看不到远端操作内容；Linux 在会话期间于当前 X11 屏幕创建全屏黑色覆盖窗口（可选空白光标隐藏本地指针），使本地显示器与主控端远端画面同时为黑色且不暴露真实桌面。两端均在会话结束或异常断开时自动关闭，不采集/保存任何额外数据、不写文件。
- 只有在你主动开启对应功能或使用对应网络能力时，才会产生必要的网络通信（见第 3、4 节）。

## 2. 本机保存的数据

| 数据 | 保存位置 | 内容 | 用途/保留 |
| --- | --- | --- | --- |
| 设备身份 | Windows `%LOCALAPPDATA%\CatClawRemote\identity\device-identity.key`；Linux `~/.config/catclaw-remote/identity/device-identity.key`（权限 0600）；Android 应用私有目录 `filesDir/device-identity.key` | Ed25519 私钥种子（32 字节，Base64）与由此派生的公钥 | 首次启动生成；用于身份认证、SDP 指纹签名与配对。**私钥不离开设备**，公钥仅在连接握手时发给信令服务/对端。保留至你删除身份文件、清除应用数据或卸载应用。 |
| 配对记录 | Rust：`%LOCALAPPDATA%\CatClawRemote\pairing\paired-devices.json` / `~/.config/catclaw-remote/pairing/paired-devices.json`（0600）；Android：`SharedPreferences` 文件 `device_pairings`（应用私有） | 对端公钥、名称、平台、首次/最近 SAS 确认码、首次配对时间、最近连接时间 | 用于识别已配对设备并跳过重复的 SAS 确认弹层（仍执行签名验签）。不含私钥或密码。可在「我的 → 已配对设备 → 忘记」或删除文件移除。 |
| 直连网关证书与信任记录 | 被控端 `direct-cert.pem` / `direct-key.pem`；Android `SharedPreferences` 文件 `direct_tls_tofu`；PC 主控端 `%LOCALAPPDATA%\CatClawRemote\direct-trust.json`（Windows）或 `~/.config/catclaw-remote/direct-trust.json`（Linux，`$XDG_CONFIG_HOME` 优先；macOS `~/Library/Application Support/CatClawRemote/direct-trust.json`） | 自签名 TLS 证书/私钥；Android 与 PC 主控端按 `host:port` 保存已信任的叶证书 SHA-256 指纹（PC 文件为 JSON `{"version":1,"hosts":{...}}`，不含密码/私钥） | 用于 `wss://` 直连的 TOFU 证书指纹固定校验。可在 Android 清除信任记录、PC 主控端在指纹变化弹窗点击「清除信任记录」或删除对应文件移除。 |
| 一次性密码 | 仅被控端进程内存与启动终端显示 | 6 位数字密码；信令网关仅保存 `SHA-256(device_id:password)` 哈希 | 用于授权连接；信令服务默认 5 分钟过期（局域网 PoC 模式 7 天，仅用于隔离测试网）；不写入磁盘或日志。 |
| DDNS 配置与状态（可选，T3.11） | 用户指定的 `ddns.json`；状态文件默认 `%LOCALAPPDATA%\CatClawRemote\ddns\state-<域名>.json`（Windows）或 `~/.config/catclaw-remote/ddns/state-<域名>.json`（Linux，0600） | 服务商类型、域名/Zone、TTL、检查间隔、最近成功更新的公网 IPv4/IPv6 与时间戳 | 用于“变化才更新”与重启后避免重复更新；**不含 Token/TSIG 密钥**。保留至删除对应文件；可随时停止被控端并删除状态文件。 |
| DDNS 凭证（可选，T3.11） | Windows `%LOCALAPPDATA%\CatClawRemote\ddns\secrets.json`（DPAPI 当前用户作用域加密）；Linux `~/.config/catclaw-remote/ddns/secrets.json`（0600 文件回退） | Cloudflare API Token / DuckDNS Token / RFC 2136 TSIG 共享密钥（Base64） | 仅用于向所选 DDNS 服务商认证并更新 A/AAAA 记录；可通过 `mz-ddns delete-secret --name <凭证名>` 或删除文件移除；不写入配置、日志或错误消息。 |
| ACME 账户与证书（可选，T1.8） | 证书目录（默认 `direct-tls`）下 `acme-account.json`（账户 ECDSA P-256 私钥 PEM 与账户 URL，Unix 0600）、`direct-cert.pem`（证书链）、`direct-key.pem`（TLS 私钥，Unix 0600） | ACME 账户密钥、域名证书与 TLS 私钥、可选的账户联系邮箱（保存在 `acme.json` 配置中） | 仅在 `--acme-config` 启用直连 ACME 时生成；用于自动签发/续期与直连 WSS TLS。删除证书目录文件或停用 ACME 后移除；密钥不写入日志或错误消息。 |
| 接收的文件与临时分片（可选，T3.9/T4.8） | 被控端 `--file-dir` 指定目录下的最终文件，以及未完成分片 `.mz-<sha256 前 32 位>.part`（Windows `mz-host` 与 Linux `mz-linux-host` 均需显式启用） | 主控端发送的文件内容（仅在会话经 DTLS 加密的 `file` DataChannel 接收）、未完成分片的已接收部分 | 仅当被控端显式指定 `--file-dir` 时接收；文件名经安全校验且不覆盖不同内容的已有文件；完成后校验 SHA-256 并原子重命名为最终文件名；未完成分片保留用于跨会话断点续传；主控取消（`file_cancel`）时同步并保留已收分片、清除活动传输，会话结束不自动删除。保留至用户删除该目录/文件；可在停止被控端后删除 `.mz-*.part` 清理未完成传输。 |
| 系统播放音频（可选，T3.7） | **仅进程内存与加密的 WebRTC 音频轨，不落盘** | Windows 被控端默认播放设备（`eRender/eConsole`）的 WASAPI loopback 系统混音 PCM（转换为 48 kHz 立体声并编码为 Opus 20ms 帧，默认 96 kbps） | 仅当被控端显式使用 `--audio` 且主控端 offer 含 `m=audio` 时采集并发送；经 WebRTC DTLS-SRTP 端到端传输，不经过信令服务器或 TURN 明文；不采集麦克风、不录制、不保存到磁盘；会话结束即释放。 |
| Windows 服务配置与日志（可选，T3.8） | `%ProgramData%\CatClawRemote\service.json`（安装时以 `icacls` 限制为 SYSTEM 与 Administrators 完全控制）；`%ProgramData%\CatClawRemote\logs\service.log`；Agent 日志 `%LOCALAPPDATA%\CatClawRemote\logs\agent.log`（SYSTEM 回退 Agent 写入 `C:\Windows\System32\config\systemprofile\AppData\Local\CatClawRemote\logs\agent.log`） | 服务配置：安装时捕获的普通 Agent 参数（含设备码、绑定地址、可选的共享身份/配对/配置文件路径）与 DPAPI 机器作用域加密的一次性密码密文（**不含明文密码**）；服务/Agent 日志：服务状态、监督器启动、会话 ID/PID/启动身份与桌面名、错误与退避、Agent 启动的设备码/信令地址/显示器摘要/捕获后端等诊断信息（不含密码、画面或输入内容） | 仅通过管理员 `mz-host --install-service` 生成并用于服务启动/Agent 拉起与故障排查；日志默认不轮转，保留至用户删除；`--uninstall-service` 停止并删除服务但保留配置与日志，需手动删除对应目录。 |
| 运行时日志 | 本机标准输出/错误（终端或调试器） | 连接状态、设备名称/平台、公钥标识、SAS、帧率/码率/RTT、DDNS 更新结果（公网地址/记录摘要）等诊断信息 | 仅本机可见，默认不上传。密码、凭证、剪贴板文本与输入事件详情已脱敏（见 [security-review.md §5.4](security-review.md)）；DDNS 错误消息去掉可能含 Token 的 URL。 |
| 会话画面/输入/剪贴板 | 仅进程内存与加密的 WebRTC 通道 | 屏幕图像/H.264 帧、鼠标键盘事件、纯文本剪贴板（可关闭，单条上限 8000 字）与剪贴板图片（JPEG ≤160KB，可关闭） | 仅用于当前远程会话；会话结束即释放；不录制、不缓存到磁盘、不上传第三方。 |
| PC 主控端剪贴板同步（T3.5/T4.4） | 仅进程内存与 WebRTC DTLS 加密的 `control` DataChannel；本机系统剪贴板（Flutter `Clipboard`） | 本地系统剪贴板纯文本（每 700ms 轮询变化；连接建立时仅读取当前内容作为基线、不主动发送）、被控端剪贴板纯文本事件（仅设置开启时写入本地剪贴板） | 仅在真实 FFI 会话期间同步；可在设置页或会话工具栏「剪贴板」关闭（关闭后不发送本地变化且忽略远端文本，仍轮询跟踪基线）；单条上限 8000 UTF-16 码元；内容不写入日志/磁盘；断开/退出停止轮询并清空追踪状态。 |
| Linux 被控端剪贴板同步（T3.5/T4.4） | 被控端 X11 `CLIPBOARD` 选区（隐藏窗口仅在会话内存持有主控文本） | 本机剪贴板变化文本（每 250ms 检测选区所有者并读取变化）与主控端剪贴板文本 | 仅在会话期间同步；不写入磁盘/日志（日志仅记录字符数）；会话结束释放选区所有权并销毁隐藏窗口；关闭主控端同步后主控端不发送也不写入远端文本。 |
| PC 端本机设置（P2） | `%APPDATA%\CatClawRemote\settings.json`（Linux/macOS 配置目录） | 画质/fps/解码/硬件加速/剪贴板/音频/自动重连/记住设备/音频音量；不含连接码或凭证 | 仅本机保存用于恢复偏好；损坏文件回退默认值 |
| PC 端会话历史（T4.5） | Flutter 进程内存 + `%APPDATA%\CatClawRemote\session_history.json`（Linux/macOS 配置目录） | 设备名称/地址/系统/时长/延迟/状态/记录时间，最多 20 条；不保存连接码 | 仅本机保存，用于历史列表；损坏文件安全回退空列表，不上传服务器；支持单条删除与确认后清空 |
| PC 端最近连接（T4.5） | `%APPDATA%\CatClawRemote\recent_connections.json`（Linux/macOS 配置目录） | 设备名称/地址/最后连接时间，最多 8 条；不保存连接码 | 仅本机保存用于快速回填地址；可单条删除或清空；损坏文件安全回退空列表 |
| Rust FFI 会话数据（T4.2–T4.4/T4.8） | 仅进程内存（Rust `mz-ffi` 会话注册表/最新帧缓冲区/事件流、OpenH264 解码器/帧缓冲、Flutter `NativeBridge`/`NativeRemoteView` 帧与输入状态、文件发送任务与发送记录；**不写入磁盘**） | 连接请求（信令地址、被控端设备码、一次性密码、TLS 证书指纹、可选身份/配对文件路径）、会话事件（SAS 码、配对状态、被控端屏幕尺寸、帧元数据、真实诊断统计、错误/关闭）、最新帧字节（JPEG 回退帧或 H.264 软件解码后的 RGBA 帧；兼容路径的原始 H.264 访问单元）、键鼠输入事件（归一化坐标/相对位移增量/按键/滚轮/keysym，含 Unicode keysym，以及文本输入面板文本在主控端内存中逐字符转换出的键事件）、文件发送数据（主控端用户输入的本地文件路径、文件名/大小/SHA-256/分块数/断点续传偏移与发送记录；文件内容仅在发送时读取并分块发送，不缓存副本到磁盘） | 仅用于当前 PC 主控真实会话（动态库可用且使用「域名/IP 直连」或配置了信令服务器地址的设备码模式时；未加载动态库仍为模拟界面；信令服务器地址仅内存、不写入磁盘），随会话关闭释放；设备码模式向用户配置的 `ws://`/`wss://` 信令服务器发送注册/连接请求与 SDP/ICE（明文 `ws://` 仅限本机/隔离受信网络，`wss://` 走 TLS 系统信任根校验）；密码仅在内存中经 FFI 传递（`Debug` 脱敏、不写入日志/事件流），直连时密码与 `tls_fingerprint` 用于真实 WSS 固定指纹连接；H.264 视频轨在 `mz-ffi` 内用本地 OpenH264 源码库软件解码为 RGBA；RGBA 帧优先由 Flutter 原生平台纹理回调经 C ABI `mz_ffi_copy_latest_rgba` 从 Rust 内存最新帧直接拷贝到 Flutter 像素缓冲（Linux `FlPixelBufferTexture`/Windows 像素缓冲纹理，避免逐帧经 Dart 堆拷贝与图片解码），不可用时回退本地软件解码/转 `ui.Image` 显示；帧数据不落盘；直连 TOFU 信任记录按第 2 节持久化到本机用户目录 `direct-trust.json`（仅主机键与叶证书 SHA-256 指纹）；身份/配对文件按既有配置仅在本机保存（不新增存储位置）；输入经加密控制 DataChannel 发送，不新增第三方数据流向；文件发送（T4.8）经 FFI `send_file` 读取主控端用户指定路径并仅在内存中计算 SHA-256、经加密 `file` DataChannel 分块发送到被控端 `--file-dir` 目录（不经过信令服务器明文，不在主控端落盘副本）；发送记录（路径/文件名/大小/SHA-256/分块数/状态/已发送字节/暂停状态）与进度事件（文件 ID/已发送/总字节/分块数）仅在 Flutter 进程内存展示，暂停/取消控制仅通过 FFI 内存原子标志与 `file_cancel` 控制消息生效，不写入日志；断开/新会话/退出清空；会话意外断开自动重连（T4.5/T5.6）在会话生命周期内于内存保留最近一次连接请求（含信令地址、设备码、一次性密码、TLS 指纹/身份配对路径，`Debug` 脱敏、不写入磁盘/日志）用于最多 3 次重连，主动断开/最终失败/应用退出/新连接时清除；Linux 被控端对 Unicode/未映射键位仅在 X 服务器内存临时映射空闲 keycode，并在下一次不同键位或断开时恢复，不写入磁盘。 |

> Android 清单设置 `android:allowBackup="false"`，设备身份、配对记录与 TOFU 指纹不会进入系统云备份。

## 3. 网络通信与第三方服务

| 场景 | 通信对象 | 传输内容 | 说明 |
| --- | --- | --- | --- |
| 局域网直连 PoC（`ws://`，默认仅隔离测试网） | 被控端内置信令网关 | 设备码、公钥、一次性密码（明文 `ws://`，请仅在受信网络使用）、SDP/ICE 信令 | 媒体与控制仍走 WebRTC DTLS 端到端加密；真实网络请使用 `--direct`（WSS + 证书指纹固定） |
| 直连 WSS（`--direct`） | 被控端直连网关（自签证书） | 同上，经 TLS 加密 | 客户端固定证书 SHA-256 指纹；证书或指纹变化会被拒绝 |
| 模式 A：Cloudflare Tunnel / 自建信令 | 你配置的 `wss://` 信令服务（如 `mz-signaling` 经 Cloudflare Tunnel 暴露） | `hello`、设备注册哈希、连接请求（含一次性密码明文于 TLS 内）、SDP/ICE、TURN 短期凭证 | 信令服务不参与媒体传输；内置 `mz-signaling` 仅在内存保存连接/设备/会话状态，不写数据库。Cloudflare 仅作为隧道/可选中继基础设施，遵循其自身隐私政策 |
| 媒体传输 | 对端设备（P2P 优先）；打洞失败时经你配置的 TURN 服务器（Cloudflare Realtime TURN 或自建 coturn） | DTLS-SRTP 加密的音视频与 DataChannel 密文 | 信令只交换 SDP/ICE；TURN 只中继密文，无法读取画面/输入/剪贴板 |
| 域名解析 | 系统 DNS；Rust 主控端可选 DoH（Cloudflare / Google，需显式配置） | 你输入的直连域名查询（A/AAAA） | 默认使用系统解析器；启用 DoH 时会向所选 DoH 提供方发起解析请求 |
| Android 直连域名解析 | 系统 DNS（OkHttp `Dns`，可替换） | 直连域名 A/AAAA | 不采集解析结果用于其他用途 |
| PC 前端直连域名解析与证书探测（T4.7） | 系统 DNS（`InternetAddress.lookup`）与被控端直连 WSS 端口（只读 TLS 握手） | 直连域名的 A/AAAA 解析结果、对端叶证书（仅用于本地计算 SHA-256 指纹） | 仅在 PC 前端选择「域名/IP 直连」并点击连接时发起；探测阶段不发送密码或应用数据；TOFU 信任记录写入本机用户目录 `direct-trust.json`（仅主机键与叶证书指纹，不含密码/私钥）；动态库可用时真实会话经 T4.2 Rust FFI 的 WSS 固定指纹连接 |
| DDNS 公网地址探测（可选，T3.11） | 默认 STUN 服务器 `stun.cloudflare.com:3478`（可通过配置替换/关闭 IPv6） | 你的公网 IPv4/IPv6 地址（STUN Binding 请求，不携带域名或凭证） | 用于检测公网地址变化；STUN 服务器会看到你的公网 IP 与 UDP 源端口；不使用 DDNS 时不会发起探测 |
| DDNS 记录更新（可选，T3.11） | 你配置的服务商：Cloudflare DNS API（`api.cloudflare.com`）、DuckDNS（`www.duckdns.org`）或自建 RFC 2136 DNS 服务器（UDP + TSIG） | 记录域名、新的公网 IPv4/IPv6、TTL；认证 Token/TSIG 密钥（TLS 或 TSIG 保护） | 仅在被控端启用 `--ddns-config` 且检测到地址变化时发起；Cloudflare/DuckDNS 为第三方服务，遵循其隐私政策；凭证不会写入配置/日志 |
| ACME 证书签发/续期（可选，T1.8） | 你配置的 ACME 目录（默认 Let's Encrypt `acme-v02.api.letsencrypt.org`）；HTTP-01 质询由 ACME CA 访问你域名 80 端口 | 域名、账户公钥/JWK thumbprint、可选联系邮箱、CSR/证书；HTTP-01 期间临时在 80 端口暴露随机 token 与 keyAuthorization（签发完成后立即移除） | 仅在 `--acme-config` 启用且需要签发/续期时发起；Let's Encrypt 为第三方 CA，遵循其隐私政策；账户密钥/证书私钥仅保存本机 |
| 文件传输（可选，T3.9/T4.8） | 主控端与被控端之间经 WebRTC DTLS 加密的 `control` / `file` DataChannel（PC 主控端文件传输面板经 Rust FFI `send_file`/`cancel_file_transfer`/`pause_file_transfer` 发送与控制，图形文件选择器经本机 GTK/Windows 原生文件对话框仅返回用户所选路径，Linux/Windows 被控端 `--file-dir` 接收） | 文件 offer（文件名、大小、SHA-256）、64KB 二进制分块、进度事件（文件 ID/已发送/总字节/分块数）、暂停/取消控制与 `file_cancel`、校验结果；不经过信令服务器或 TURN 明文 | 仅当被控端使用 `--file-dir` 启用接收且主控端发起传输时进行；终端形态被控端默认在每次接收前于本机终端显示文件名/大小并等待 y/N 确认（`--auto-accept` 时默认关闭、`--file-confirm` 可强制，拒绝后不落盘、终端提示不写入日志）；文件内容仅在两端之间端到端传输，接收文件保存在被控端指定目录；图形文件选择器仅在用户主动点击「选择文件」时打开本机系统对话框，只返回所选路径字符串，不读取文件内容或目录列表、不写日志与磁盘；主控端发送记录与暂停状态仅进程内存（断开/新会话清空）；取消时接收端保留 `.mz-*.part` 分片用于断点续传；接收端在接收前仅本机只读查询接收目录所在文件系统可用空间（不足时拒绝并提示，不读取文件内容、不上传空间信息）；日志与 `Debug` 不记录文件名与本地路径（脱敏为 `<redacted>`） |
| 剪贴板文本同步（可选，T3.5/T4.4） | 主控端与被控端之间经 WebRTC DTLS 加密的 `control` DataChannel；两端本机系统剪贴板（PC 主控端经 Flutter `Clipboard` 轮询/写入，Linux 被控端为 X11 `CLIPBOARD` 选区） | 纯文本（单条上限 8000 UTF-16 码元，超长截断）；主控端每 700ms 轮询本地变化、连接前已有内容仅作基线不发送；被控端每 250ms 检测本机选区变化 | 仅真实会话期间同步，可在设置页或会话工具栏关闭（关闭后不发送本地变化并忽略远端文本）；不经过信令服务器或 TURN 明文、不写入磁盘与日志（日志仅字符数）；会话结束停止轮询并清除追踪值 |
| 剪贴板图片同步（可选，P2） | Windows 被控端内存中的 `CF_DIB` 与 Android 缓存目录 `cacheDir/clipboard/`（仅用于生成 FileProvider URI 写入图片剪贴板）；图片经 DTLS 加密的 `control` DataChannel 传输 | 剪贴板图片 JPEG（原始 ≤160KB，最长边 1280）；不记录像素内容或 base64 到日志 | 仅在会话期间同步；PC 端不落盘；Android 缓存文件在下次同步时删除旧文件，会话/应用退出后由系统缓存清理；图片不经过信令服务器或 TURN 明文 |
| 远程终端（P4） | Windows ConPTY/PowerShell 子进程内存；`terminal` DataChannel；Flutter Desktop/Android 终端面板内存 | 终端输入字节、终端输出纯文本（已过滤 ANSI 控制序列）；命令与输出可能包含敏感信息 | 仅在允许终端（未被 `--no-terminal` 禁用）且用户主动打开终端后的会话期间存在；不写入磁盘或日志；关闭终端/断开会话释放；Flutter 面板输出仅内存保存并在断开时清空 |
| 系统音频传输（可选，T3.7） | 主控端与被控端之间经 WebRTC DTLS-SRTP 加密的 `audio/opus` 音频轨 | 被控端默认播放设备的系统混音（Opus 48 kHz 立体声 20ms 帧）；不经过信令服务器或 TURN 明文 | 仅当被控端使用 `--audio` 且主控端 offer 含 `m=audio` 时发送；不采集麦克风，不录制/落盘；Android/Flutter Desktop/Linux 主控端音频播放与开关 UI 待后续接入 |

我们不接入任何第三方分析、广告、推送或崩溃收集服务。

## 4. 权限与设备能力

Android 主控端仅声明以下权限，均用于对应功能：

| 权限 | 用途 |
| --- | --- |
| `INTERNET` | 连接信令网关与 WebRTC 媒体 |
| `ACCESS_NETWORK_STATE` | 监听网络变化以触发断线重连 |
| `ACCESS_WIFI_STATE` | 局域网发现与被控端直连 |
| `VIBRATE` | 手势（长按进入拖拽）触觉反馈 |

Android 端不需要位置、通讯录、相机、麦克风或存储权限；剪贴板同步可在「我的」中关闭，仅在会话期间启用时访问剪贴板文本与图片（文本单条最多 8000 字；图片压缩为 JPEG 后缓存在应用缓存目录用于系统剪贴板 URI，不做长期保存）。Windows 被控端只在会话中捕获屏幕、接收键鼠输入与访问剪贴板；文件接收需显式使用 `--file-dir` 启用（见 §2/§3）；系统声音采集需显式使用 `--audio` 启用（WASAPI loopback 仅采集默认播放设备的系统混音，不访问麦克风，不落盘），主控端播放与关闭音频的 UI 待后续接入（上线前会更新本说明）。Windows 服务模式需管理员显式执行 `--install-service` 并明确 `--auto-accept`：服务以 LocalSystem 运行，仅按活动登录会话或登录界面启动交互 Agent 进程，不额外采集或上传数据；服务配置与日志位置见 §2。PC 桌面主控端的图形文件选择器使用系统原生文件对话框（Linux GTK / Windows `GetOpenFileNameW`），仅在选择文件时读取用户所选路径，不扫描本地目录或上传文件列表；Android 文件面板与被控端到主控端文件回传、音频播放端待后续版本。

## 5. 防诈骗提示

- Android 首页常驻「防诈骗提示」横幅，「我的」页提供三条要点卡片：公检法/客服/银行/刷单或投资平台不会要求开启远程控制或共享屏幕；凡要求转账、提供短信验证码、下载不明 App 或保持通话的，请立即挂断并拨打 **96110**；仅在本人知情同意时信任设备，SAS 确认码不一致时切勿信任。
- Windows/Linux/局域网被控端启动时打印防诈骗提示；终端确认提示主控名称、平台、公钥标识、一次性密码校验状态，并要求输入 `y` 才接受（`--auto-accept` 仅用于测试/受信环境，启动时会明确提示）。
- 应用不提供静默安装、隐藏运行或自动接受连接的默认行为。
- 详见 [security-review.md](security-review.md) §4 E3 与 `docs/screenshots/android-windows/android-antifraud-banner.png`、`android-antifraud-settings.png`。

## 6. 你的数据权利与删除方式

- **查看/删除配对设备**：Android「我的 → 已配对设备 → 忘记」；Rust 删除 `paired-devices.json` 或使用 `--pairing` 指定其他文件。
- **删除设备身份**：退出应用后删除对应身份文件（见第 2 节路径）；下次启动会生成新身份，旧配对/TOFU 记录随之失效，请在两端重新配对。
- **清除 Android 本机数据**：系统设置中「清除存储/数据」或卸载应用，会删除身份、配对、TOFU 与日志缓存；也可在应用内忘记已配对设备、清除直连证书信任记录。
- **清除 PC 主控端直连信任记录**：在证书指纹变化弹窗点击「清除信任记录」，或删除 Windows `%LOCALAPPDATA%\CatClawRemote\direct-trust.json` / Linux `~/.config/catclaw-remote/direct-trust.json`（`$XDG_CONFIG_HOME` 优先）；该文件仅含 `host:port` 与已信任叶证书 SHA-256 指纹，不含密码、私钥或会话数据。
- **DDNS 凭证与状态**：`mz-ddns delete-secret --name <凭证名>`（或删除默认/指定的 `secrets.json`）移除凭证；停止被控端后删除 `state-<域名>.json` 可清除最近更新记录与公网地址历史。
- **ACME 账户与证书**：停止使用 ACME 后删除证书目录中的 `acme-account.json`、`direct-cert.pem`、`direct-key.pem`（或删除整个证书目录）即可移除账户密钥与证书；更新 `acme.json` 可移除联系邮箱；CA 侧账户记录需通过 CA 账户管理自行处理。
- **接收的文件与临时分片**：停止被控端后删除 `--file-dir` 指定目录中的接收文件与 `.mz-*.part` 临时分片（或删除整个目录）即可移除；未完成传输的分片会在下次相同内容传输时用于断点续传。
- **系统播放音频**：仅在 `--audio` 会话期间以 PCM/Opus 形式存在于进程内存并经加密 WebRTC 音频轨传输，不写入磁盘；停止被控端或结束会话即释放，无需额外删除。
- **Windows 服务配置与日志**：执行 `mz-host --uninstall-service` 停止并删除服务后，手动删除 `%ProgramData%\CatClawRemote\service.json`、`%ProgramData%\CatClawRemote\logs\` 与各用户 `%LOCALAPPDATA%\CatClawRemote\logs\`（SYSTEM 回退 Agent 位于 `C:\Windows\System32\config\systemprofile\AppData\Local\CatClawRemote\logs\`）即可移除服务配置（含 DPAPI 密文）与诊断日志；服务配置也可通过重新执行 `--install-service` 覆盖更新。
- **日志**：仅存在于你运行程序的终端/调试输出中，关闭终端或清除日志即可；本产品不向服务器上传日志。
- **信令服务端数据**：内置 `mz-signaling` 当前仅在内存保存设备注册与会话状态，进程退出即清空；不保存账号、密码明文、屏幕内容或聊天/剪贴板。若你使用自建/第三方信令或 TURN，请参考其运维与隐私说明。

## 7. 儿童与敏感场景

本产品面向个人与办公远程访问，不面向儿童；请勿用于未经授权的设备访问或任何违法用途。若你怀疑遇到诈骗，请立即断开连接、停止转账并拨打 96110 或报警。

## 8. 变更与联系

- 本说明随功能迭代更新（例如后续音频播放端上线时，会在本文件补充新增的数据处理与存储位置；DDNS 更新器已于 T3.11、ACME 证书已于 T1.8、PC 端连接诊断与会话历史（T4.5，当前仅内存模拟）、文件传输（T3.9，Windows 被控端 `--file-dir` 接收与临时分片）、系统音频（T3.7，Windows 被控端 `--audio` WASAPI loopback 采集与 Opus 音频轨传输，不落盘）、Windows 服务配置与日志（T3.8，`--install-service` 生成的 DPAPI 加密配置与诊断日志）、PC 前端直连域名解析/证书探测与多显示器演示状态（T4.6，仅进程内存；T4.7 TOFU 信任记录已改为本机用户目录 `direct-trust.json` 持久化，仅含主机键与叶证书指纹）、Rust FFI 会话数据与直连真实会话/JPEG 回退帧/H.264 软件解码 RGBA 帧/键鼠输入（T4.2–T4.4，连接请求/事件/最新帧/输入/解码缓冲仅进程内存，不落盘）、平台纹理原生帧拷贝（T4.3 阶段三，RGBA 由原生纹理回调从 Rust 内存拉取到 Flutter 像素缓冲，不落盘）、设备码模式真实 FFI 会话与信令服务器地址配置（T4.5，地址仅内存、不写入磁盘，连接请求按协议发往用户配置的信令服务器）、T4.4 扩展键位/Unicode 输入（Windows SendInput Unicode、Linux X11 空闲键位临时映射仅在内存）、相对指针与快捷键说明已纳入本说明；T4.8/L11 文件传输面板（PC 主控端路径输入、Rust FFI `send_file`、发送记录仅内存与 Linux 被控端 `--file-dir` 文件接收）已纳入本说明；PC 主控端真实会话意外断开自动重连（T4.5/T5.6，最近连接请求仅在内存保留并在断开/失败/退出清除、最多 3 次重连）已纳入本说明；PC 主控端与 Linux 被控端剪贴板文本双向同步（T3.5/T4.4，仅会话内存与加密通道、连接基线不发送、可关闭、不落盘与日志）已纳入本说明；T4.4 文本输入面板（本地输入法组合后在主控端内存逐字符转换为键事件发送，不落盘、不写日志，单次最多 4096 字符）已纳入本说明；T4.8/L11 文件传输进度、暂停/继续与取消（进度事件与发送记录仅内存、`file_cancel` 取消后接收端保留 `.part` 分片用于续传、不新增日志内容）已纳入本说明；T4.8/L11 文件传输图形文件选择器（仅在用户点击「选择文件」时打开本机 GTK/Windows 原生文件对话框并返回所选路径字符串，不读取文件内容/目录内容、不写日志与磁盘）与接收端磁盘空间预检（仅本机只读查询接收目录可用空间，不足时返回 `insufficient_space` 拒绝并提示，不上传空间信息、不写日志文件名/路径）已纳入本说明；Linux 被控端隐私屏（L9，`--privacy-screen` 会话期间显示 X11 全屏黑色覆盖窗口，可选空白光标隐藏本地指针，不采集/保存额外数据）已纳入本说明；T4.8/L11 文件传输逐文件确认（终端被控端 `file_confirm` 默认随人工确认开启，在本地终端显示远端文件名与大小等待 y/N，拒绝后不创建分片/目标文件、不写日志）已纳入本说明）。
- 安全问题请通过项目仓库维护者私下联系，避免在公开 Issue 中披露可利用细节；依赖许可与安全审计结果见 [security-review.md](security-review.md) 与 [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md)。
