# mz-ddns · 被控端 DDNS 更新器（T3.11）

根据 [ADR-0002](../../docs/adr/0002-dual-stack-domain-ddns.md) 实现的客户端 DDNS：探测本机公网 IPv4/IPv6，地址变化时更新 Cloudflare DNS / DuckDNS / RFC 2136 记录，凭证不落明文配置与日志。

## 功能

- **STUN 双栈探测（RFC 5389）**：分别通过 IPv4/IPv6 UDP Binding 请求获取公网地址（`XOR-MAPPED-ADDRESS`，兼容 `MAPPED-ADDRESS`）；任一地址族失败不影响另一族，`stun_ipv6: []` 可显式关闭 IPv6。
- **三种服务商**
  - `cloudflare`：API Token + Zone ID；按 `type` + `name` 自动发现 A/AAAA 记录，当前内容/TTL/代理状态一致时跳过写入；不存在时自动创建。
  - `duckdns`：`domains` + Token；仅传入有值的 `ip` / `ipv6` 参数，响应 `OK` 才视为成功。
  - `rfc2136`：UDP DNS UPDATE + TSIG（`hmac-sha256` / `hmac-sha384` / `hmac-sha512`），先删除旧 RRset 再写入新记录；仅更新发生变化的地址族，保留另一族记录；严格验证响应 TSIG 与 ID。
- **变化才更新**：状态文件保存最近成功更新的地址；重启后地址未变不会向服务商发起更新请求（Cloudflare 还会比对当前记录内容/TTL/proxied）。
- **TTL 60–120 秒**：配置校验强制 `ttl` 在 60–120 秒之间，默认 120 秒。
- **调度与退避**：启动立即检查；默认每 300 秒（`interval_secs`）检查；每 15 秒检测本机默认路由出口地址，变化时立即触发检查；失败指数退避（30s、60s、120s… 封顶 15 分钟），成功后重置。
- **凭证保护**：配置文件只保存 `credential_name` 引用；Windows 使用 **DPAPI**（`CryptProtectData`/`CryptUnprotectData`，当前用户作用域）加密后写入 `secrets.json`；Linux 使用 0600 权限文件回退；测试使用内存存储。日志与错误消息不包含 Token/TSIG 密钥，HTTP 错误统一 `without_url()` 去掉可能含 Token 的 DuckDNS URL。
- **安全细节**：STUN/DNS 消息使用系统随机数生成事务 ID / 消息 ID；RFC 2136 响应验签与请求 ID/opcode/rcode 校验；状态文件与凭证文件原子替换、Unix 0600；`Config`/状态/结果均不含密钥。

## 配置

配置文件为 JSON，`deny_unknown_fields` 拒绝拼写错误字段。默认路径建议 `%LOCALAPPDATA%\CatClawRemote\ddns.json`（Windows）或 `~/.config/catclaw-remote/ddns.json`（Linux）。

### Cloudflare

```json
{
  "provider": "cloudflare",
  "domain": "pc.example.com",
  "zone_id": "0123456789abcdef0123456789abcdef",
  "ttl": 120,
  "interval_secs": 300,
  "proxied": false,
  "credential_name": "ddns:cloudflare:pc.example.com",
  "stun_ipv4": ["stun.cloudflare.com:3478"],
  "stun_ipv6": ["stun.cloudflare.com:3478"]
}
```

- 需要 Cloudflare API Token 具备该 Zone 的 `DNS:Edit` 权限；`credential_name` 可省略，默认 `ddns:<provider>:<domain>`。
- `proxied` 对远程桌面直连应为 `false`（开启 CDN 代理会导致无法直连被控端端口）。

### DuckDNS

```json
{
  "provider": "duckdns",
  "domain": "myhome.duckdns.org",
  "ttl": 60,
  "credential_name": "ddns:duckdns:myhome.duckdns.org",
  "stun_ipv4": ["stun.cloudflare.com:3478"],
  "stun_ipv6": []
}
```

- `domains` 可省略（默认从 `domain` 去掉 `.duckdns.org` 推导），多子域名时显式填写逗号分隔列表。

### RFC 2136（自建 BIND / Knot 等）

```json
{
  "provider": "rfc2136",
  "domain": "pc.example.com",
  "zone": "example.com",
  "server": "127.0.0.1:5353",
  "key_name": "ddns-key",
  "algorithm": "hmac-sha256",
  "ttl": 60,
  "credential_name": "ddns:rfc2136:pc.example.com",
  "stun_ipv4": ["stun.cloudflare.com:3478"],
  "stun_ipv6": []
}
```

- 凭证值为 TSIG 共享密钥的 **Base64**（与 BIND `key "ddns-key" { secret "..."; };` 一致）。
- 示例 BIND 配置：`key "ddns-key" { algorithm hmac-sha256; secret "<base64>"; };`，并在 zone 中 `update-policy { grant ddns-key name pc.example.com A AAAA; };`。
- `server` 支持 `ip:port` / `host:port`，省略端口默认 53（测试/非特权端口可显式指定）。

### 测试/自建代理用可选字段

- `api_base`：覆盖 Cloudflare（默认 `https://api.cloudflare.com/client/v4`）或 DuckDNS（默认 `https://www.duckdns.org`）地址，必须以 `http://` 或 `https://` 开头。
- `state_file`：状态文件路径；默认 `%LOCALAPPDATA%\CatClawRemote\ddns\state-<domain>.json` 或 `~/.config/catclaw-remote/ddns/state-<domain>.json`。
- `interval_secs`：周期检查间隔秒数（默认 300）。

## 凭证管理（CLI）

`mz-ddns` 提供以下子命令（`set-secret` 从标准输入读取密钥，避免出现在命令行历史/进程列表）：

```bash
# 写入凭证（Windows 使用 DPAPI 加密文件，Linux 写入 0600 文件）
printf '%s' '<API_TOKEN_OR_BASE64_TSIG_KEY>' | mz-ddns set-secret --name 'ddns:cloudflare:pc.example.com'
# 可按需指定凭证文件（便于测试隔离；Windows 仍使用 DPAPI 加密该文件）
mz-ddns set-secret --name '...' --store ./secrets.json

mz-ddns validate --config ddns.json     # 仅校验配置并打印摘要（不含密钥）
mz-ddns once --config ddns.json         # 执行一次检查，输出 JSON 结果
mz-ddns run --config ddns.json          # 常驻运行（Ctrl+C 退出）
mz-ddns delete-secret --name '...'      # 删除凭证
```

默认凭证文件：`%LOCALAPPDATA%\CatClawRemote\ddns\secrets.json`（Windows DPAPI 加密）或 `~/.config/catclaw-remote/ddns/secrets.json`（Linux 0600）。

## 接入被控端

`mz-host`（Windows）与 `mz-linux-host`（Linux）支持 `--ddns-config <ddns.json>`，启动时加载配置并打印 `DDNS 已启用: provider=... domain=... ttl=...s interval=...s 凭证=...`（不含密钥），在后台运行 `run_loop`，按 Ctrl+C 退出时取消任务：

```bash
# 先写入凭证（仅一次）
printf '%s' "$CF_TOKEN" | mz-ddns set-secret --name 'ddns:cloudflare:pc.example.com'
# 启动被控端并启用 DDNS
mz-host --direct --device-id MZ-WIN-121 --password 123456 --ddns-config ddns.json
mz-linux-host --device-id MZ-LINUX --password 123456 --ddns-config ddns.json
```

主控端（Android 域名直连 / Rust `SignalClient`）继续使用 `mz-core::resolver` 按记录 TTL 缓存、连接失败强制刷新；记录 TTL 建议 60–120 秒，变更后应在 2 个 TTL 内生效。

## 模块结构

| 文件 | 说明 |
| --- | --- |
| `src/config.rs` | `DdnsConfig`、`DdnsProviderKind`、TTL/字段校验、默认目录/状态路径 |
| `src/stun.rs` | RFC 5389 STUN 请求/响应解析与双栈探测（`probe_dual_stack`） |
| `src/secret.rs` | `SecretStore` trait、`MemorySecretStore`、`FileSecretStore`（0600）、Windows `DpapiSecretStore` |
| `src/state.rs` | `DdnsState` 持久化（版本/域名/提供商校验、原子写入、0600） |
| `src/provider.rs` | Cloudflare / DuckDNS / RFC 2136（TSIG）实现、HTTP 客户端与错误脱敏 |
| `src/updater.rs` | `DdnsUpdater::check_once`、`run_loop`、`backoff_delay` |
| `src/bin/mz-ddns.rs` | CLI：validate / once / run / set-secret / delete-secret |
| `tests/ddns_flow.rs` | 本地模拟 STUN/HTTP/DNS 端到端测试 |

## 测试与验证

- 单元测试 18 项（Windows；Linux 不含 Windows DPAPI 用例共 17 项）：配置校验、STUN IPv4/IPv6 解析与请求超时、mock STUN 探测、状态读写/损坏/版本校验、凭证存储（DPAPI 密文不含明文）、TSIG 算法/密钥解析、指数退避。
- 集成测试 6 项（`tests/ddns_flow.rs`，本地模拟服务器，不依赖外网）：
  1. `cloudflare_updates_a_and_aaaa_only_on_change_and_redacts_logs`：首次更新 A+AAAA（校验 Bearer Token、PUT 路径/JSON/ttl/proxied）；未变化不发请求；仅 IPv4 变化只 GET/PUT A、不触碰 AAAA；重启复用状态文件；服务商 500 失败时状态不前进、错误与日志不含 Token；恢复后成功更新。
  2. `duckdns_updates_on_change_and_errors_do_not_leak_token`：校验 `domains/token/ip` 查询参数；未变化不发请求；地址变化重新更新；返回 `KO` 时报错且错误与日志不含 Token。
  3. `rfc2136_tsig_updates_changed_rrset_and_preserves_other_family`：mock DNS 验证 TSIG 请求并签名响应；验证 UPDATE 含删除旧 RRset（class ANY/Update0）与新增 A/AAAA（class IN/ttl）；仅 IPv4 变化时只更新 A、保留 AAAA。
  4. `rfc2136_rejects_bad_tsig_response`：错误密钥导致通知响应无有效 TSIG，客户端拒绝并报错。
  5. `resolver_sees_new_address_within_two_ttl_after_ddns_update`：mock 权威 DNS TTL=1s，记录变化后等待 2 个 TTL 内解析到新地址；`force_refresh` 立即生效。
  6. `missing_secret_returns_clear_error_without_network_update`：缺少凭证时返回含凭证名的错误，不写状态文件。
- CLI 冒烟（Windows）：`mz-ddns validate` 输出配置摘要；`set-secret --store <temp>` 后文件不含明文，`delete-secret` 删除成功；`mz-host --help` 显示 `--ddns-config`。
- 未完成的真实账户联调：当前环境没有 Cloudflare API Token / DuckDNS Token，因此 Cloudflare 与 DuckDNS 使用本地模拟 API 完成协议级验证；获得凭证后可运行 `mz-ddns once --config ...` 做真实账号验证（代码路径与模拟测试一致）。

## 当前限制

- 每个配置只管理一个域名（A/AAAA 两条记录）；多域名可配置多个 updater/进程。
- 网络切换即时触发基于默认路由出口地址轮询（15 秒），公网 IP 变化仍由周期检查兜底（默认 5 分钟）。
- Linux 凭证使用 0600 文件回退（未接 keyring）；Android/Flutter 桌面端 DDNS 设置界面尚未接入（由 CLI 或被控端配置文件启用）。
- 未接入 DDNS 更新后的主动 DNS 传播查询校验；依赖记录 TTL 与客户端解析器 TTL/强制刷新机制（已由集成测试与 `mz-core` resolver 测试覆盖）。
