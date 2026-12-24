# mz-lan · 局域网直连 PoC

不依赖 Cloudflare 的局域网连接验证：被控端启动本地信令网关，主控端通过局域网 IP 直连；双方复用 `docs/protocol.md` 的 `hello` / `host_register` / `connect_request` / `offer` / `answer` 消息，随后建立 WebRTC DTLS + DataChannel 并完成 `ping/pong`。

## 运行

```bash
# 被控端
cargo run -p mz-lan --bin mz-lan-host -- --bind 0.0.0.0:8080

# 主控端（另一台同局域网机器 / 另一个终端）
cargo run -p mz-lan --bin mz-lan-connect -- \
  --url ws://<主机局域网IP>:8080/ws --device-id MZ-LAN --password <密码>
```

主机参数：`--bind`（默认 `0.0.0.0:8080`）、`--direct` / `--direct-bind`（直连 WSS，默认 `0.0.0.0:8443`）、`--tls-cert-dir`（默认平台配置目录下的 `direct-tls`）、`--tls-san`（额外证书 SAN，可重复）、`--identity`（设备身份文件，默认 `identity/device-identity.key`）、`--pairing`（配对记录文件，默认 `pairing/paired-devices.json`）、`--auto-accept`（跳过终端 y/N 确认，默认需确认）、`--device-id`（默认 `MZ-LAN`）、`--password`（默认随机 6 位并打印）、`--name`。
主控参数：`--url`（`ws://` 或 `wss://`）或 `--host`/`--port`、`--tls-fingerprint`（`wss://` 必填，64 位十六进制，可带冒号）、`--identity`（设备身份文件）、`--pairing`（配对记录文件）、`--device-id`、`--password`、`--name`。

被控端确认与密码退避（T6.3）：`HostConfig.require_confirmation` 默认在 `mz-host` / `mz-linux-host` / `mz-lan-host` 开启，收到 `incoming_connection` 后在终端打印主控名称/平台/公钥短标识/设备码与密码校验状态并读取 `[y/N]`（`y`/`yes` 接受，其余/EOF 拒绝 `user_rejected`）；`--auto-accept` 用于自动化测试。会话进行期间 `reject_new_requests_while_busy` 由 Windows/Linux 被控端 `serve_loop` 与会话并行轮询，新请求立即回 `connection_rejected{reason:"busy"}`。一次性密码由信令校验：错误返回 `bad_password`，同一主控连接连续 5 次失败进入指数退避（30s 起翻倍、封顶 5 分钟），退避内返回 `rate_limited`；新连接不受旧连接退避影响。

配对记录与“信任此设备”（T6.2）：`mz-core::pairing::PairingStore` 按对端公钥索引并持久化 `paired-devices.json`（字段 `name/platform/first_sas/paired_at_ms/last_sas/last_seen_at_ms`，`version=1`，Unix 0600，临时文件替换）；`HostConfig.pairing` / `ControllerConfig.pairing`（`None` 使用默认文件）透传记录；`HostSession.peer_trusted`、`ControllerSession.peer_trusted`、`*Report.peer_trusted` 表示本会话前是否已配对；首次配对成功握手后写入记录（`first_sas` 保留），后续会话仅更新 `last_sas/last_seen_at_ms` 并记录 `已配对设备` / `peer_trusted=true`。主控端取消配对发送 `session_end{reason:"user_rejected"}`，主机等待 DataChannel 时同时监听 `session_end`，收到后立即中止并回到等待新会话，不写入配对记录。CLI 打印 `配对=首次配对/已配对`。

设备身份与指纹签名（T6.1）：首次启动生成 Ed25519 密钥对并持久化 32 字节种子（标准 Base64；Unix 权限 0600；默认路径 Windows `%LOCALAPPDATA%\CatClawRemote\identity\device-identity.key`、Linux `~/.config/catclaw-remote/identity/device-identity.key`）。`hello.pubkey` / `controller.pubkey` 使用真实公钥 Base64；`offer`/`answer` 的 `fingerprint_sig = "ed25519:" + Base64(Sign(privkey, "mz-fingerprint-v1|<session_id>|<offer|answer>|<fingerprint>"))`，被控端用 `session_started.peer.pubkey` 验证 offer、主控端验证 answer，验签失败发送 `session_end{reason:"fingerprint_verify_failed"}` 并拒绝会话；双方按协议 §3 计算 6 位 SAS 确认码并记录日志（`HostSession.sas_code` / `ControllerSession.sas_code` / `*Report.sas_code`）。`connect_lan_with_identity` 允许显式传入身份；CLI 启动打印 `设备公钥 (Ed25519)` 与连接成功 `SAS=xxxxxx`。

安全评审与日志脱敏（T6.4/T6.5）：`HostConfig` / `HostInfo` / `ControllerConfig` 的 `Debug` 将 `password` 脱敏为 `<redacted>`；控制消息与输入事件日志仅记录 `kind`，未知 DataChannel 消息只记录长度；被控端启动横幅与确认提示打印防诈骗提醒；明文 `ws://` 启动时打印“仅限隔离/受信网络”安全提示。依赖已升级 `hickory-resolver 0.26.4`（修复 hickory-proto RUSTSEC 漏洞），并以 `rustls-pki-types` 替代 unmaintained 的 `rustls-pemfile`，`cargo deny`/`cargo audit` 0 漏洞通过；威胁建模与隐私说明见 `docs/security-review.md`、`docs/privacy.md`。

ACME 自动证书与热重载（T1.8）：`mz-lan-host --acme-config <acme.json>`（需配合 `--direct`/`--direct-bind`）在启动前通过 `mz-acme` 执行 ACME HTTP-01 申请/复用证书（写入 `--tls-cert-dir` 的 `direct-cert.pem` 证书链与 `direct-key.pem`，Unix 0600），并后台按周期续期；`DirectTlsIdentity::server_config` 发送完整证书链，`HostRuntime::start_direct` 使用 `start_lan_gateway_tls_reloadable` 在证书文件变化时热重载 TLS 配置（默认 30s 检查，失败保留旧证书），无 ACME 配置时保持自签证书 + TOFU。详见 `crates/mz-acme/README.md`。

直连 WSS 示例：

```bash
# 被控端：首次启动生成并持久化 direct-cert.pem/direct-key.pem，打印 wss://<LAN IP>:8443/ws 与 SHA-256 指纹
cargo run -p mz-lan --bin mz-lan-host -- --direct --tls-san pc.example.com

# 主控端：固定校验主机打印的证书指纹
cargo run -p mz-lan --bin mz-lan-connect -- --url wss://<IP或域名>:8443/ws \
  --tls-fingerprint <SHA-256 指纹> --device-id MZ-LAN --password <密码>
```

## 流程

1. 两端加载/生成持久化 Ed25519 设备身份（`DeviceIdentity`），`hello` 携带公钥 Base64；`mz-lan-host` 启动 `mz-signaling` 网关（`AppState::with_stun_servers(vec![])`、`with_turn(None)`），并通过本机回环连接注册为 `host`。
2. 主控端连接 `ws://<LAN IP>:<port>/ws`，`hello(role=controller, mode=direct)` → `connect_request`（`controller.pubkey` 为真实公钥）。
3. 主机收到 `incoming_connection` 后在终端提示主控信息并等待 `y/N`（`--auto-accept` 可跳过）；接受则发送 `connection_accepted`，拒绝则发送 `connection_rejected{reason:"user_rejected"}`；会话进行中收到新请求立即回 `connection_rejected{reason:"busy"}`。双方收到 `session_started`（`ice_servers=[]`，`peer.pubkey` 为对方真实公钥）。
4. 主控端创建 `control`（及 `file`，T3.9）DataChannel 并发送非 trickle `offer`（SDP 内含 IPv4 host candidate，`fingerprint_sig` 为设备私钥签名）；主机用 `peer.pubkey` 验签（失败回 `session_end{reason:"fingerprint_verify_failed"}` 并拒绝），签名 `answer` 回复；主控端验签 answer 后计算双方一致的 6 位 SAS 确认码并依据配对记录标记 `peer_trusted`。
5. 首次配对：主控端（Android）弹出 SAS 确认弹层等待用户核对并「信任此设备」；取消则发送 `session_end{reason:"user_rejected"}`，主机中止等待且不写记录。已配对公钥后续连接跳过确认但仍验签；主机/主控端在握手成功后持久化配对记录（`first_sas` 保留，`last_sas` 更新）。
6. DTLS/SCTP 建立后，主控发送 `ping:<nonce>`，主机回复 `pong:<nonce>`，两端 CLI 输出成功并退出（打印 `SAS=xxxxxx 配对=首次配对/已配对`）。

## 已验证

- 集成测试：`cargo test -p mz-lan --test lan_flow -- --nocapture`
  - 明文：主机监听 `0.0.0.0:0`，主控通过 `ws://<LAN IP>:<port>/ws` 连接，offer/answer host candidate 均为局域网地址，DataChannel `ping/pong` 在 1 秒内完成；
  - 直连 WSS：`direct_wss_gateway_registers_with_pinned_certificate` 验证 `HostRuntime::start_direct` 自注册、错误指纹被拒绝、正确指纹完成 WebRTC DataChannel ping/pong、同目录重启后证书指纹保持不变；
  - 身份验签（T6.1）：`host_rejects_offer_signed_by_other_identity_and_accepts_retry` 验证伪造签名 offer 被拒并回发 `fingerprint_verify_failed`，随后同一 `HostRuntime` 仍接受合法主控，且验签失败的公钥不写入配对记录；`controller_rejects_answer_signed_by_other_identity` 验证主控拒绝伪造签名 answer 并发送 `session_end`；`lan_datachannel_ping_pong` 断言两端 SAS 一致。
  - 配对记录（T6.2）：`pairing_records_persist_and_second_session_is_trusted` 验证首轮双方 `peer_trusted=false`、磁盘配对文件含双方公钥与 `first_sas`、第二轮重开记录后双方 `peer_trusted=true` 且 `last_sas` 更新、`first_sas` 保持不变；`host_runtime_accepts_two_sessions_in_a_row` 同时断言首次/二次会话配对状态为 `[false, true]`。
  - 安全联调（T6.3）：`host_rejects_incoming_request_and_recovers`（`wait_incoming`/`reject_incoming(user_rejected)` 后主控收到 `连接失败: user_rejected`，同一 HostRuntime 仍接受下一合法主控）、`wrong_passwords_trigger_rate_limited_on_same_signaling_connection`（同连接 5 次错误密码 `bad_password`、第 6 次正确密码 `rate_limited`、新连接正常握手）、`busy_rejects_second_controller_while_session_active`（首会话活跃期间第二主控收到 `busy`，首会话继续）；`host::tests::parses_connection_confirmation_answers` 覆盖 y/yes 与拒绝输入解析；脱敏回归 `host_config_debug_redacts_password` / `controller_config_debug_redacts_password`（lib 17 项，含 bitrate/webrtc、ACME 证书链加载与 TLS 热重载）；`lan_flow` 9 项通过。
- 两个独立进程 CLI 实测通过（明文与 `--direct` WSS）；`mz-lan-host --direct` 使用已持久化证书重启后指纹一致；从局域网另一台主机 TLS 1.3 握手得到的证书 SHA-256 与主机打印指纹一致。
- Android 主控端 T5.7 端到端（模拟器 ↔ `mz-host --direct`）：输入 `wss://desktop.example.test:8443/ws`（A=10.0.0.110、AAAA 无），首次连接核对分组 SHA-256 指纹并信任后建立固定指纹 WSS + H.264 视频 + DataChannel 会话；二次连接与应用重启 TOFU 命中免确认；主机更换证书后探测弹层拒绝、重连握手被 PinnedTrustManager 以「证书指纹不匹配」拒绝（详见根目录 `docs/screenshots/android-windows/verification.txt` 第 14 节）。
- 双栈解析与 Happy Eyeballs：`SignalClient` 使用 `mz-core::resolver`（hickory-resolver 并发 A+AAAA + TTL 缓存 + 失败强制刷新 + 可选 DoH）与 RFC 8305 Happy Eyeballs v2（IPv6 优先、250ms 错峰、失败立即尝试下一地址）；mock DNS 实测 `desktop.example.test` 同时查询 A/AAAA，IPv6 不可达时 251ms 内由 IPv4 连接成功。
- 视频发送端带宽估计：`LanAnswerer::new_with_video_bitrate` 在默认拦截器链上安装 GCC + `CongestionControlInterceptor` + `TwccSenderInterceptor` + `PacerInterceptor`，H.264 轨道协商 `transport-cc`；`VideoSampleSender::bandwidth_stats()` 暴露 `target_bps`、TWCC 反馈计数与 RR 丢包率；单测 `answerer_estimates_bandwidth_from_twcc_feedback` 在真实 WebRTC 会话中验证收到 TWCC 反馈并产生带宽估计更新（`mz-lan` lib 15 项 + 集成 9 项通过）。

## 当前限制

- 直连模式已完成 TLS/WSS 与客户端指纹固定校验（TOFU）；默认端口 8443；ACME HTTP-01 自动证书（`--acme-config`）与证书热重载已接入（真实 Let's Encrypt 需公网域名/80 端口待联调）；DDNS 更新器见 `mz-ddns`（`--ddns-config`）；
- 被控端确认已接入终端交互提示（默认需输入 y 确认；`--auto-accept` 用于自动化），Flutter Desktop 图形确认弹窗待 FFI 接入；设备 Ed25519 身份、SDP DTLS 指纹签名/验签、6 位 SAS、Android 首次配对确认弹层与配对记录（T6.1/T6.2）以及密码错误退避/`busy` 拒绝/原因映射（T6.3）已联动；Android 域名直连入口（`wss://` 输入、A/AAAA 解析、首次证书指纹确认与 TOFU 持久化）已接入（T5.7）；
- 明文 `ws://` 仅用于隔离/受信网络（启动时打印安全提示；真实网络请用 `--direct` WSS + 证书指纹固定）；安全评审残余风险与后续加固见 `docs/security-review.md` §6（如密码退避仅按连接、跨连接限速待补）；
- 单会话 PoC；未包含视频采集/编码/渲染，仅验证连接与 DataChannel；
- 无局域网自动发现（当前由主机打印连接命令，主控复制或输入 IP/端口）。

## 文件传输后端（T3.9）

- `webrtc_lan` 为主控端额外创建有序可靠的 `file` DataChannel（`LanOfferer::file()` / `ControllerSession.file_channel`）；被控端 `LanAnswerer` 按 label 路由并暂存，`HostSession` 提供 `take_file_channel` / `wait_file_channel` / `take_channel_receiver`（兼容仅创建 `control` 通道的 Android 主控）。SCTP `max-message-size` 协商为 256KB、DataChannel 发送缓冲上限 4 MiB 提供背压。
- `mz_lan::file_transfer`：`FileReceiver::on_control` / `on_chunk` 状态机（`FileOffer` → `FileAccept{offset}` / `FileReject{reason}` → 64KB 分块 → 校验 → `FileResult{ok,reason}`，另处理 `FileCancel`），`send_file(control, file_channel, path, file_id, limit)` 与 `send_file_controlled(..., &FileTransferControl, on_progress)` 发送端助手（自动计算 SHA-256、按 offset 断点续传、返回 `FileSendReport { resumed_from, chunks_sent, ... }`；`FileTransferControl` 支持暂停/继续/取消，`FileSendProgress` 回调已发送/总字节与分块数）。
- 断点续传与取消：未完成分片保存为 `<output_dir>/.mz-<sha256 前 32 位>.part`；`FileCancel{id}` 到达接收端时 `sync_all` 并保留 `.part` 分片、清除活动状态供下次同内容续传；再次收到同一内容哈希的 offer 时截断不完整尾块并从 64KB 对齐偏移续传；目标文件已存在且内容一致时直接接受 `offset=size`，内容不同则拒绝覆盖（`destination_exists`）。
- 安全校验：文件名拒绝路径穿越/控制字符/Windows 保留名；输出目录 canonicalize 并校验 parent；单文件默认上限 4 GiB；收齐后校验大小与 SHA-256 再原子重命名；`FileOffer` 的 `Debug` 与日志不输出文件名。
- 验证：`cargo test -p mz-lan --lib`（24 项，含 `file_transfer::tests` 7 项：续传、取消保留分片与暂停/取消控制）与 `cargo test -p mz-lan --test file_transfer_flow`（2 项：真实 WebRTC `control`+`file` DataChannel 64KB 分块与跨会话续传）在 Windows 与 Debian 均通过；记录见 `docs/screenshots/file-transfer/verification.txt` 与 `docs/screenshots/desktop-file-progress/verification.txt`。
- 当前限制：PC 桌面主控端已通过 `mz-ffi` 的 `send_file`/`cancel_file_transfer`/`pause_file_transfer` 接入发送与进度/暂停/取消、Linux 被控端 `mz-linux-host` 已通过 `--file-dir` 接入 `FileReceiver`（T4.8/L11，见 `docs/screenshots/desktop-file-transfer/verification.txt` 与 `docs/screenshots/desktop-file-progress/verification.txt`）；PC 主控端图形文件选择器（Linux GTK / Windows `GetOpenFileNameW` 原生对话框，仅返回所选路径）已接入并在 Linux 真实端到端验证（见 `docs/screenshots/desktop-file-picker/verification.txt`）；逐文件确认（`parse_file_confirmation`/`prompt_file_confirmation`、`FileReject{reason:"user_rejected"}`、发送端中文提示）已接入终端形态被控端并在 Debian 双 Xvfb + PTY 真实端到端验证（见 `docs/screenshots/desktop-file-confirm/verification.txt`）；Android 文件面板、GUI 被控端确认弹窗与文件回传尚未接入；暂停时间计入总超时、取消保留的 `.part` 不自动清理；单传输串行；接收端已实现磁盘空间预检（`FileReceiveConfig::min_free_bytes` 默认 0，可用空间不足时回复 `file_reject{reason:"insufficient_space"}`，查询失败跳过不阻断；经 `mz-core`/`mz-lan`/`mz-ffi` 测试与 Debian 双 Xvfb 真实 4 MiB tmpfs 拒绝/正常发送验证，见 `docs/screenshots/desktop-file-space/verification.txt`），但无病毒扫描与同目录待接收总量预估（见 `docs/security-review.md` L11）。

## 音频轨（T3.7）

- 媒体协商：`build_lan_peer` 在启用视频或音频时注册默认媒体引擎（含 `audio/opus` 48 kHz 双声道）与默认拦截器，仅视频时继续安装 GCC/TWCC/Pacer/KeyframeObserver。`LanAnswerer` 新增 `new_with_audio()`、`new_with_video_and_audio(initial_bitrate)`、`has_audio()`、`audio_sender()`（`AudioSampleSender::write_opus(data, duration)` 每 20ms 写入 Opus 包）；`LanOfferer` 新增 `new_with_audio()`、`new_with_media(enable_video, enable_audio)` 与 `take_media_tracks()`（`take_video_tracks()` 为等价别名）。
- `HostRuntime::accept_session_with_media(incoming_timeout, enable_video, enable_audio, initial_video_bitrate)` / `accept_incoming_with_media(...)` 按 offer 的 `m=video`/`m=audio` 选择 answerer 组合（既有 `accept_session*` 保持 `enable_audio=false`）；`HostSession::has_audio()` / `audio_sender()`；`connect_session_with_media(config, enable_video, enable_audio)` 与 `ControllerSession::take_media_tracks()` 供主控端接收远端媒体轨（音频/视频按 `kind()` 区分）。
- 编解码与 PCM 转换位于 `mz-core::audio`（`AudioPcmConverter`、`OpusAudioEncoder`、`OpusAudioDecoder`，纯 Rust `opus-pure 0.2.7` BSD-3-Clause）；Windows 被控端 `mz-host --audio` 将 WASAPI loopback 系统混音接入音频轨（默认关闭）。
- 验证：`cargo test -p mz-lan --test audio_flow`（2 项：真实 WebRTC 音频轨端到端发送/解码非静音、视频+音频同时协商）与既有 `file_transfer_flow` 2 项、`lan_flow` 9 项在 Windows 与 Debian 均通过；记录见 `docs/screenshots/audio/verification.txt`。
- 当前限制：Android/Flutter Desktop/Linux 主控端尚未接入远端音频轨接收、Opus 解码播放与音频开关 UI；当前验证环境无默认音频输出端点，真实 WASAPI loopback 采集与端到端播放待带音频设备环境验证；Opus 未启用 in-band FEC/DTX 与自适应码率（见 `docs/security-review.md` L12）。
