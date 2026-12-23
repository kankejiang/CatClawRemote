# ADR-0002：IPv4/IPv6 双栈、域名直连与客户端 DDNS

- 状态：已接受
- 日期：2026-12-23
- 关联：[ADR-0001](0001-architecture-decisions.md) · [总体架构](../architecture.md) · [协议草案](../protocol.md)

## 背景

- 国内宽带 IPv6 普及率已较高，但用户环境混合：纯 IPv4、IPv4/IPv6 双栈、IPv6-only（如某些 4G/5G 接入）并存。
- 部分用户已有域名/DDNS，期望绕过信令服务器，直接用域名访问自己的电脑；也有用户希望客户端内置 DDNS 更新，不再依赖路由器或第三方客户端。
- 现有模式 A（设备码 + Cloudflare Tunnel 信令）不依赖公网 IP，但无法满足“用域名直连”的需求。

## 决策

### 1. IPv4/IPv6 双栈

- ICE 同时收集并交换 host / srflx / relay 的 IPv4 与 IPv6 candidate；不人为关闭某一族。
- 信令 WebSocket、直连网关等 TCP/TLS 连接使用 Happy Eyeballs v2（RFC 8305）：同时查 A + AAAA，IPv6 优先，50ms 解析延迟、250ms 连接尝试间隔，先成功者胜出。
- 纯 IPv4 ↔ 纯 IPv6 无法直接通信，由**双栈 TURN**（同时监听 v4/v6、域名有 A + AAAA）或 NAT64/DNS64 兜底。
- 默认排除 IPv6 链路本地地址（`fe80::`）候选；IPv6 全局地址与 ULA 正常参与。

### 2. 域名直连（模式 B，可选）

- 被控端可开启“允许直连”：启动内置 WSS 直连网关（默认 `:8443`，TLS 必须启用），复用 `docs/protocol.md` 的同一套信令消息，`hello.mode = "direct"`。
- 主控端输入域名或 IP，解析 A/AAAA 后按 Happy Eyeballs 连接直连网关；认证仍是一次性密码 + 被控端确认 + SAS 码。
- TLS 证书：优先 ACME（Let's Encrypt）；自签名时 TOFU + 指纹确认。
- 该模式默认关闭，仅按需在防火墙放行端口；不改变模式 A 的“零入站端口”默认。

### 3. 客户端 DDNS 解析与更新

明确区分两件事：

| 能力 | 负责端 | 实现 |
| --- | --- | --- |
| 解析域名拿最新 A/AAAA | 主控端 | `hickory-resolver`（MIT/Apache-2.0），TTL 缓存，连接时按需强制刷新，可选 DoH；不依赖系统 DNS 缓存 |
| 公网 IP 变化时更新 DNS | 被控端（可选） | STUN 探测公网 IPv4 与 IPv6；变化才更新；支持 Cloudflare DNS API（A/AAAA）、DuckDNS、RFC 2136；凭证存 Windows Credential Manager |

- 更新触发：启动、网络切换、每 5 分钟检查；TTL 60–120 秒；失败指数退避。
- IPv6 前缀/隐私地址变化会导致 AAAA 失效：更新器使用稳定的接口标识，网络切换时立即重探。

## 理由

- WebRTC ICE 天然支持多地址族候选，不需要自定义“双栈协议”；主要工作量在候选收集、直连网关与 DNS 解析器。
- 域名直连满足已有 DDNS/公网 IP 用户，且不强制所有人暴露端口，安全边界清晰。
- 客户端内置解析器可以解决系统 DNS 缓存陈旧、运营商 DNS 污染/劫持导致的“DDNS 已更新但连不上”。

## 后果

### 正面

- IPv4-only、IPv6-only、双栈用户都能连接；同域名无需切换配置。
- 无公网 IP 仍可用模式 A；有 IPv6/域名可直连，减少对 Cloudflare 与 TURN 的依赖。
- 不引入 GPL/AGPL：`hickory-resolver` 为 MIT/Apache-2.0，Android 用 OkHttp 自带 DNS + 可替换的 Dns 实现。

### 负面与缓解

| 风险 | 缓解 |
| --- | --- |
| 双栈 TURN 成本/部署复杂 | P0 先测单栈 + Cloudflare TURN；国内 Beta 自建双栈 coturn |
| 纯 v4 ↔ 纯 v6 无法直连 | 文档明确需双栈 TURN；测试矩阵覆盖并通过中继验证 |
| 直连网关暴露端口被扫描/爆破 | 默认关闭；仅放行单端口；限流、密码退避、被控确认、SAS 码、TLS |
| DDNS API Token 泄露 | Windows Credential Manager/DPAPI 存储；最小权限 Token；日志脱敏 |
| IPv6 隐私地址/前缀变化导致 AAAA 过期 | 更新器网络切换即探测；TTL 60–120 秒；客户端连接失败强制重解析 |
| DNS 解析慢或污染 | 可选 DoH；并发 A/AAAA；连接失败重试并刷新缓存 |
| 自签名证书中间人 | 首次 TOFU 展示指纹，后续固定；推荐 ACME 正式证书 |