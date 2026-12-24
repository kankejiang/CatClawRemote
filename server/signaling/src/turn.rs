//! TURN 短期凭证。
//!
//! 当前实现 coturn `use-auth-secret`（静态认证密钥）REST 格式：
//! - `username = <过期 Unix 秒>:<会话标识>`
//! - `credential = base64(HMAC-SHA1(shared_secret, username))`
//!
//! 也支持直接配置静态用户名/密码（用于外部预签发的 TURN 凭证，例如 Cloudflare Realtime TURN）。
//! 相关环境变量：`TURN_URLS`、`TURN_SHARED_SECRET`、`TURN_USERNAME`、`TURN_CREDENTIAL`、`TURN_TTL_SECS`。

use base64::Engine as _;
use hmac::{Hmac, Mac};
use mz_core::{IceServer, TurnCredentialsPayload};
use sha1::Sha1;

/// TURN 配置（由环境变量读取，或测试中直接构造）。
#[derive(Clone, PartialEq, Eq)]
pub struct TurnConfig {
    pub urls: Vec<String>,
    pub shared_secret: Option<String>,
    pub static_username: Option<String>,
    pub static_credential: Option<String>,
    pub ttl_secs: u64,
}

impl std::fmt::Debug for TurnConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redact = |value: &Option<String>| value.as_ref().map(|_| mz_core::REDACTED_SECRET);
        f.debug_struct("TurnConfig")
            .field("urls", &self.urls)
            .field("shared_secret", &redact(&self.shared_secret))
            .field("static_username", &self.static_username)
            .field("static_credential", &redact(&self.static_credential))
            .field("ttl_secs", &self.ttl_secs)
            .finish()
    }
}

impl TurnConfig {
    /// 从环境变量读取 TURN 配置；未配置 `TURN_URLS` 时返回 `None`。
    pub fn from_env() -> Option<Self> {
        let urls = parse_urls(std::env::var("TURN_URLS").ok()?);
        if urls.is_empty() {
            return None;
        }
        let shared_secret = non_empty_env("TURN_SHARED_SECRET");
        let static_username = non_empty_env("TURN_USERNAME");
        let static_credential = non_empty_env("TURN_CREDENTIAL");
        if shared_secret.is_none() && (static_username.is_none() || static_credential.is_none()) {
            tracing::warn!(
                "TURN_URLS is set but neither TURN_SHARED_SECRET nor TURN_USERNAME/TURN_CREDENTIAL is configured; TURN disabled"
            );
            return None;
        }
        let ttl_secs = std::env::var("TURN_TTL_SECS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(600);
        Some(Self {
            urls,
            shared_secret,
            static_username,
            static_credential,
            ttl_secs,
        })
    }

    /// 为指定会话标识生成一组短期凭证。
    pub fn credentials(&self, identity: &str, now_unix: u64) -> Option<TurnCredentialsPayload> {
        if let Some(secret) = &self.shared_secret {
            let expires_at = now_unix.saturating_add(self.ttl_secs);
            let username = format!("{expires_at}:{identity}");
            let credential = coturn_rest_credential(secret, &username)?;
            return Some(TurnCredentialsPayload {
                urls: self.urls.clone(),
                username,
                credential,
                ttl_sec: self.ttl_secs,
            });
        }
        match (&self.static_username, &self.static_credential) {
            (Some(username), Some(credential)) => Some(TurnCredentialsPayload {
                urls: self.urls.clone(),
                username: username.clone(),
                credential: credential.clone(),
                ttl_sec: self.ttl_secs,
            }),
            _ => None,
        }
    }

    /// 生成可直接放入 `session_started.ice_servers` 的 TURN 配置。
    pub fn ice_server(&self, identity: &str, now_unix: u64) -> Option<IceServer> {
        let credentials = self.credentials(identity, now_unix)?;
        Some(IceServer {
            urls: credentials.urls,
            username: Some(credentials.username),
            credential: Some(credentials.credential),
        })
    }
}

fn parse_urls(raw: String) -> Vec<String> {
    raw.split(',')
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// 计算 coturn REST 凭证：`base64(HMAC-SHA1(secret, username))`。
pub fn coturn_rest_credential(secret: &str, username: &str) -> Option<String> {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(username.as_bytes());
    let digest = mac.finalize().into_bytes();
    Some(base64::engine::general_purpose::STANDARD.encode(digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_config_debug_redacts_secrets() {
        let config = TurnConfig {
            urls: vec!["turn:turn.example.com:3478?transport=udp".to_string()],
            shared_secret: Some("super-secret-value".to_string()),
            static_username: Some("turn-user".to_string()),
            static_credential: Some("static-credential-value".to_string()),
            ttl_secs: 600,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("super-secret-value"));
        assert!(!debug.contains("static-credential-value"));
        assert!(debug.contains(mz_core::REDACTED_SECRET));
        assert!(debug.contains("turn-user"));
    }

    #[test]
    fn rfc2202_hmac_sha1_vector() {
        let credential = coturn_rest_credential("Jefe", "what do ya want for nothing?")
            .expect("hmac should succeed");
        assert_eq!(credential, "7/zfauXrL6LSdBbV8YTfnCWafHk=");
    }

    #[test]
    fn shared_secret_credentials_expire_and_match_hmac() {
        let config = TurnConfig {
            urls: vec!["turn:turn.example.com:3478?transport=udp".to_string()],
            shared_secret: Some("secret".to_string()),
            static_username: None,
            static_credential: None,
            ttl_secs: 600,
        };
        let credentials = config.credentials("sess-1", 1_800_000_000).unwrap();
        assert_eq!(credentials.username, "1800000600:sess-1");
        assert_eq!(
            credentials.credential,
            coturn_rest_credential("secret", "1800000600:sess-1").unwrap()
        );
        assert_eq!(credentials.ttl_sec, 600);
        assert_eq!(credentials.urls, config.urls);

        let ice_server = config.ice_server("sess-1", 1_800_000_000).unwrap();
        assert_eq!(ice_server.username.as_deref(), Some("1800000600:sess-1"));
        assert!(ice_server.credential.is_some());
    }

    #[test]
    fn static_credentials_are_used_without_secret() {
        let config = TurnConfig {
            urls: vec!["turns:turn.example.com:5349?transport=tcp".to_string()],
            shared_secret: None,
            static_username: Some("cf-user".to_string()),
            static_credential: Some("cf-pass".to_string()),
            ttl_secs: 300,
        };
        let credentials = config.credentials("ignored", 42).unwrap();
        assert_eq!(credentials.username, "cf-user");
        assert_eq!(credentials.credential, "cf-pass");
        assert_eq!(credentials.ttl_sec, 300);
    }

    #[test]
    fn missing_credentials_returns_none() {
        let config = TurnConfig {
            urls: vec!["turn:turn.example.com:3478".to_string()],
            shared_secret: None,
            static_username: Some("only-user".to_string()),
            static_credential: None,
            ttl_secs: 300,
        };
        assert!(config.credentials("sess-1", 42).is_none());
        assert!(config.ice_server("sess-1", 42).is_none());
    }
}
