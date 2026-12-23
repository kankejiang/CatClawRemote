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
| `incoming_connection` | 信令 → 被控端 | `{session_id, controller: {...}, password_ok}` | 通知被控端，弹出确认（或免确认策略） |
| `connection_accepted` | 被控端 → 信令 | `{session_id, allow_clipboard, allow_file}` | 用户确认 |
| `connection_rejected` | 被控端 → 信令 | `{session_id, reason}` | 拒绝：`user_rejected` / `busy` / `bad_password` |
| `connect_failed` | 信令 → 主控 | `{reason}` | `peer_offline` / `bad_password` / `password_expired` / `rate_limited` / 被控端拒绝原因（如 `user_rejected`、`busy`） |
| `session_started` | 信令 → 双方 | `{session_id, peer: {name, platform, pubkey}, ice_servers: [...]}` | 进入 WebRTC 协商；`ice_servers` 含 STUN/TURN 与短期凭证 |

### 2.3 WebRTC 协商（信令只转发）

| type | 方向 | payload | 说明 |
| --- | --- | --- | --- |
| `offer` | 主控/被控 → 信令 → 对端 | `{session_id, sdp, fingerprint_sig}` | SDP offer；`fingerprint_sig` 为设备私钥对 DTLS 指纹的签名 |
| `answer` | 被控/主控 → 信令 → 对端 | `{session_id, sdp, fingerprint_sig}` | SDP answer |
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

当被控端开启“允许直连”时，会暴露一个直连信令网关：`wss://<host>:8443/signal`（默认端口 8443，可配置；TLS 必须启用）。直连网关复用本协议的信封与消息，仅作以下差异：

| 差异点 | 说明 |
| --- | --- |
| `hello.payload.mode` | `"direct"`；`role` 仍为 `controller` / `host` |
| 连接目标 | 主控端连接域名本身，不需要 `target_device_id`；`connect_request.payload.target_device_id` 可省略，改传 `{"domain":"pc.example.com"}` |
| `session_started.ice_servers` | 由被控端直连网关自己下发（可配置 STUN/TURN；不依赖 Cloudflare 信令） |
| 认证 | 仍用一次性密码 + 被控端确认 + SAS 确认码；另外校验直连网关证书指纹与设备公钥的绑定 |
| 证书 | 优先 ACME（Let's Encrypt）签发；自签名时客户端首次连接显示证书指纹，用户确认后固定（TOFU） |

时序：主控端解析域名 → TCP/TLS（Happy Eyeballs）→ WSS `hello(mode=direct)` → `connect_request` → 被控端确认 → `session_started` → `offer/answer/ice_candidate` → WebRTC。

**当前局域网 PoC 实现（`crates/mz-lan`）：**

- 被控端直接运行本地信令网关，默认 `ws://0.0.0.0:8080/ws`（PoC 明文；正式直连网关仍按 T1.7/T1.8 使用 `wss://<host>:8443/signal`）。
- 网关 `AppState` 关闭 STUN/TURN（`ice_servers` 为空），双方仅收集 host candidate；`hello.mode = "direct"`。
- 主控端通过被控端打印的局域网地址直连；`session_started` 后由主控端发起非 trickle `offer`（SDP 内嵌 host candidate），被控端回复 `answer`，随后建立 `control` DataChannel，主控发送 `ping:<nonce>`、被控端回复 `pong:<nonce>`。
- 当前仅为连接层 PoC：自动确认、单会话、无 TLS、无视频；`fingerprint_sig` 为占位值，待 T6 安全任务接入真实签名。

**域名解析规则（主控端）：**

- 同时查询 `A` 与 `AAAA`；记录 TTL，TTL 内复用缓存，连接发起时若距上次解析超过 TTL 或连接失败则强制刷新。
- 多个地址按 RFC 8305 Happy Eyeballs v2 排序与竞争：IPv6 优先、A/AAAA 交替，解析延迟 50ms，连接尝试间隔 250ms。
- 可选 DoH（`hickory-resolver` 支持 DoT/DoH/DoQ）以绕过本地 DNS 污染/缓存；默认使用系统 resolver 配置。
- 域名解析仅用于直连模式；模式 A（设备码）由 Cloudflare Tunnel 暴露的信令域名完成，同样支持 IPv4/IPv6。

## 3. 安全握手

1. `hello` 中携带设备身份公钥（Ed25519）。
2. `offer` / `answer` 附带 `fingerprint_sig = Sign(device_privkey, SHA256(DTLS fingerprint))`。
3. 对端使用对方 `pubkey` 验签，确认 SDP 中的 DTLS 指纹未被信令服务器篡改。
4. 首次配对时，两端显示 6 位 SAS 确认码：
   `SAS = Base10(Truncate(HMAC-SHA256(sort(pubkey_a, pubkey_b) || fingerprint_a || fingerprint_b), 6 digits))`
5. 一次性密码仅用于授权“允许发起连接”，不参与媒体加密；同一主控连接连续密码错误 5 次后进入指数退避（30s 起、每次翻倍、封顶 5 分钟），退避期间返回 `connect_failed{reason:"rate_limited"}`。

## 4. DataChannel 消息（SCTP，DTLS 加密）

DataChannel 名称：`control`（有序可靠）与 `file`（分块传输，可扩展为部分可靠）。控制消息为 UTF-8 JSON：

| type | 方向 | 示例 payload | 说明 |
| --- | --- | --- | --- |
| `input.mouse` | 主控 → 被控 | `{"action":"move","x":0.512,"y":0.331}` | 绝对坐标归一化 0–1；`action`: `move`/`down`/`up`/`wheel`；`button`: `left`/`right`/`middle`；`delta` 为滚轮量 |
| `input.key` | 主控 → 被控 | `{"action":"down","code":"ControlLeft"}` | 使用 W3C `KeyboardEvent.code` 命名；`action`: `down`/`up` |
| `clipboard.text` | 双向 | `{"text":"hello"}` | 长度上限 1 MB；受会话权限控制 |
| `file.offer` | 双向 | `{"id":"f1","name":"a.pdf","size":12345,"sha256":"..."}` | 文件传输请求 |
| `file.chunk` | 双向 | 二进制帧：`[4B file_id_len][file_id][4B seq][bytes]` | 走 `file` DataChannel；单块 64 KB |
| `file.complete` | 双向 | `{"id":"f1"}` | 传输完成 |
| `session.stats` | 双向 | `{"rtt_ms":32,"mbps":4.2,"fps":30,"loss":0.01}` | 2 秒一次，用于 HUD 与自适应 |
| `ping` / `pong` | 双向 | `{"t":1798000000000}` | 延迟测量 |

### 4.1 Linux 端当前实现（`mz-linux`，局域网 X11 首版）

在 H.264 视频轨与正式 `input.mouse` / `input.key` 之前，Linux 首版通过同一条 `control` DataChannel 发送紧凑的 JSON 控制消息与二进制帧分片（与 `crates/mz-linux/src/protocol.rs` 一致）：

文本消息（`t` 字段）：

| `t` | 方向 | 字段 | 说明 |
| --- | --- | --- | --- |
| `hello` | 被控 → 主控 | `width, height` | 被控屏幕物理尺寸（DataChannel 打开后立即发送） |
| `frame` | 被控 → 主控 | `seq, width, height, size, chunks` | 一帧 JPEG 的元数据，随后发送 `chunks` 个二进制分片 |
| `frame_ack` | 主控 → 被控 | `seq` | 收齐一帧后确认；被控端据此做背压，接受不晚于已发帧序号的新 ack（迟到 ack 不错位），15 秒无新 ack 判定对端断开 |
| `input` | 主控 → 被控 | `event: {k, ...}` | 输入事件，见下表 |

二进制帧分片（12 字节头 + 载荷，单分片载荷最多 24000 字节）：

```
" M Z 0x01 0x01 " | seq (u32 BE) | index (u16 BE) | total (u16 BE) | JPEG bytes
```

输入事件 `event`：

| `k` | 字段 | 说明 |
| --- | --- | --- |
| `mouse_move` | `x, y` | 相对被控屏幕 0–1 归一化坐标 |
| `mouse_button` | `button, down` | X11 按钮号：1 左键、2 中键、3 右键 |
| `wheel` | `dx, dy` | 滚轮格数；`dy>0` 向上、`dx>0` 向右，被控端映射为 X11 按钮 4/5/6/7 |
| `key` | `keysym, down` | X11 keysym（如 `0x0061` = `a`、`0xffe3` = Control_L），被控端按自身键盘映射转 keycode |

> `ping` / `pong` 文本消息仍由 PoC CLI（`mz-lan-connect`）使用；Linux 端以 `frame_ack` 作为会话保活。后续切换到 H.264 视频轨时，媒体走 SRTP，`input`/`clipboard`/`file` 按本节目标表迁移。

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
- [ ] SAS 确认码的精确输入/展示流程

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
