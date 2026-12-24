# 部署：Cloudflare Tunnel + systemd / Docker + 健康检查（T1.6）

> 目标：把本机 Rust 信令服务 `mz-signaling`（默认 `http://127.0.0.1:8080`）通过 Cloudflare Named Tunnel 暴露为 `wss://signal.<你的域名>/ws`。
> **Cloudflare Tunnel 只承载信令（JSON/WebSocket），绝不承载音视频流。** 媒体由 WebRTC 在两端 UDP 直连，打洞失败时走 TURN。

## 1. 前置条件

- 一个托管在 Cloudflare DNS 的域名（Named Tunnel 需要）。
- 运行信令服务的 Linux 主机（systemd 方式）或装有 Docker/Compose 的主机；也可以直接在 Windows 运行 `mz-signaling` 后可执行文件，由本机 `cloudflared` 转发。
- 在运行信令服务的机器上安装 `cloudflared`（Windows / Linux 均可）。

## 2. 构建信令服务

```bash
cargo build --release -p mz-signaling
# 产物：target/release/mz-signaling（Windows 为 mz-signaling.exe）
sudo install -m 0755 target/release/mz-signaling /usr/local/bin/mz-signaling
```

## 3. 创建 Named Tunnel

```bash
cloudflared tunnel login
cloudflared tunnel create maozhua-signal
cloudflared tunnel route dns maozhua-signal signal.example.com
```

复制生成的 Tunnel ID 与凭据 JSON 文件（默认 `~/.cloudflared/<TUNNEL_ID>.json`），填入下面配置。

## 4. 方式 A：systemd 直接部署（推荐）

仓库提供以下 unit 与示例配置：

- [infra/systemd/mz-signaling.service](../systemd/mz-signaling.service)：动态用户（`DynamicUser=yes`）、只读系统、无新权限、SIGTERM 优雅退出。
- [infra/systemd/cloudflared-mz.service](../systemd/cloudflared-mz.service)：以 `cloudflared` 系统用户运行 Tunnel。
- [infra/cloudflare/config.example.yml](config.example.yml)：cloudflared 示例配置。

### 4.1 安装信令服务

```bash
sudo install -m 0755 target/release/mz-signaling /usr/local/bin/mz-signaling
# 可选环境变量（敏感项如 TURN_SHARED_SECRET 放这里；仅 root 可读）
sudo sh -c 'cat >/etc/mz-signaling.env <<EOF
# SIGNAL_BIND=127.0.0.1:8080
# TURN_URLS=turn:turn.example.com:3478?transport=udp,turn:turn.example.com:3478?transport=tcp
# TURN_SHARED_SECRET=<coturn use-auth-secret 共享密钥>
# TURN_TTL_SECS=600
EOF'
sudo chmod 0600 /etc/mz-signaling.env

sudo install -m 0644 infra/systemd/mz-signaling.service /etc/systemd/system/mz-signaling.service
sudo systemctl daemon-reload
sudo systemctl enable --now mz-signaling
sudo systemctl status mz-signaling --no-pager
```

### 4.2 安装 cloudflared Tunnel 服务

```bash
sudo useradd --system --no-create-home --shell /usr/sbin/nologin cloudflared
sudo install -d -o cloudflared -g cloudflared -m 0750 /etc/cloudflared/mz
# 配置文件中 credentials-file 指向 /etc/cloudflared/mz/credentials.json
sudo install -o cloudflared -g cloudflared -m 0600 ~/.cloudflared/<TUNNEL_ID>.json /etc/cloudflared/mz/credentials.json
sudo cp infra/cloudflare/config.example.yml /etc/cloudflared/mz/config.yml
sudo chown cloudflared:cloudflared /etc/cloudflared/mz/config.yml
sudo chmod 0640 /etc/cloudflared/mz/config.yml
# 编辑 /etc/cloudflared/mz/config.yml：替换 <TUNNEL_ID>、域名，并将 credentials-file 改为 /etc/cloudflared/mz/credentials.json

sudo install -m 0644 infra/systemd/cloudflared-mz.service /etc/systemd/system/cloudflared-mz.service
sudo systemctl daemon-reload
sudo systemctl enable --now cloudflared-mz
sudo systemctl status cloudflared-mz --no-pager
journalctl -u mz-signaling -u cloudflared-mz -f
```

Linux 版 cloudflared 配置示例（`/etc/cloudflared/mz/config.yml`）：

```yaml
tunnel: <TUNNEL_ID>
credentials-file: /etc/cloudflared/mz/credentials.json
ingress:
  - hostname: signal.example.com
    service: http://127.0.0.1:8080
  - service: http_status:404
```

Windows 版参考 [config.example.yml](config.example.yml)（`credentials-file` 为 `C:\Users\<USER>\.cloudflared\<TUNNEL_ID>.json`），在 PowerShell 中先启动 `mz-signaling.exe`，再运行 `cloudflared tunnel --config config.yml run`。

## 5. 方式 B：Docker / Docker Compose

仓库提供 [infra/docker/Dockerfile](../docker/Dockerfile)（多阶段构建、非 root UID 10001、内置 `HEALTHCHECK`）、[infra/docker/docker-compose.yml](../docker/docker-compose.yml) 与根目录 `.dockerignore`。

```bash
# 在仓库根目录执行
docker compose -f infra/docker/docker-compose.yml up -d --build
docker compose -f infra/docker/docker-compose.yml ps
docker compose -f infra/docker/docker-compose.yml logs -f signaling

# 健康检查（容器内 HEALTHCHECK 使用同一命令）
curl -fsS http://127.0.0.1:8080/healthz
```

说明：

- Compose 仅将端口映射到宿主机回环 `127.0.0.1:8080:8080`，由宿主机上的 `cloudflared`（`service: http://127.0.0.1:8080`）暴露到公网；不要把 8080 直接暴露到公网。
- 容器使用只读根文件系统（`read_only: true` + `/tmp` tmpfs）、`cap_drop: ALL`、`no-new-privileges`。
- TURN 配置通过 `docker-compose.yml` 的 `environment` 取消注释并填写；`TURN_SHARED_SECRET` 建议使用 Docker secret 或宿主机 0600 环境文件，不要提交到仓库。
- 如使用独立容器运行 `cloudflared`，需让两者处于同一 Docker 网络并用 `service: http://signaling:8080`（同时把 `SIGNAL_BIND` 设为 `0.0.0.0:8080`，且不再映射宿主机端口）。

## 6. 健康检查与监控

`GET /healthz` 返回 JSON（无需认证，仅建议在回环/内网访问）：

```json
{
  "status": "ok",
  "service": "mz-signaling",
  "version": "0.1.0",
  "protocol": "0.1",
  "connections": 3,
  "online_devices": 1,
  "active_sessions": 1,
  "started_at_ms": 1798000000000,
  "server_time": 1798000012345
}
```

- 字段含义：`connections` 当前 WebSocket 连接数，`online_devices` 已注册在线被控端数量（内存 + 一次性密码 TTL），`active_sessions` 进行中会话数，`started_at_ms` 进程启动时间，`server_time` 当前服务器时间（可检测时钟偏差）。
- 手工/监控巡检：

```bash
curl -fsS --max-time 3 http://127.0.0.1:8080/healthz
# 或使用仓库脚本（校验 status=="ok"，失败退出码 1）
sh infra/scripts/healthcheck.sh http://127.0.0.1:8080/healthz
```

- systemd 定时巡检示例（`/etc/systemd/system/mz-signaling-health.service` + timer 每 30s 执行 `healthcheck.sh`），失败时可由监控系统告警；Docker 使用内置 `HEALTHCHECK`（30s 间隔、3 次失败标记 unhealthy）。
- 建议监控：`/healthz` 失败或延迟升高、`connections`/`active_sessions` 异常增长、进程内存/文件描述符、`cloudflared` 连接错误日志；信令服务不保存持久状态，异常时可直接重启（`systemctl restart mz-signaling` 或 `docker compose restart signaling`），客户端按协议自动重连。
- 优雅退出：进程收到 `SIGTERM`/`SIGINT` 后由 `axum::serve(...).with_graceful_shutdown` 停止接收新连接并退出，systemd `TimeoutStopSec=10`、Docker `docker stop` 均可正常回收。

## 7. 环境变量

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `SIGNAL_BIND` | `127.0.0.1:8080` | 监听地址；systemd 默认回环、Docker 内为 `0.0.0.0:8080`（端口仅映射到宿主机回环） |
| `SIGNAL_HOST_PASSWORD_TTL_SECS` | `300` | 一次性密码哈希有效期（秒） |
| `SIGNAL_RATE_LIMIT_PER_MIN` | `120` | 单连接每 60 秒业务消息上限，超出返回 `rate_limited` |
| `SIGNAL_STUN_URLS` | `stun:stun.cloudflare.com:3478` | 逗号分隔的 STUN URL 列表（下发给客户端 `ice_servers`） |
| `TURN_URLS` | 未设置 | 逗号分隔的 TURN URL 列表；未设置则禁用 TURN |
| `TURN_SHARED_SECRET` | 未设置 | coturn `use-auth-secret` 静态认证密钥（与 `TURN_URLS` 配套） |
| `TURN_USERNAME` / `TURN_CREDENTIAL` | 未设置 | 可选静态凭证（外部预签发 TURN，如 Cloudflare Realtime TURN） |
| `TURN_TTL_SECS` | `600` | TURN 短期凭证有效期（秒） |
| `RUST_LOG` | `info` | tracing 日志级别（如 `info,mz_signaling=debug`） |

## 8. 边界、安全与注意事项

- **不要**把媒体/视频/TURN 走 Tunnel：
  - Cloudflare Tunnel 没有公网 UDP 入口，WebRTC 媒体走 UDP；
  - 公共主机名路由在免费/普通套餐下，视频与大文件受服务条款限制。
- 信令服务只监听 `127.0.0.1`（或仅 Docker 回环映射），不要对公网开放入站端口；云主机安全组只放行 SSH/管理端口。
- `TURN_SHARED_SECRET`、TURN 凭证放在 `/etc/mz-signaling.env`（0600）或容器 secret，不写入仓库、日志或命令行历史。
- 日志脱敏：信令服务不输出一次性密码、SDP 内容或 TURN 密钥；`TurnConfig`/敏感载荷 `Debug` 使用 `<redacted>`（见 `docs/security-review.md`）。
- 家用宽带上 `cloudflared` 若连接不稳定，可尝试 `--protocol http2`（走 TCP）。
- 国内生产环境：信令可继续用 Cloudflare Tunnel；TURN 建议自建 coturn（境内/香港），避免跨境中继延迟；自建 coturn 时配置 `TURN_URLS` + `TURN_SHARED_SECRET`（`use-auth-secret` REST 格式）或 `TURN_USERNAME`/`TURN_CREDENTIAL`。

## 9. 验证与故障排查

```bash
# 1. 进程/服务状态
systemctl status mz-signaling cloudflared-mz --no-pager
# 或 docker compose -f infra/docker/docker-compose.yml ps

# 2. 本地健康检查（期望 HTTP 200 且 status == "ok"）
curl -i http://127.0.0.1:8080/healthz

# 3. 本地 WebSocket 升级（期望 101 Switching Protocols，随后可断开）
curl -i -N --max-time 2 \
  -H "Connection: Upgrade" -H "Upgrade: websocket" \
  -H "Sec-WebSocket-Version: 13" -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" \
  http://127.0.0.1:8080/ws

# 4. 公网 Tunnel 路径（期望 101 或由 Tunnel 返回的可达响应；不是 502/530）
curl -i -N --max-time 2 \
  -H "Connection: Upgrade" -H "Upgrade: websocket" \
  -H "Sec-WebSocket-Version: 13" -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" \
  https://signal.example.com/ws
```

常见问题：

- `curl http://127.0.0.1:8080/healthz` 拒绝连接：确认 `SIGNAL_BIND` 与端口映射一致、`systemctl status`/容器日志。
- Tunnel 访问返回 502/530：核对 `cloudflared` 的 `ingress.service` 指向 `http://127.0.0.1:8080`、Tunnel DNS 路由是否已创建、`credentials-file` 路径/权限是否正确。
- 证书/域名错误：用 `cloudflared tunnel route dns maozhua-signal signal.example.com` 重新绑定，等待 DNS 生效。
- TURN 不生效：`TURN_URLS` 未设置或未同时提供 `TURN_SHARED_SECRET` 或 `TURN_USERNAME`/`TURN_CREDENTIAL`；检查启动日志 `TURN disabled` 提示与 `/etc/mz-signaling.env`。
- 客户端 `wss://signal.example.com/ws` 升级失败：确认 HTTPS 证书与 WebSocket 升级头，查看 `mz-signaling` 日志中 `hello`/`rate_limited`/`bad_request` 记录。

## 10. 参考

- Cloudflare Tunnel FAQ（WebSocket 支持、公共主机名视频/大文件条款）：
  https://developers.cloudflare.com/cloudflare-one/faq/cloudflare-tunnels-faq/
- Cloudflare Realtime TURN（STUN 免费、TURN 计费与端口）：
  https://developers.cloudflare.com/realtime/turn/
- 协议与信令消息：`docs/protocol.md`；安全评审：`docs/security-review.md`。
