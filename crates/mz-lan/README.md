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

主机参数：`--bind`（默认 `0.0.0.0:8080`）、`--device-id`（默认 `MZ-LAN`）、`--password`（默认随机 6 位并打印）、`--name`。
主控参数：`--url` 或 `--host`/`--port`、`--device-id`、`--password`、`--name`。

## 流程

1. `mz-lan-host` 启动 `mz-signaling` 网关（`AppState::with_stun_servers(vec![])`、`with_turn(None)`），并通过本机回环连接注册为 `host`。
2. 主控端连接 `ws://<LAN IP>:<port>/ws`，`hello(role=controller, mode=direct)` → `connect_request`。
3. 主机收到 `incoming_connection` 后发送 `connection_accepted`，双方收到 `session_started`（`ice_servers=[]`）。
4. 主控端创建 `control` DataChannel 并发送非 trickle `offer`（SDP 内含 IPv4 host candidate）；主机回复 `answer`。
5. DTLS/SCTP 建立后，主控发送 `ping:<nonce>`，主机回复 `pong:<nonce>`，两端 CLI 输出成功并退出。

## 已验证

- 集成测试：`cargo test -p mz-lan --test lan_flow -- --nocapture`
  - 主机监听 `0.0.0.0:0`，主控通过 `ws://172.18.17.168:<port>/ws` 连接；
  - offer/answer 中的 host candidate 均为局域网地址 `172.18.17.168`；
  - DataChannel `ping/pong` 在 1 秒内完成。
- 两个独立进程 CLI 实测通过。

## 当前限制

- 使用明文 `ws://` 与 8080 端口，尚未接入 WSS/TLS（T1.7/T1.8）；
- 主机自动确认连接，尚未接入 WinUI/Android 的确认弹窗与 SAS 校验；
- 单会话 PoC；未包含视频采集/编码/渲染，仅验证连接与 DataChannel；
- 无局域网自动发现（当前由主机打印连接命令，主控复制或输入 IP/端口）。
