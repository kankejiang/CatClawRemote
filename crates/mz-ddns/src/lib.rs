//! 猫爪远程 DDNS 更新器（T3.11）。
//!
//! - [`stun`]：RFC 5389 STUN Binding 探测公网 IPv4/IPv6；
//! - [`config`]：JSON 配置、TTL 60–120 秒校验、默认路径与凭证名称；
//! - [`secret`]：Windows DPAPI 加密凭证文件 / Linux 0600 文件 / 测试内存存储；
//! - [`provider`]：Cloudflare DNS API（自动发现 A/AAAA 记录、变化才写入）、DuckDNS、RFC 2136（TSIG）；
//! - [`state`]：最近成功地址持久化，重启后不重复更新；
//! - [`updater`]：探测 → 比较 → 更新 → 保存，失败指数退避（30s 起、封顶 15 分钟），本地出口变化触发重检。
//!
//! 配置文件中不保存明文 Token/密钥；日志与错误消息不包含凭证。

pub mod config;
pub mod provider;
pub mod secret;
pub mod state;
pub mod stun;
pub mod updater;

pub use config::{DdnsConfig, DdnsProviderKind};
pub use provider::{AddressUpdate, Provider, ProviderOutcome};
#[cfg(windows)]
pub use secret::DpapiSecretStore;
pub use secret::{
    default_secret_store, default_secrets_path, secret_store_at, DefaultSecretStore,
    FileSecretStore, MemorySecretStore, SecretStore,
};
pub use state::DdnsState;
pub use stun::{probe_dual_stack, probe_public_ip, DualStackProbe, IpFamily, StunProbeConfig};
pub use updater::{backoff_delay, run_loop, CheckOutcome, DdnsUpdater};
