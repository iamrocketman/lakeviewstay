//! Authentication & authorisation.
//!  - Argon2id password hashes (hashing/verifying on the blocking pool).
//!  - Opaque random session tokens in an HttpOnly cookie; only SHA-256(token) is stored,
//!    so a database leak doesn't leak usable sessions. Deactivating a user or deleting the
//!    session revokes access immediately.
//!  - `AdminUser` extractor guards every admin route; `require_role` for ADMIN-only actions.

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use base64::Engine;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use std::sync::OnceLock;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub const SESSION_COOKIE: &str = "lakeviewstay_session";

pub async fn hash_password(password: String) -> AppResult<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("hash failed: {e}"))
    })
    .await
    .map_err(|e| anyhow::anyhow!(e))?
    .map_err(AppError::Other)
}

pub async fn verify_password(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || match PasswordHash::new(&hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    })
    .await
    .unwrap_or(false)
}

/// Hash used when the email doesn't exist, to keep response timing similar.
pub fn dummy_hash() -> &'static str {
    static H: OnceLock<String> = OnceLock::new();
    H.get_or_init(|| {
        Argon2::default()
            .hash_password(b"timing-equaliser-not-a-password")
            .unwrap()
            .to_string()
    })
}

pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn session_cookie(token: &str, max_age_secs: u64, secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie(secure: bool) -> String {
    session_cookie("", 0, secure)
}

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            (k == name && !v.is_empty()).then(|| v.to_string())
        })
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminUser {
    pub id: Uuid,
    pub email: String,
    pub name: Option<String>,
    /// ADMIN or STAFF
    pub role: String,
    #[serde(skip)]
    pub token_hash: String,
}

impl AdminUser {
    pub fn require_admin(&self) -> AppResult<()> {
        if self.role == "ADMIN" {
            Ok(())
        } else {
            Err(AppError::forbidden("Only administrators can do that"))
        }
    }
}

pub async fn user_from_token(pool: &PgPool, token: &str) -> AppResult<Option<AdminUser>> {
    let th = token_hash(token);
    let u: Option<AdminUser> = sqlx::query_as(
        "UPDATE sessions s SET last_seen_at = now()
           FROM users u
          WHERE s.token_hash = $1 AND s.user_id = u.id AND s.expires_at > now() AND u.is_active
         RETURNING u.id, u.email, u.name, u.role, s.token_hash",
    )
    .bind(&th)
    .fetch_optional(pool)
    .await?;
    Ok(u)
}

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = cookie_value(&parts.headers, SESSION_COOKIE)
            .or_else(|| {
                parts
                    .headers
                    .get(header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("Bearer "))
                    .map(String::from)
            })
            .ok_or_else(AppError::unauthorized)?;
        if token.len() > 200 {
            return Err(AppError::unauthorized());
        }
        user_from_token(&state.pool, &token)
            .await?
            .ok_or_else(AppError::unauthorized)
    }
}

pub async fn create_session(
    pool: &PgPool,
    user_id: Uuid,
    ttl: std::time::Duration,
    ip: Option<&str>,
    ua: Option<&str>,
) -> AppResult<String> {
    let token = new_token();
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, expires_at, ip, user_agent) VALUES ($1, $2, now() + make_interval(secs => $3), $4, $5)",
    )
    .bind(token_hash(&token))
    .bind(user_id)
    .bind(ttl.as_secs() as f64)
    .bind(ip)
    .bind(ua.map(|s| s.chars().take(300).collect::<String>()))
    .execute(pool)
    .await?;
    Ok(token)
}

/// Create or reset an administrator (CLI `create-admin`).
pub async fn upsert_admin(
    pool: &PgPool,
    email: &str,
    password: &str,
    name: Option<&str>,
) -> anyhow::Result<bool> {
    let email = email.trim().to_lowercase();
    if password.chars().count() < 12 {
        anyhow::bail!("password must be at least 12 characters");
    }
    if !email.contains('@') {
        anyhow::bail!("invalid email");
    }
    let hash = hash_password(password.to_string())
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let created: bool = sqlx::query_scalar(
        "INSERT INTO users (email, name, password_hash, role) VALUES ($1, $2, $3, 'ADMIN')
         ON CONFLICT (email) DO UPDATE SET password_hash = EXCLUDED.password_hash, is_active = TRUE
         RETURNING (xmax = 0)",
    )
    .bind(&email)
    .bind(name)
    .bind(hash)
    .fetch_one(pool)
    .await?;
    if !created {
        // password reset: revoke existing sessions
        sqlx::query("DELETE FROM sessions WHERE user_id = (SELECT id FROM users WHERE email = $1)")
            .bind(&email)
            .execute(pool)
            .await?;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn argon2_roundtrip() {
        let h = hash_password("correct horse battery".into()).await.unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password("correct horse battery".into(), h.clone()).await);
        assert!(!verify_password("wrong".into(), h).await);
        assert!(!verify_password("x".into(), "not-a-hash".into()).await);
    }

    #[test]
    fn cookies() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "a=1; lakeviewstay_session=tok123; b=2".parse().unwrap(),
        );
        assert_eq!(cookie_value(&h, SESSION_COOKIE).as_deref(), Some("tok123"));
        assert!(
            session_cookie("t", 10, true).contains("HttpOnly; SameSite=Lax; Max-Age=10; Secure")
        );
        assert_ne!(new_token(), new_token());
        assert_eq!(token_hash("x").len(), 64);
    }
}
