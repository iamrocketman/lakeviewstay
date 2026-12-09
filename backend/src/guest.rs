//! Guest (customer) accounts — separate from administrator auth in `auth.rs`.
//!  - Own tables (`guests`, `guest_sessions`, `guest_tokens`) and own cookie, so a guest
//!    session can never pass the `AdminUser` extractor.
//!  - Same primitives as admin auth: Argon2id hashes, opaque random tokens of which only the
//!    SHA-256 hash is stored.
//!  - Sessions are only created for guests whose email is verified, so `GuestUser` always
//!    represents someone who has proved they own the address.

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use std::time::Duration;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{cookie_value, new_token, token_hash};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub const GUEST_COOKIE: &str = "lakeviewstay_guest";
pub const GUEST_SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
pub const VERIFY_TTL: Duration = Duration::from_secs(24 * 3600);
pub const RESET_TTL: Duration = Duration::from_secs(3600);
pub const MIN_PASSWORD: usize = 10;

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GuestUser {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub phone: String,
    #[serde(skip)]
    pub token_hash: String,
}

pub fn guest_cookie(token: &str, max_age_secs: u64, secure: bool) -> String {
    format!(
        "{GUEST_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_guest_cookie(secure: bool) -> String {
    guest_cookie("", 0, secure)
}

async fn guest_from_headers(pool: &PgPool, headers: &HeaderMap) -> AppResult<Option<GuestUser>> {
    let Some(token) = cookie_value(headers, GUEST_COOKIE) else {
        return Ok(None);
    };
    if token.len() > 200 {
        return Ok(None);
    }
    Ok(sqlx::query_as(
        "UPDATE guest_sessions s SET last_seen_at = now()
           FROM guests g
          WHERE s.token_hash = $1 AND s.guest_id = g.id AND s.expires_at > now() AND g.email_verified_at IS NOT NULL
         RETURNING g.id, g.email, g.name, g.phone, s.token_hash",
    )
    .bind(token_hash(&token))
    .fetch_optional(pool)
    .await?)
}

impl FromRequestParts<AppState> for GuestUser {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        guest_from_headers(&state.pool, &parts.headers)
            .await?
            .ok_or_else(AppError::unauthorized)
    }
}

/// `Option<GuestUser>`: signed-in guest if any (never rejects for a missing/expired cookie).
impl OptionalFromRequestParts<AppState> for GuestUser {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Option<Self>, Self::Rejection> {
        guest_from_headers(&state.pool, &parts.headers).await
    }
}

pub async fn create_guest_session(
    pool: &PgPool,
    guest_id: Uuid,
    ip: Option<&str>,
    ua: Option<&str>,
) -> AppResult<String> {
    let token = new_token();
    sqlx::query(
        "INSERT INTO guest_sessions (token_hash, guest_id, expires_at, ip, user_agent) VALUES ($1, $2, now() + make_interval(secs => $3), $4, $5)",
    )
    .bind(token_hash(&token))
    .bind(guest_id)
    .bind(GUEST_SESSION_TTL.as_secs() as f64)
    .bind(ip)
    .bind(ua.map(|s| s.chars().take(300).collect::<String>()))
    .execute(pool)
    .await?;
    Ok(token)
}

/// Issue a single-use email token (VERIFY or RESET); earlier unused tokens of the same
/// purpose are invalidated so only the latest link works.
pub async fn issue_token(
    pool: &PgPool,
    guest_id: Uuid,
    purpose: &str,
    ttl: Duration,
) -> AppResult<String> {
    let token = new_token();
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM guest_tokens WHERE guest_id = $1 AND purpose = $2")
        .bind(guest_id)
        .bind(purpose)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO guest_tokens (token_hash, guest_id, purpose, expires_at) VALUES ($1, $2, $3, now() + make_interval(secs => $4))")
        .bind(token_hash(&token))
        .bind(guest_id)
        .bind(purpose)
        .bind(ttl.as_secs() as f64)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(token)
}

/// The guest a still-valid token belongs to, without using it up.
pub async fn peek_token(pool: &PgPool, token: &str, purpose: &str) -> AppResult<Option<Uuid>> {
    if token.is_empty() || token.len() > 200 {
        return Ok(None);
    }
    Ok(sqlx::query_scalar("SELECT guest_id FROM guest_tokens WHERE token_hash = $1 AND purpose = $2 AND used_at IS NULL AND expires_at > now()")
        .bind(token_hash(token))
        .bind(purpose)
        .fetch_optional(pool)
        .await?)
}

/// Mark a token used and return its guest, or None if unknown, used, expired or the wrong kind.
pub async fn consume_token(pool: &PgPool, token: &str, purpose: &str) -> AppResult<Option<Uuid>> {
    if token.is_empty() || token.len() > 200 {
        return Ok(None);
    }
    Ok(sqlx::query_scalar(
        "UPDATE guest_tokens SET used_at = now()
          WHERE token_hash = $1 AND purpose = $2 AND used_at IS NULL AND expires_at > now()
         RETURNING guest_id",
    )
    .bind(token_hash(token))
    .bind(purpose)
    .fetch_optional(pool)
    .await?)
}
