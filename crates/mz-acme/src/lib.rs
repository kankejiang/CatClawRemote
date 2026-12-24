//! 猫爪远程 ACME v2（RFC 8555）证书签发与续期（T1.8）。
//!
//! - [`config`]：ACME 配置 JSON（目录 URL、域名、联系邮箱、HTTP-01 绑定地址、续期阈值）；
//! - [`jws`]：ES256 / P-256 账户密钥、JWK thumbprint 与 flattened JWS；
//! - [`http01`]：HTTP-01 质询响应服务器（`/.well-known/acme-challenge/<token>`）；
//! - [`client`]：newAccount / newOrder / HTTP-01 授权 / finalize / 证书下载；
//! - [`manager`]：账户状态持久化（密钥文件 0600）、已有证书有效期检查与续期、后台续期循环。
//!
//! 签发得到的 `direct-cert.pem`（叶证书 + 中间证书链）与 `direct-key.pem` 与直连 WSS 网关
//! 现有 TOFU 证书目录格式兼容（`mz-lan` 会在文件变化后热重载 TLS 配置）；HTTP-01 需要域名
//! A/AAAA 指向本机且 80 端口可达。

pub mod client;
pub mod config;
pub mod http01;
pub mod jws;
pub mod manager;

pub use client::{build_http_client, AcmeClient, IssuedCertificate};
pub use config::{
    AcmeConfig, DEFAULT_HTTP_CHALLENGE_BIND, DEFAULT_POLL_INTERVAL_MS, DEFAULT_POLL_TIMEOUT_SECS,
    DEFAULT_RENEWAL_CHECK_SECS, DEFAULT_RENEW_BEFORE_DAYS, LETSENCRYPT_DIRECTORY_URL,
};
pub use http01::Http01Responder;
pub use jws::AccountKey;
pub use manager::{
    certificate_not_after, days_remaining, ensure_certificate, ensure_certificate_with_responder,
    run_renewal_loop, EnsureResult, ACCOUNT_STATE_FILE, CERT_FILE_NAME, KEY_FILE_NAME,
};
