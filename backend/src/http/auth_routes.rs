use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::util::{self, ApiJson};
use crate::auth::{self, AdminUser};
use crate::error::{AppError, AppResult};
use crate::security::{audit, rate_limit};
use crate::state::AppState;

#[derive(Deserialize, ToSchema)]
pub struct LoginBody {
    pub email: String,
    pub password: String,
}

/// Sign in. Sets an HttpOnly session cookie.
#[utoipa::path(post, path = "/api/auth/login", tag = "auth", request_body = LoginBody,
    responses((status = 200, body = AdminUser), (status = 401, body = crate::error::ErrorBody), (status = 429, body = crate::error::ErrorBody)))]
pub async fn login(
    State(s): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<LoginBody>,
) -> AppResult<Response> {
    let ip = util::ip(&headers, &s);
    let email = body.email.trim().to_lowercase();
    if email.len() > 200 || body.password.len() > 200 {
        return Err(AppError::unauthorized());
    }
    // Brute-force protection: 10 attempts / 15 min per email and per IP.
    let mut keys = vec![format!("login:email:{email}")];
    if let Some(ip) = &ip {
        keys.push(format!("login:ip:{ip}"));
    }
    for key in keys {
        if !rate_limit(&s.pool, &key, 10, 900).await? {
            return Err(AppError::too_many(
                "Too many sign-in attempts. Please wait 15 minutes.",
            ));
        }
    }
    let row: Option<(Uuid, String, Option<String>, String, String, bool)> = sqlx::query_as(
        "SELECT id, email, name, role, password_hash, is_active FROM users WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&s.pool)
    .await?;
    let hash = row
        .as_ref()
        .map(|r| r.4.clone())
        .unwrap_or_else(|| auth::dummy_hash().to_string());
    let ok = auth::verify_password(body.password, hash).await;
    let Some((id, email, name, role, _, active)) = row.filter(|_| ok) else {
        audit(
            &s.pool,
            None,
            "auth.login_failed",
            "User",
            None,
            Some(serde_json::json!({"email": email})),
            ip.as_deref(),
        )
        .await;
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            "INVALID_CREDENTIALS",
            "Incorrect email or password",
        ));
    };
    if !active {
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            "INVALID_CREDENTIALS",
            "Incorrect email or password",
        ));
    }
    let token = auth::create_session(
        &s.pool,
        id,
        s.config.session_ttl,
        ip.as_deref(),
        util::user_agent(&headers).as_deref(),
    )
    .await?;
    sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
        .bind(id)
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(id),
        "auth.login",
        "User",
        Some(id.to_string()),
        None,
        ip.as_deref(),
    )
    .await;
    let user = AdminUser {
        id,
        email,
        name,
        role,
        token_hash: String::new(),
    };
    Ok((
        [(
            header::SET_COOKIE,
            auth::session_cookie(
                &token,
                s.config.session_ttl.as_secs(),
                s.config.cookie_secure,
            ),
        )],
        Json(user),
    )
        .into_response())
}

#[utoipa::path(post, path = "/api/auth/logout", tag = "auth", responses((status = 204)))]
pub async fn logout(State(s): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(tok) = auth::cookie_value(&headers, auth::SESSION_COOKIE) {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(auth::token_hash(&tok))
            .execute(&s.pool)
            .await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            auth::clear_cookie(s.config.cookie_secure),
        )],
    )
        .into_response())
}

#[utoipa::path(get, path = "/api/auth/me", tag = "auth", responses((status = 200, body = AdminUser), (status = 401, body = crate::error::ErrorBody)))]
pub async fn me(user: AdminUser) -> Json<AdminUser> {
    Json(user)
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangePasswordBody {
    pub current_password: String,
    pub new_password: String,
}

/// Change own password; signs out all other sessions.
#[utoipa::path(post, path = "/api/auth/password", tag = "auth", request_body = ChangePasswordBody, responses((status = 204), (status = 422, body = crate::error::ErrorBody)))]
pub async fn change_password(
    State(s): State<AppState>,
    user: AdminUser,
    ApiJson(body): ApiJson<ChangePasswordBody>,
) -> AppResult<StatusCode> {
    if body.new_password.chars().count() < 12 || body.new_password.len() > 200 {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_FAILED",
            "New password must be at least 12 characters",
        )
        .with_field("newPassword"));
    }
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&s.pool)
        .await?;
    if !auth::verify_password(body.current_password, hash).await {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_FAILED",
            "Current password is incorrect",
        )
        .with_field("currentPassword"));
    }
    let new_hash = auth::hash_password(body.new_password).await?;
    let mut tx = s.pool.begin().await?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(user.id)
        .bind(new_hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2")
        .bind(user.id)
        .bind(&user.token_hash)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit(
        &s.pool,
        Some(user.id),
        "auth.password_changed",
        "User",
        Some(user.id.to_string()),
        None,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
