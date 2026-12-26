# 猫爪远程 · 协议草案 v0.1

> 状态：草案，P0 阶段冻结 v0.1；传输：信令 WebSocket（JSON，UTF-8）；媒体：WebRTC（SRTP/SCTP）。
> 地址：`wss://signal.<domain>/ws`（经 Cloudflare Tunnel 暴露到本地 Rust 信令服务）。

## 1. 信封格式

所有信令消息统一信封：

```json
{
  "v": "0.1",
  "type": "connect_request",
  "id": "msg-uuid",
  "ts": 1798000000000,
  "payload": {}
}
```

- `v`：协议版本，当前 `0.1`；不兼容变更时递增。
- `type`：消息类型，见下表。
- `id`：发送方生成的 UUID，用于请求/响应关联。
- `ts`：Unix 毫秒时间戳。
- `payload`：各消息独立定义。

## 2. 信令消息

### 2.1 连接与注册

| type | 方向 | payload | 说明 |
| --- | --- | --- | --- |
| `hello` | 客户端 → 信令 | `{role, device_id?, name, platform, pubkey, capabilities}` | 连接后第一条消息。`role`: `host` / `controller`；`platform`: `windows` / `linux` / `android`；`pubkey`: Ed25519 公钥 Base64 |
| `hello_ack` | 信令 → 客户端 | `{session_id, server_time}` | 确认连接，分配临时会话 ID |
| `host_register` | 被控端 → 信令 | `{device_id, name, one_time_password_hash, allow_unattended}` | 被控端上线注册。服务端只保存密码哈希（内存 + TTL） |
| `host_registered` | 信令 → 被控端 | `{device_id, expires_at}` | 注册成功，设备码对外可连接 |
| `heartbeat` / `heartbeat_ack` | 双向 | `{}` | 30 秒一次；3 次无响应视为离线 |

一次性密码哈希算法（T1.2 已实现）：`one_time_password_hash = lowercase_hex(SHA-256(device_id + ":" + password))`。被控端在本地计算后只上报哈希；信令服务用同一算法计算主控端发来的明文密码并做恒定时间比较，不保存明文密码。服务端保存哈希并带 TTL（默认 300 秒，`SIGNAL_HOST_PASSWORD_TTL_SECS` 可配）；过期后返回 `connect_failed{reason:"password_expired"}`。

### 2.2 建立连接

| type | 方向 | payload | 说明 |
| --- | --- | --- | --- |
| `connect_request` | 主控 → 信令 | `{target_device_id, password, controller: {name, platform, pubkey, device_id?}}` | 请求连接被控端 |
| `incoming_connection` | 信令 → 被控端 | `{session_id, controller: {...}, password_ok}` | 通知被控端弹出确认（或免确认策略）；一次性密码校验已通过（`password_ok=true`） |
| `connection_accepted` | 被控端 → 信令 | `{session_id, allow_clipboard, allow_file}` | 用户确认后由被控端发送，信令随后向双方下发 `session_started` |
| `connection_rejected` | 被控端 → 信令 | `{session_id, reason}` | 拒绝：`user_rejected`（用户拒绝）/ `busy`（被控端已有会话）/ `bad_password`；信令向主控转发 `connect_failed{reason}` |
| `connect_failed` | 信令 → 主控 | `{reason}` | `peer_offline` / `bad_password` / `password_expired` / `rate_limited` / 被控端拒绝原因（如 `user_rejected`、`busy`） |
| `session_started` | 信令 → 双方 | `{session_id, peer: {name, platform, pubkey}, ice_servers: [...]}` | 进入 WebRTC 协商；`ice_servers` 含 STUN/TURN 与短期凭证 |

### 2.3 WebRTC 协商（信令只转发）

| type | 方向 | payload | 说明 |
| --- | --- | --- | --- |
| `offer` | 主控/被控 → 信令 → 对端 | `{session_id, sdp, fingerprint_sig}` | SDP offer；`fingerprint_sig` 为设备私钥对 DTLS 指纹的签名，格式见 §3 |
| `answer` | 被控/主控 → 信令 → 对端 | `{session_id, sdp, fingerprint_sig}` | SDP answer；`fingerprint_sig` 格式见 §3 |
| `ice_candidate` | 双向 | `{session_id, candidate, mid, index}` | 逐条或批量转发；含 host/srflx/relay 候选 |
| `ice_gathering_done` | 双向 | `{session_id}` | 候选收集完成 |
| `session_end` | 双向 | `{session_id, reason}` | 主动挂断/连接失败 |
| `error` | 信令 → 客户端 | `{code, message, ref_id?}` | 统一错误：`bad_request` / `unsupported_version` / `unauthorized` / `rate_limited` / `peer_offline` / `not_implemented` / `internal` |

### 2.4 TURN 凭证

| type | 方向 | payload | 说明 |
| --- | --- | --- | --- |
| `turn_credentials` | 信令 → 客户端 | `{urls: [...], username, credential, ttl_sec}` | 短期凭证（Cloudflare Realtime TURN 或 coturn REST 格式） |
| `turn_refresh` | 客户端 → 信令 | `{session_id}` | 会话中凭证过期前刷新（可选） |

T1.4 已实现 coturn `use-auth-secret`（REST）凭证签发：

- `username = "<过期 Unix 秒>:<session_id>"`，`credential = base64(HMAC-SHA1(shared_secret, username))`；
- 建立会话时 `session_started.ice_servers` 自动附带 TURN 配置（STUN 仍由 `SIGNAL_STUN_URLS` 下发）；
- `turn_refresh` 仅允许会话参与者在 `session_started` 之后调用，返回新的 `turn_credentials`；
- 未配置 TURN 时 `turn_refresh` 返回 `not_implemented`；也支持直接配置静态 `TURN_USERNAME` / `TURN_CREDENTIAL`（例如外部预签发的 Cloudflare Realtime TURN 凭证）。

### 2.5 示例：主控连接被控

```json
{"v":"0.1","type":"connect_request","id":"c1","ts":1798000000000,
 "payload":{"target_device_id":"123456789","password":"482913",
            "controller":{"name":"我的手机","platform":"android","pubkey":"BASE64..."}}}
```

```json
{"v":"0.1","type":"session_started","id":"s1","ts":1798000000100,
 "payload":{"session_id":"sess-abc","peer":{"name":"办公室电脑","platform":"windows","pubkey":"BASE64..."},
            "ice_servers":[{"urls":["stun:stun.cloudflare.com:3478"]},
                           {"urls":["turn:turn.cloudflare.com:3478?transport=udp"],"username":"...","credential":"..."}]}}
```

### 2.6 直连模式（域名/IP，可选）

当被控端开启“允许直连”时，会暴露一个直连信令网关：`wss://<host>:8443/ws`（默认端口 8443，可配置；TLS 必须启用）。直连网关复用本协议的信封与消息，仅作以下差异：

| 差异点 | 说明 |
| --- | --- |
| `hello.payload.mode` | `"direct"`；`role` 仍为 `controller` / `host` |
| 连接目标 | 主控端连接域名本身，不需要 `target_device_id`；`connect_request.payload.target_device_id` 可省略，改传 `{"domain":"pc.example.com"}` |
| `session_started.ice_servers` | 由被控端直连网关自己下发（可配置 STUN/TURN；不依赖 Cloudflare 信令） |
| 认证 | 仍用一次性密码 + 被控端确认 + SAS 确认码；另外校验直连网关证书指纹与设备公钥的绑定 |
| 证书 | 优先 ACME（Let's Encrypt）签发；自签名时客户端首次连接显示证书指纹，用户确认后固定（TOFU） |

时序：主控端解析域名 → TCP/TLS（Happy Eyeballs）→ WSS `hello(mode=direct)` → `connect_request` → 被控端确认 → `session_started` → `offer/answer/ice_candidate` → WebRTC。

**当前局域网/直连实现（`crates/mz-lan`）：**

- 明文局域网 PoC：被控端运行本地信令网关，默认 `ws://0.0.0.0:8080/ws`（`HostRuntime::start` / `--bind`），仅建议用于隔离测试网。
- 直连模式（T1.7/T1.8/LP-4）：`mz-host --direct`（默认监听 `0.0.0.0:8443`，`--direct-bind` 可改；`--tls-cert-dir`、`--tls-san` 配置证书），以 `wss://` 提供同一套信令协议；启动时自动尝试添加 Windows 防火墙 TCP 入站规则（无管理员权限时打印 `netsh` 手动命令）。
- 证书：首次启动用 `rcgen` 生成自签名 ECDSA 证书并持久化 `direct-cert.pem` / `direct-key.pem`，重启后证书与 SHA-256 指纹保持不变；host 打印 `证书指纹 (SHA-256): <64位小写hex>`。
- 客户端：主控端连接 `wss://<域名或IP>:8443/ws` 时必须提供证书 SHA-256 指纹（`ControllerConfig.tls_fingerprint` / `SignalClient::connect_pinned`），TLS 握手执行固定指纹校验（证书指纹不匹配直接失败）；主机自身通过 `127.0.0.1` 的 WSS 以同一指纹注册设备。
- Android 主控端（T5.7）：首页支持输入 `wss://<域名或IP>:8443/ws`；先通过 OkHttp `Dns`（默认系统 DNS，可替换）解析 A/AAAA 并在界面展示；首次连接以只读 TLS 探测（带 SNI、不发送凭据）获取服务器叶证书 SHA-256，弹出确认弹层展示主机、信令、解析结果与分组指纹，用户与被控端终端打印的「证书指纹 (SHA-256)」核对后信任并写入 `SharedPreferences`（按 `host:port` 持久化 TOFU）。后续连接与自动重连使用自定义 `PinnedTrustManager`（仅信任叶证书 SHA-256 == 固定指纹）与 `HostnameVerifier`；若证书指纹变化，探测阶段直接拒绝并展示期望/实际指纹（仅允许用户明确清除信任记录后重新确认），重连握手阶段抛出「证书指纹不匹配」拒绝连接。
- 网关 `AppState` 关闭 STUN/TURN（`ice_servers` 为空），双方仅收集 host candidate；`hello.mode = "direct"`。`session_started` 后由主控端发起非 trickle `offer`（SDP 内嵌 host candidate），被控端回复 `answer`，随后建立 `control` DataChannel。
- 主控端 Rust 信令客户端（`mz-lan::SignalClient`）已接入 `mz-core::resolver`：hickory-resolver 并发查询 A+AAAA、TTL 缓存、连接失败强制刷新、可选 DoH（Cloudflare/Google），TCP/TLS 建连遵循 RFC 8305 Happy Eyeballs v2（IPv6 优先、族间交替、250ms 错峰、失败立即尝试下一地址）；Android 端使用 OkHttp 系统 `Dns`（可替换）并按地址列表探测。
- 设备身份与 SDP 指纹签名（T6.1）：Rust（`mz-core::identity`，Windows/Linux 被控端与主控端）与 Android（`DeviceIdentity.kt` + 纯 Kotlin `Ed25519.kt`）均已使用持久化 Ed25519 身份生成真实 `pubkey`，对 `offer`/`answer` 的 DTLS 指纹签名并验证对端签名；SAS 6 位确认码按 §3 计算并在日志记录（Windows/Linux 被控端、主控端与 Android 三端互通）。
- 首次配对 SAS 确认与配对记录（T6.2）：Android 首次连接未配对主机时弹出 SAS 6 位确认弹层（显示主机名、确认码与主机公钥短标识），用户核对后「信任此设备」将主机公钥写入 `SharedPreferences`（`device_pairings`），已配对主机重连跳过确认但仍验签；Rust `mz-core::pairing::PairingStore` 将配对记录持久化为 `paired-devices.json`，CLI 打印 `配对=首次配对/已配对`，「我的」页可查看/忘记已配对设备；取消配对发送 `session_end{reason:"user_rejected"}`。
- 被控端确认与防滥用（T6.3）：被控端默认在终端显示主控名称/平台/公钥标识/密码校验状态并读取 `y/N`（`--auto-accept` 仅测试/受信环境，启动时明确提示），拒绝发送 `connection_rejected{reason:"user_rejected"}`，会话进行中回复 `connection_rejected{reason:"busy"}`；同一主控连接 5 次密码错误后指数退避并返回 `rate_limited`。GUI 被控端确认弹窗待 Flutter FFI。
- 仍待补齐：ACME 证书（当前为自签 + TOFU）、DDNS 更新器（T3.11）、直连 WSS 的 Linux 被控端入口。

**域名解析规则（主控端）：**

- 同时查询 `A` 与 `AAAA`；记录 TTL，TTL 内复用缓存，连接发起时若距上次解析超过 TTL 或连接失败则强制刷新。
- 多个地址按 RFC 8305 Happy Eyeballs v2 排序与竞争：IPv6 优先、A/AAAA 交替，解析延迟 50ms，连接尝试间隔 250ms。
- 可选 DoH（`hickory-resolver` 支持 DoT/DoH/DoQ）以绕过本地 DNS 污染/缓存；默认使用系统 resolver 配置。
- 域名解析仅用于直连模式；模式 A（设备码）由 Cloudflare Tunnel 暴露的信令域名完成，同样支持 IPv4/IPv6。

## 3. 安全握手

1. **设备身份**：每台设备首次启动生成 Ed25519 密钥对并持久化 32 字节种子（标准 Base64；Unix 文件权限 0600；Windows `%LOCALAPPDATA%\CatClawRemote\identity\device-identity.key`，Linux `~/.config/catclaw-remote/identity/device-identity.key`，Android `filesDir/device-identity.key`）。`hello.pubkey`、`connect_request.controller.pubkey` 与 `session_started.peer.pubkey` 均为 Ed25519 公钥原始 32 字节的标准 Base64（带 `=` 填充）。
2. **DTLS 指纹规范化**：从 SDP（原始文本或 JSON 包装的 `{"type","sdp"}`）提取 `a=fingerprint:sha-256 <指纹>`，去除 `:` / `-` / 空白并转小写，得到 64 位十六进制字符串 `fp`。
3. **签名**：`offer` 与 `answer` 的 `fingerprint_sig` 格式为
   `ed25519:<Base64(64 字节 Ed25519 签名)>`，签名消息为 UTF-8 字符串
   `mz-fingerprint-v1|<session_id>|<kind>|<fp>`，其中 `<kind>` 为 `offer` 或 `answer`。
   绑定 `session_id` 与方向可防止跨会话/跨消息重放；双方均应使用 `fingerprint_sig` 字段名，旧占位值（`LAN-POC-*` / `lan-poc-unsigned` / `android-lan-poc`）不再接受。
4. **验签**：被控端用 `session_started.peer.pubkey` 验证 `offer`，主控端用 `session_started.peer.pubkey` 验证 `answer`。任一方验签失败必须终止会话并发送 `session_end{reason:"fingerprint_verify_failed"}`，不得继续设置远端 SDP 或发送 answer。
5. **首次配对 SAS**：两端将 `(pubkey, fingerprint)` 成对按公钥原始字节升序排序为 `(pk1,fp1)`、`(pk2,fp2)`（公钥相同则按指纹字节升序）；计算
   `mac = HMAC-SHA256(key = pk1 || pk2, message = fp1 || fp2)`；
   `SAS = Base10(mac[0..4] 的大端 u32 mod 1_000_000)`，补零为 6 位十进制。两端以本端/对端不同顺序传入时结果一致，任一方公钥或指纹变化都会改变确认码。固定跨端测试向量：RFC 8032 TEST 1/2 种子公钥 + `aabb...8899` / `0102...1f20` 指纹 → `609386`。
6. 一次性密码仅用于授权“允许发起连接”，不参与媒体加密；同一主控连接连续密码错误 5 次后进入指数退避（30s 起、每次翻倍、封顶 5 分钟），退避期间即使密码正确也返回 `connect_failed{reason:"rate_limited"}`。主控端应将 `bad_password` / `password_expired` / `rate_limited` / `user_rejected` / `busy` / `peer_offline` / `fingerprint_verify_failed` 转为面向用户的提示（Android 已映射为中文 Toast）。
7. 日志与隐私（T6.4/T6.5）：一次性密码、TURN 凭证、剪贴板文本与输入事件明细不得写入日志；Rust 敏感载荷/配置结构 `Debug` 以 `<redacted>` 替代密码与凭证，`ControlMessage`/输入事件仅记录类型或长度；Android 不记录密码与剪贴板内容（仅字符数）；被控端启动/确认提示与 Android 界面展示防诈骗文案。隐私说明见 `docs/privacy.md`，威胁建模与依赖审计见 `docs/security-review.md`。
7. **配对记录与“信任此设备”（T6.2）**：配对记录按对端 Ed25519 公钥索引，保存 `name / platform / first_sas / paired_at_ms / last_sas / last_seen_at_ms`（Rust `paired-devices.json`，`version = 1`；Android `SharedPreferences` `device_pairings`）。首次遇到未配对公钥时，主控端展示 SAS 6 位确认弹层；用户核对一致并选择「信任此设备」后写入配对记录并继续设置远端 SDP 建立 WebRTC；取消/点击遮罩发送 `session_end{reason:"user_rejected"}`，被控端须立即中止等待 DataChannel 且不写入配对记录。已配对公钥后续连接跳过 SAS 确认 UI，但仍必须通过 SDP 指纹签名/验签；`peer_trusted` 字段与日志标记“本会话开始前是否已配对”。被控端当前为 PoC 自动记录（终端打印 SAS 供核对；被控端确认弹窗在 T6.3 接入）。忘记配对记录后该公钥再次按首次配对处理；对端身份密钥变化（新公钥）视为新设备重新配对。
8. **被控端确认与忙碌拒绝（T6.3）**：信令完成密码校验后向被控端下发 `incoming_connection`，被控端展示主控名称/平台/公钥短标识/设备码（如有）与密码校验状态，由用户决定 `connection_accepted` 或 `connection_rejected{reason:"user_rejected"}`；拒绝后主控收到 `connect_failed{reason:"user_rejected"}`。被控端单会话模式在会话进行中收到新的 `incoming_connection` 时立即回复 `connection_rejected{reason:"busy"}`（主控显示「主机正忙」）。Rust 终端被控端（`mz-host` / `mz-linux-host` / `mz-lan-host`）默认在标准输入提示 `[y/N]`（`y`/`yes` 大小写不敏感接受，其余/EOF 拒绝），`--auto-accept` 可关闭确认（仅测试或受信环境）；GUI/Flutter 场景可改用 `HostRuntime::wait_incoming` + `accept_incoming` / `reject_incoming` API 自绘确认弹窗。
9. **当前实现范围（T6.1–T6.3）**：Rust `mz-core::identity`（ring Ed25519）/`mz-core::pairing`、`mz-lan` 身份验签/配对/被控确认/忙碌拒绝，与 Android 纯 Kotlin/JVM `Ed25519` + `DeviceIdentity` + `PairingStore` + 失败原因映射均实现上述流程；`HostSession.sas_code` / `ControllerSession.sas_code` / `ControllerReport.sas_code` 暴露确认码，`peer_trusted` 标记配对状态，日志记录 `peer_key`/`local_key`/`sas`/`peer_trusted`；Rust CLI 支持 `--pairing <文件>` 与 `--auto-accept`。

## 4. DataChannel 消息（SCTP，DTLS 加密）

DataChannel 名称：`control`（有序可靠）、`file`（分块传输，可扩展为部分可靠）与 `terminal`（终端输入/输出专用，可选；未建立时回退 `control`）。控制消息为 UTF-8 JSON：

| type | 方向 | 示例 payload | 说明 |
| --- | --- | --- | --- |
| `input.mouse` | 主控 → 被控 | `{"action":"move","x":0.512,"y":0.331}` | 绝对坐标归一化 0–1；`action`: `move`/`down`/`up`/`wheel`；`button`: `left`/`right`/`middle`；`delta` 为滚轮量 |
| `input.key` | 主控 → 被控 | `{"action":"down","code":"ControlLeft"}` | 使用 W3C `KeyboardEvent.code` 命名；`action`: `down`/`up` |
| `clipboard.text` | 双向 | `{"text":"hello"}` | 纯文本（单条上限 8000 UTF-16 码元，超长截断）；PC 主控端经 Rust FFI `send_clipboard`/`clipboard` 事件接入，Linux 被控端经 X11 `CLIPBOARD` 选区接入（T3.5/T4.4，见 10.39）；受会话权限控制 |
| `clipboard.image` | 双向 | `{"t":"clipboard_image","format":"jpeg","width":1280,"height":720,"data":"<base64 JPEG>"}` | 剪贴板图片；原始 JPEG ≤160KB（base64 后约 213KB），超过时缩放/降低质量或跳过；Android 用 FileProvider URI 写入剪贴板 |
| `file.offer` | 双向 | `{"t":"file_offer","id":"f1","name":"a.pdf","size":12345,"sha256":"..."}` | 文件传输请求（接收方回复 `file.accept` 或 `file.reject`） |
| `file.accept` | 接收 → 发送 | `{"t":"file_accept","id":"f1","offset":131072}` | 接受请求并告知已持久化字节偏移（64KB 对齐，用于断点续传；目标已完整存在时等于文件大小） |
| `file.reject` | 接收 → 发送 | `{"t":"file_reject","id":"f1","reason":"too_large"}` | 拒绝请求；`reason`: `invalid_id`/`invalid_name`/`invalid_hash`/`busy`/`too_large`/`destination_exists`/`insufficient_space`/`user_rejected`/`io_error`/`file_transfer_disabled` |
| `file.chunk` | 双向 | 二进制帧：`[4B file_id_len BE][file_id UTF-8][4B seq BE][bytes]` | 走 `file` DataChannel；单块载荷 ≤ 64KB，`seq` 从 0 递增（对应 `seq×64KB` 字节偏移） |
| `file.complete` | 发送 → 接收 | `{"t":"file_complete","id":"f1"}` | 全部分块已发出，请求校验 |
| `file.cancel` | 发送 → 接收 | `{"t":"file_cancel","id":"f1"}` | 取消当前文件传输；接收方同步并保留 `.mz-<hash>.part` 分片供断点续传（T4.8/L11） |
| `file.result` | 接收 → 发送 | `{"t":"file_result","id":"f1","ok":true,"reason":"..."}` | 校验结果；`ok=false` 时 `reason`: `hash_mismatch`/`sequence_error`/`size_mismatch`/`invalid_chunk`/`io_error`/`unknown_file` 等 |
| `session.stats` | 双向 | `{"rtt_ms":32,"mbps":4.2,"fps":30,"loss":0.01}` | 2 秒一次，用于 HUD 与自适应 |
| `ping` / `pong` | 双向 | `{"t":1798000000000}` | 延迟测量 |
| `cursor_mode` | 主控 → 被控 | `{"t":"cursor_mode","local":true}` | 主控端请求本地绘制光标；`local=true` 时被控端停止把光标合成进视频帧并改发 `cursor`/`cursor_shape`，旧客户端不发送此消息时仍使用视频帧内光标 |
| `cursor` | 被控 → 主控 | `{"t":"cursor","x":0.512,"y":0.331,"visible":true}` | 被控显示器内归一化 0–1 的光标位置与可见性；光标隐藏（游戏/触屏）时 `visible=false` |
| `cursor_shape` | 被控 → 主控 | `{"t":"cursor_shape","width":32,"height":32,"hot_x":1,"hot_y":1,"rgba":"<base64 RGBA>"}` | 光标形状变化时发送；像素按 RGBA 排列，热点相对左上角。主控端缓存形状并在本地叠加绘制 |
| `watch_only` | 主控 → 被控 | `{"t":"watch_only","enabled":true}` | 仅观看模式；被控端忽略输入事件与剪贴板写入，主控端同时停止发送输入 |
| `monitor_list` | 被控 → 主控 | `{"t":"monitor_list","monitors":[{"index":0,"name":"Generic PnP Monitor","width":1920,"height":1080,"primary":true}],"current":0}` | 被控端可选显示器列表与当前捕获项 |
| `select_monitor` | 主控 → 被控 | `{"t":"select_monitor","index":1}` | 切换捕获与输入映射到指定显示器；被控端重建捕获后端与 H.264 编码器 |
| `window_list` | 被控 → 主控 | `{"t":"window_list","windows":[{"index":0,"title":"记事本","width":800,"height":600}],"current":-1}` | 可远程捕获的顶层窗口；`current=-1` 表示完整桌面 |
| `select_window` | 主控 → 被控 | `{"t":"select_window","index":0}` 或 `{"t":"select_window","index":-1}` | 捕获指定窗口/返回完整桌面；被控端切换捕获后端并重建编码器 |
| `refresh_windows` | 主控 → 被控 | `{"t":"refresh_windows"}` | 重新枚举顶层窗口并返回新的 `window_list` |
| `terminal_open` | 主控 → 被控 | `{"t":"terminal_open","cols":100,"rows":30}` | 请求打开远程终端（走 `control`；Windows 被控端优先 ConPTY，失败回退 PowerShell 管道） |
| `terminal_opened` | 被控 → 主控 | `{"t":"terminal_opened","cols":100,"rows":30,"backend":"conpty"}` | 终端已启动；`backend` 可选（`conpty` / `pipe`） |
| `terminal_input` | 主控 → 被控 | `{"t":"terminal_input","data":"<base64>"}` | 终端输入字节（UTF-8 命令文本或控制字节）；优先走 `terminal`，未建立时走 `control` |
| `terminal_output` | 被控 → 主控 | `{"t":"terminal_output","data":"<base64>"}` | 终端输出字节（已过滤 ANSI 的纯文本）；按 ≤32KB 分片，每轮最多 128KB，避免阻塞控制通道 |
| `terminal_resize` | 主控 → 被控 | `{"t":"terminal_resize","cols":120,"rows":32}` | 终端尺寸变化（优先走 `terminal`）；ConPTY 调用 `ResizePseudoConsole`，管道终端只记录 |
| `terminal_exit` | 被控 → 主控 | `{"t":"terminal_exit","code":0}` 或 `{"t":"terminal_exit","error":"..."}` | 终端退出或启动/运行错误 |
| `terminal_close` | 主控 → 被控 | `{"t":"terminal_close"}` | 关闭终端进程（优先走 `terminal`） |

### 4.1 Linux 端当前实现（`mz-linux`，局域网 X11）

Linux 端（LX-9）默认走 **H.264 WebRTC 视频轨**：主控 offer 携带 `recvonly` 视频 transceiver 并协商 `transport-cc` 反馈；被控端用 OpenH264（BSD-2-Clause，Baseline + ScreenContentRealTime CBR）编码 X11 截屏，按 GCC/TWCC 带宽估计与 RR 丢包/发送阻塞自适应调整码率并响应 PLI/FIR 输出 IDR；主控端用 `rtc` H.264 depacketizer 解包并按 `OpenH264` 解码为 RGB，HUD 每秒显示 fps/kbps/RTT。媒体走 SRTP，输入、`hello`、`config`、`ping/pong` 仍走同一条 `control` DataChannel。

主控 offer **不含视频段**（旧主控或 `--no-video`）或编码器初始化失败时，被控端回退到 JPEG over DataChannel（与 `crates/mz-linux/src/protocol.rs` 共用的 `mz-core::stream` 定义）：

文本消息（`t` 字段）：

| `t` | 方向 | 字段 | 说明 |
| --- | --- | --- | --- |
| `hello` | 被控 → 主控 | `width, height` | 被控屏幕物理尺寸（DataChannel 打开后立即发送） |
| `frame` | 被控 → 主控 | `seq, width, height, size, chunks` | JPEG 回退路径：一帧 JPEG 的元数据，随后发送 `chunks` 个二进制分片 |
| `frame_ack` | 主控 → 被控 | `seq` | JPEG 回退路径：收齐一帧后确认；被控端据此做背压，接受不晚于已发帧序号的新 ack（迟到 ack 不错位），15 秒无新 ack 判定对端断开 |
| `config` | 主控 → 被控 | `fps?, max_width?, quality?` | 动态调整串流参数；H.264 路径会按新 fps/尺寸/码率重建编码器，JPEG 路径即时生效 |
| `ping` / `pong` | 主控 ↔ 被控 | `ts` | 主控每秒发送 `ping`，被控回显 `pong`，用于 HUD 的 RTT 统计 |
| `input` | 主控 → 被控 | `event: {k, ...}` | 输入事件，见下表 |

二进制帧分片（12 字节头 + 载荷，单分片载荷最多 24000 字节）：

```
" M Z 0x01 0x01 " | seq (u32 BE) | index (u16 BE) | total (u16 BE) | JPEG bytes
```

输入事件 `event`：

| `k` | 字段 | 说明 |
| --- | --- | --- |
| `mouse_move` | `x, y` | 相对被控屏幕 0–1 归一化坐标 |
| `mouse_button` | `button, down` | 1 左键、2 中键、3 右键、4 后退、5 前进（Windows 端映射 XBUTTON1/2；Linux X11 端映射按钮 8/9） |
| `wheel` | `dx, dy` | 滚轮格数；`dy>0` 向上、`dx>0` 向右，被控端映射为 X11 按钮 4/5/6/7 |
| `key` | `keysym, down` | X11 keysym（如 `0x0061` = `a`、`0xffe3` = Control_L），被控端按自身键盘映射转 keycode |
| `touch` | `id, phase, x, y` | 触屏模式：触点编号 0–9（当前单点使用 0）；`phase` 为 `down`/`move`/`up`/`cancel`；被控屏幕 0–1 归一化坐标。Windows 被控端经 `InjectTouchInput` 注入，Linux X11 端暂不支持（忽略） |

> `ping` / `pong` 文本消息由 PoC CLI（`mz-lan-connect`）、Windows 被控端与 Linux 端共同使用；Linux JPEG 回退路径仍以 `frame_ack` 作为背压与保活。`clipboard` 已按目标表实现（PC 主控端与 Linux 被控端接入见 T3.5/T4.4，10.39），`file` 由 T3.9 实现（见 §4.2），`audio` 由 T3.7 实现（见 §4.3）。

### 4.2 文件传输（T3.9，Rust `mz-core` / `mz-lan`）

- **通道分工**：`control` DataChannel 承载 `file_offer` / `file_accept` / `file_reject` / `file_complete` / `file_cancel` / `file_result` 六个 JSON 消息（`t` 字段，snake_case）；`file` DataChannel（有序可靠）承载二进制 64KB 分块。Rust `mz-lan` 在 offer 中同时创建 `control` 与 `file` 两个通道；被控端按 label 路由，主控端仅创建 `control`（如 Android）时仍可正常建立会话但不支持文件传输。
- **SCTP 参数**：`mz-lan` 将 `max-message-size` 设为 256KB（默认 64KB 无法容纳 64KB 载荷 + 分块头），并设置 DataChannel 发送缓冲上限 4 MiB 提供背压；分块载荷最大 64KB，单块总长不超过 64KB + 头。
- **发送流程**：发送端先校验文件 ID、UTF-8 文件名并流式 SHA-256 → `file_offer{id,name,size,sha256}` → 等待 `file_accept{offset}` / `file_reject{reason}` → 从 `offset`（必须 64KB 对齐或等于文件大小）按 `seq = offset / 64KB` 逐块发送 `file` 分块 → 发送 `file_complete` → 等待匹配 `file_result`。空文件不发送分块，直接 `file_complete`。
- **接收与断点续传**：接收端（`mz_lan::FileReceiver`）校验文件名（拒绝路径穿越、控制字符、Windows 保留名 `CON`/`PRN`/`AUX`/`NUL`/`COM1–9`/`LPT1–9` 等）、SHA-256 格式与 `max_file_size`（默认 4 GiB）；接收目录 canonicalize 后限定所有写入都在该目录内。同名目标已存在：若大小与 SHA-256 一致则回复 `file_accept{offset:size}`（幂等完成）；否则 `file_reject{reason:"destination_exists"}`，不覆盖。未完成分片按内容哈希保存为 `<dir>/.mz-<sha256 前 32 位>.part`；重新收到同一哈希 offer 时截断不完整尾块（仅保留 64KB 对齐部分）并从 `offset` 续传。T4.8/L11 新增磁盘空间预检：打开/写入分片前查询接收目录所在文件系统可用空间，`free - min_free_bytes < size - offset` 时回复 `file_reject{reason:"insufficient_space"}`（不创建分片/目标文件；`FileReceiveConfig::min_free_bytes` 默认 0）。
- **校验与落盘**：接收端检查分块 ID、`seq` 连续性与长度（非末块必须 64KB、末块精确到 `size`）；收齐后 `sync_all`、计算整文件 SHA-256 与大小一致才原子重命名为最终文件名，回复 `file_result{ok:true}`；错误时回复 `file_result{ok:false,reason}`（`sequence_error` 保留已写分片供续传；`hash_mismatch` 删除分片；`destination_exists`/`io_error` 等按原因处理）。重复 `file_complete` 会收到缓存的重发结果。
- **跨流乱序**：`file_complete` 经 `control` 通道、分块经 `file` 通道（不同 SCTP 流），`file_complete` 可能先于最后分块到达；接收端在未收齐时忽略提前的 complete，待分块收齐自动校验并回复 `file_result`。
- **进度、暂停与取消（T4.8/L11）**：`mz_lan::send_file_controlled` 接受 `FileTransferControl`（暂停/继续/取消原子标志）并同步回调 `FileSendProgress { total_bytes, sent_bytes, resumed_from, chunks_sent }`（FFI 按 120ms 节流上报 `file_progress` 事件）；暂停在分块发送循环内等待；取消时发送方尽力发送 `file_cancel` 并终止；接收端收到 `file_cancel` 后 `sync_all`、清除活动传输并保留 `.mz-<hash>.part` 分片，下次同内容 `file_offer` 按 64KB 对齐偏移续传。
- **当前接入**：`mz_lan::send_file(control, file_channel, path, file_id, limit)` / `send_file_controlled` 为主控端发送入口，PC 主控端经 Rust FFI `send_file(session_id, path, file_id?)`、`cancel_file_transfer`、`pause_file_transfer` 与 Flutter 文件传输面板调用（T4.8/L11，支持进度、暂停/继续与取消保留断点续传）；Windows 被控端 `mz-host --file-dir <目录>` 与 Linux 被控端 `mz-linux-host --file-dir <目录>` 均通过 `mz_lan::FileReceiver` 启用接收（默认关闭；未启用时对 `file_offer` 回复 `file_reject{reason:"file_transfer_disabled"}`）；PC 主控端图形文件选择器（Linux GTK / Windows `GetOpenFileNameW` 原生对话框，仅返回路径，不涉及协议消息）已于 10.42 接入；接收端磁盘空间预检（`FileReject{reason:"insufficient_space"}`，发送端提示 `接收端磁盘空间不足（insufficient_space）`）已于 10.43 接入；终端被控端逐文件确认（`file_confirm` 默认随人工确认开启，`--auto-accept` 默认关闭，`--file-confirm` 可强制；拒绝回复 `FileReject{reason:"user_rejected"}`，发送端提示 `接收端用户拒绝接收文件（user_rejected）`）已于 10.45 接入；Android 文件面板、GUI 被控端确认弹窗与文件回传待后续。

### 4.3 系统音频（T3.7，Rust `mz-core` / `mz-lan`）

- **媒体协商**：主控端 offer 可携带 `recvonly` `m=audio` 媒体段（`connect_session_with_media(config, enable_video, enable_audio)` / `LanOfferer::new_with_audio`）；被控端仅在启用 `--audio` 且 offer 含 `m=audio` 时，在 answer 中附带 Opus 发送轨（`LanAnswerer::new_with_audio` 或与视频同时的 `new_with_video_and_audio`）。编解码固定为 `audio/opus`（48000 Hz、2 声道，`minptime=10;useinbandfec=1`，payload type 由 SDP 动态协商），与视频 `m=video` 可同时协商；不携带 `m=audio` 的旧主控端不受影响。
- **帧格式**：20ms 帧 = 960 样本/声道 × 2 声道 = 1920 个交织 i16；每帧编码为一个 Opus 包（直接作为 RTP 载荷，每 20ms 一包），默认目标码率 96 kbps（允许 16–128 kbps），经 WebRTC SRTP 加密传输，不经过信令服务器或 TURN 明文。
- **采集与转换**：Windows 被控端通过 WASAPI 共享模式 loopback 采集默认渲染端点（`eRender/eConsole`）系统混音；支持 16 位整数 PCM 与 32 位浮点 PCM（含 `WAVE_FORMAT_EXTENSIBLE` 子格式），1–8 声道按奇偶声道平均降混为立体声，非 48 kHz 流式线性重采样，静音/空数据包补零；格式不支持或无默认输出端点时返回明确错误且不中断画面会话；不采集麦克风。
- **编解码**：`mz_core::audio::{AudioPcmConverter, OpusAudioEncoder, OpusAudioDecoder}` 基于纯 Rust `opus-pure`（BSD-3-Clause，无 C 依赖）；主控端收到远端音频轨（`ControllerSession::take_media_tracks` 按 `kind() == Audio` 过滤）后可用 `OpusAudioDecoder::decode_frame` 解码为 1920 i16。
- **Rust 接口**：`HostRuntime::accept_session_with_media` / `HostSession::audio_sender` / `AudioSampleSender::write_opus(data, duration)`，`connect_session_with_media`，`LanAnswerer::{new_with_audio, new_with_video_and_audio, audio_sender}`，`LanOfferer::{new_with_audio, new_with_media}`；`WindowsHostOptions.audio` 与 `mz-host --audio`。
- **当前接入**：Windows 被控端 `mz-host --audio` 在控制 DataChannel 打开后启动 WASAPI loopback → PCM 转换 → Opus 编码 → 音频轨发送，会话结束时取消并回收采集线程（默认关闭，无音频端点仅 warn 不影响画面）；Android/Flutter Desktop/Linux 主控端音频播放与关闭音频 UI 待后续接入。

## 5. 错误与重连

- 信令断开：客户端指数退避重连（1s / 2s / 4s / 8s，上限 30s），重连后重新 `hello`；会话由 `session_id` 恢复（5 分钟内有效）。
- WebRTC 断开：优先 `ICE restart`；失败则回到信令重新协商（同一 `session_id` 可复用）。
- 被控端离线：`host_register` 失效，主控收到 `peer_offline`。

## 6. 待冻结项（P0 结束前确定）

- [ ] 设备码长度与格式（建议 9 位数字，无歧义字符）
- [x] `one_time_password` 是否服务端可见（只存哈希；算法见 2.1）
- [x] TURN 凭证签发方式（已实现 coturn `use-auth-secret` REST；Cloudflare API 直连签发待接入）
- [ ] DataChannel 是否启用 unordered/partial reliability 传输入事件
- [ ] IPv6 candidate 优先级与 ICE 策略
- [ ] 直连模式默认端口（8443 或 443）与自签名证书固定策略
- [ ] DDNS 提供方优先级（Cloudflare DNS / DuckDNS / RFC 2136）
- [ ] 双栈 TURN 的 URL 下发格式与 IPv6-only ↔ IPv4-only 回退策略
- [x] `fingerprint_sig` 编码、SAS 计算格式与首次配对确认/配对记录（已实现，见 §3 T6.1/T6.2）

## 7. 信令服务配置（T1.1–T1.5）

| 环境变量 | 默认值 | 说明 |
| --- | --- | --- |
| `SIGNAL_BIND` | `127.0.0.1:8080` | 监听地址；暴露到 Cloudflare Tunnel 时保持本地回环 |
| `SIGNAL_HOST_PASSWORD_TTL_SECS` | `300` | 一次性密码哈希有效期 |
| `SIGNAL_RATE_LIMIT_PER_MIN` | `120` | 单连接每 60 秒业务消息上限，超出返回 `error{code:"rate_limited"}` |
| `SIGNAL_STUN_URLS` | `stun:stun.cloudflare.com:3478` | 逗号分隔的 STUN URL 列表 |
| `TURN_URLS` | 未设置 | 逗号分隔的 TURN URL 列表；未设置则禁用 TURN |
| `TURN_SHARED_SECRET` | 未设置 | coturn `use-auth-secret` 静态认证密钥 |
| `TURN_USERNAME` / `TURN_CREDENTIAL` | 未设置 | 可选静态凭证，用于外部预签发的 TURN 服务 |
| `TURN_TTL_SECS` | `600` | TURN 短期凭证有效期 |

`/healthz` 返回 `connections`、`online_devices`、`active_sessions`、`server_time` 等基础指标。
