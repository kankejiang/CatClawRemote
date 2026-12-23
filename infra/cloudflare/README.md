# Cloudflare Tunnel（仅信令）

> 目标：把本机的 Rust 信令服务 `http://127.0.0.1:8080` 暴露为 `wss://signal.<你的域名>`。
> **Cloudflare Tunnel 只承载信令（JSON/WebSocket），绝不承载音视频流。**

## 1. 前置条件

- 一个托管在 Cloudflare DNS 的域名（Named Tunnel 需要）。
- 在运行信令服务的机器上安装 `cloudflared`（Windows / Linux 均可）。

## 2. 创建 Named Tunnel

```bash
cloudflared tunnel login
cloudflared tunnel create maozhua-signal
cloudflared tunnel route dns maozhua-signal signal.example.com
```

复制生成的 Tunnel ID 与凭据文件路径，填入 `config.yml`。

## 3. 配置

把 `config.example.yml` 复制为 `config.yml`，替换 `<TUNNEL_ID>`、`<USER>` 与域名：

```yaml
tunnel: <TUNNEL_ID>
credentials-file: C:\Users\<USER>\.cloudflared\<TUNNEL_ID>.json
ingress:
  - hostname: signal.example.com
    service: http://127.0.0.1:8080
  - service: http_status:404
```

启动信令服务后，运行：

```bash
cloudflared tunnel --config config.yml run
```

验证：

```bash
# 应能完成 WebSocket 升级（401/404 也说明隧道到了源站；具体取决于服务路由）
curl -i -N -H "Connection: Upgrade" -H "Upgrade: websocket" \
  -H "Sec-WebSocket-Version: 13" -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" \
  https://signal.example.com/ws
```

客户端信令地址：`wss://signal.example.com/ws`。

## 4. 边界与注意事项

- **不要**把媒体/视频/TURN 走 Tunnel：
  - Cloudflare Tunnel 没有公网 UDP 入口，WebRTC 媒体走 UDP；
  - 公共主机名路由在免费/普通套餐下，视频与大文件受服务条款限制。
- 信令服务只监听 `127.0.0.1`，不要对公网开放入站端口。
- 家用宽带上 `cloudflared` 若连接不稳定，可尝试 `--protocol http2`（走 TCP）。
- 国内生产环境：信令可继续用 Cloudflare Tunnel；TURN 建议自建 coturn（境内/香港），避免跨境中继延迟。

## 5. 参考

- Cloudflare Tunnel FAQ（WebSocket 支持、公共主机名视频/大文件条款）：
  https://developers.cloudflare.com/cloudflare-one/faq/cloudflare-tunnels-faq/
- Cloudflare Realtime TURN（STUN 免费、TURN 计费与端口）：
  https://developers.cloudflare.com/realtime/turn/