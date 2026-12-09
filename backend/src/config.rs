//! Configuration from environment variables (never hard-coded secrets).

use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: String,
    /// Browser origins allowed to make state-changing requests (CSRF) and CORS.
    pub allowed_origins: Vec<String>,
    /// Public website URL (links in emails).
    pub site_url: String,
    /// Public base URL at which THIS API is reachable (used for iCal export links).
    pub public_api_url: String,
    pub cookie_secure: bool,
    pub session_ttl: Duration,
    /// Header carrying the real client IP (set by your edge), e.g. "fly-client-ip" or "x-forwarded-for".
    pub client_ip_header: Option<String>,
    pub sync_interval: Duration,
    pub resend_api_key: Option<String>,
    pub email_from: Option<String>,
    pub db_max_connections: u32,
}

fn env(k: &str) -> Option<String> {
    std::env::var(k)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let site_url = env("SITE_URL").unwrap_or_else(|| "http://localhost:3000".into());
        let mut allowed: Vec<String> = env("ALLOWED_ORIGINS")
            .map(|s| {
                s.split(',')
                    .map(|o| o.trim().trim_end_matches('/').to_string())
                    .filter(|o| !o.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let site_origin = site_url.trim_end_matches('/').to_string();
        if !allowed.contains(&site_origin) {
            allowed.push(site_origin);
        }
        let port = env("PORT").unwrap_or_else(|| "8080".into());
        Ok(Config {
            database_url: env("DATABASE_URL")
                .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is not set"))?,
            bind_addr: env("BIND_ADDR").unwrap_or_else(|| format!("0.0.0.0:{port}")),
            allowed_origins: allowed,
            public_api_url: env("PUBLIC_API_URL").unwrap_or_else(|| site_url.clone()),
            site_url,
            cookie_secure: env("COOKIE_SECURE")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true),
            session_ttl: Duration::from_secs(
                env("SESSION_TTL_HOURS")
                    .and_then(|h| h.parse::<u64>().ok())
                    .unwrap_or(8)
                    * 3600,
            ),
            client_ip_header: env("CLIENT_IP_HEADER").map(|h| h.to_ascii_lowercase()),
            sync_interval: Duration::from_secs(
                env("SYNC_INTERVAL_MINUTES")
                    .and_then(|m| m.parse::<u64>().ok())
                    .unwrap_or(30)
                    .max(5)
                    * 60,
            ),
            resend_api_key: env("RESEND_API_KEY"),
            email_from: env("EMAIL_FROM"),
            db_max_connections: env("DB_MAX_CONNECTIONS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(10),
        })
    }

    /// Minimal config for tests.
    pub fn for_tests(database_url: &str) -> Self {
        Config {
            database_url: database_url.into(),
            bind_addr: "127.0.0.1:0".into(),
            allowed_origins: vec!["http://localhost:3000".into()],
            site_url: "http://localhost:3000".into(),
            public_api_url: "http://localhost:8080".into(),
            cookie_secure: false,
            session_ttl: Duration::from_secs(3600),
            client_ip_header: None,
            sync_interval: Duration::from_secs(3600),
            resend_api_key: None,
            email_from: None,
            db_max_connections: 5,
        }
    }
}
