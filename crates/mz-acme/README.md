# mz-acme · ACME/Let's Encrypt 证书签发与续期（T1.8）

基于 RFC 8555 的 ACME v2 客户端（HTTP-01 质询），为直连 WSS 网关自动申请/续期域名证书；无 ACME 配置时继续使用自签证书 + TOFU 指纹固定。

## 功能

- **账户密钥（ES256 / P-256）**：`jws.rs` 生成/加载 PKCS#8 密钥，构造 RFC 7638 JWK thumbprint 与 flattened JWS（`protected.payload.signature`，64 字节 R||S 签名）；账户密钥与账户 URL 持久化为 `<证书目录>/acme-account.json`（Unix 0600），不写入日志。
- **HTTP-01 响应服务器**：`http01.rs` 提供 `/.well-known/acme-challenge/<token>`；仅在签发/续期期间启动，质询完成立即移除 token。
- **完整签发流程**：`client.rs` 获取目录 → `newNonce`/`newAccount`（`termsOfServiceAgreed`、可选联系邮箱）→ `newOrder`（全部域名 SAN）→ 每个授权选择 `http-01` 质询、写入 keyAuthorization=`token.thumbprint`、触发并轮询至 `valid` → 等待订单 `ready` → 生成 ECDSA P-256 证书私钥与 CSR → `finalize` → 轮询 `valid` → 下载 `application/pem-certificate-chain`；处理 `badNonce` 自动重试（最多 3 次）。
- **证书复用与续期**：`manager.rs` 解析已有 `direct-cert.pem` 的 `notAfter`（`x509-parser`），剩余有效期大于 `renew_before_days`（默认 30 天）时直接复用；临近过期、证书损坏或私钥缺失时自动重新签发；账户密钥/账户 URL 跨续期复用。
- **直连网关热重载**：证书/私钥原子写入 `direct-cert.pem`（叶证书+中间证书链）/`direct-key.pem`（0600）；`mz-lan` 的 `start_lan_gateway_tls_reloadable` 默认每 30 秒检测文件变化并热重载 rustls 配置，新 TLS 连接立即使用新证书，无需重启被控端。
- **多证书链支持**：直连网关发送完整 PEM 证书链（`DirectTlsIdentity::server_config` 解析全部 CERTIFICATE 块），客户端指纹固定仍校验叶证书 SHA-256。

## 配置（JSON）

```json
{
  "directory_url": "https://acme-v02.api.letsencrypt.org/directory",
  "domains": ["pc.example.com"],
  "contact_email": "ops@example.com",
  "http_challenge_bind": "0.0.0.0:80",
  "renew_before_days": 30,
  "poll_timeout_secs": 120,
  "poll_interval_ms": 1000,
  "renewal_check_secs": 43200
}
```

| 字段 | 默认 | 说明 |
| --- | --- | --- |
| `directory_url` | Let's Encrypt 生产目录 | 可改为 staging 或本地模拟 CA（测试用 `http://127.0.0.1:<port>/directory`） |
| `domains` | 必填 | 至少一个；支持多 SAN；HTTP-01 不支持通配符 `*` |
| `contact_email` | 无 | 传给 `newAccount.contact`（`mailto:`） |
| `http_challenge_bind` | `0.0.0.0:80` | HTTP-01 监听地址；Let's Encrypt 固定访问域名 80 端口，需域名 A/AAAA 指向本机且 80 端口可达（防火墙/安全组放行） |
| `renew_before_days` | `30` | 剩余有效期低于该值触发续期 |
| `poll_timeout_secs` / `poll_interval_ms` | `120` / `1000` | 授权/订单状态轮询超时与间隔 |
| `renewal_check_secs` | `43200`（12 小时） | 后台续期检查周期 |

配置文件不包含任何密钥；`deny_unknown_fields` 拒绝拼写错误。

## CLI

```bash
mz-acme validate --config acme.json
mz-acme issue --config acme.json --cert-dir /path/to/direct-tls
mz-acme run --config acme.json --cert-dir /path/to/direct-tls   # 启动检查一次 + 周期续期，Ctrl+C 退出
```

`issue` 在已有证书有效时直接复用并打印 `复用有效证书`；需要签发时打印 `已签发: domains=... not_after=... days_remaining=... cert=... key=...`（不输出密钥内容）。

## 接入被控端

`mz-lan-host` 与 Windows `mz-host` 新增 `--acme-config <acme.json>`（必须与 `--direct` 或 `--direct-bind` 同用）：

```bash
# 首次签发（HTTP-01 需要 80 端口可达）+ 启动直连 WSS 网关；证书写入 --tls-cert-dir（默认平台配置目录 direct-tls）
mz-lan-host --direct --bind 0.0.0.0:8080 --direct-bind 0.0.0.0:8443 \
  --tls-cert-dir ./direct-tls --acme-config acme.json
# Windows 被控端同理
mz-host --direct --password 123456 --tls-cert-dir <证书目录> --acme-config acme.json

# 不提供 --acme-config 时保持原有自签证书 + 客户端指纹固定（TOFU）
```

启动时若证书临近过期/损坏会先申请，并打印 `ACME 证书: 新签发/复用有效证书（域名 ...，剩余 N 天，目录 ...）`；随后后台续期任务按 `renewal_check_secs` 检查，`mz-lan` 网关检测到文件变化后热重载 TLS 配置（默认 30 秒），新连接生效。

> 说明：Linux 被控端（`mz-linux-host`）目前仍为明文 `ws://` 局域网模式，直连 WSS 入口与 ACME 接入随后续任务补齐；`mz-acme` 可在任意平台独立运行。

## 安全说明

- ACME 账户密钥、证书私钥均为本地文件（Unix 0600；Windows 依赖用户目录 ACL），不进入配置、日志或错误消息；`Debug` 隐藏私钥。
- ACME 请求经 HTTPS（rustls + 系统信任库）发送，JWS 使用 ES256；`badNonce` 自动刷新重试；订单/授权状态异常或超时立即失败并清理 HTTP-01 token。
- HTTP-01 响应器仅对当前 token 返回 keyAuthorization，其余路径 404；签发完成（成功或失败）后移除 token。
- 客户端解析并校验返回证书 PEM 的有效期；证书链完整写入 `direct-cert.pem` 供 TLS 握手发送。

## 测试与验证

- 单元测试 6 项：配置校验/规范化、HTTP-01 服务与 404、账户密钥 PEM 往返与 JWS ES256 验签、POST-as-GET 空 payload、PEM 解码错误。
- 集成测试 5 项（`tests/acme_flow.rs`，本地模拟 ACME CA，不依赖外网）：
  1. `issues_chain_reuses_valid_certificate_and_persists_account`：完整 JWS 验签（mock CA 使用 `UnparsedPublicKey` 逐请求验证）、HTTP-01 质询（mock CA 实际 GET 客户端响应器校验 `token.thumbprint`）、CSR 解析并由 mock CA 签发（叶证书+中间证书链）；校验账户/证书/私钥文件 0600、2 张证书链可构造 rustls ServerConfig；第二次直接复用且零 ACME 请求。
  2. `renews_certificate_within_renew_window_and_reuses_account_key`：10 天有效期 + 30 天续期窗口 → 第二次重新签发、生成新证书私钥，但复用账户密钥（`new_accounts=1`、`certs_issued=2`）。
  3. `existing_corrupt_certificate_triggers_reissue`：损坏证书文件触发重新签发。
  4. `cli_validate_prints_summary_without_secrets`：CLI 输出摘要且不含私钥。
  5. `certificate_not_after_parses_generated_certificate`：X.509 有效期解析与剩余天数。
- `mz-lan` 测试：`tls::tests::acme_style_certificate_chain_is_loaded_for_tls_server`（证书链加载与 rustls 配置）；`gateway::tests::reloads_certificate_files_for_new_tls_connections`（写入新证书/私钥后 30ms 检测周期内热重载，新指纹连接成功、旧指纹握手失败）。
- Windows 与 Debian 均通过上述测试；`cargo deny check licenses advisories bans` 与 `cargo audit`（374 个依赖）0 漏洞通过；详见 `docs/screenshots/acme/verification.txt`。

## 当前限制

- 真实 Let's Encrypt 生产签发需要公网可解析域名与 80 端口入站；当前环境无用户域名/账号（T0.4 待确认），因此以本地模拟 ACME CA 完成协议级端到端验证；获得域名后可直接用 `mz-acme issue` / `mz-lan-host --acme-config` 验证真实签发。
- 仅实现 HTTP-01（不依赖 443 独立端口）；DNS-01、TLS-ALPN-01 与通配符证书未实现。
- 证书热重载为文件轮询（30 秒周期）；无 ACME EAB（外部账户绑定）与多证书自动选择。
- `mz-win-core`/Windows 主机集成与 `mz-lan` 一致使用 `--acme-config`；Linux 被控端直连 WSS + ACME 接入待补齐。
