//! Guest account endpoints (`/api/account/*`): sign-up with email verification, sign-in,
//! password reset, profile, and the guest's own bookings.
//!
//! Which bookings belong to a guest: those made while signed in (`guest_id`) plus any with the
//! guest's email. Only verified guests have sessions, and verifying needs both the emailed link
//! and the account password, so registering someone else's address never reveals their
//! bookings (the real owner takes the address back with "forgot password").

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::util::{self, ApiJson, Errors};
use crate::auth;
use crate::booking::service::Booking;
use crate::error::{AppError, AppResult};
use crate::guest::{self, GuestUser, MIN_PASSWORD, RESET_TTL, VERIFY_TTL};
use crate::security::{audit, enforce};
use crate::state::AppState;

#[derive(Serialize, ToSchema)]
pub struct MessageDto {
    pub message: String,
}

fn accepted(msg: &str) -> (StatusCode, Json<MessageDto>) {
    (
        StatusCode::ACCEPTED,
        Json(MessageDto {
            message: msg.to_string(),
        }),
    )
}

fn password(e: &mut Errors, field: &str, v: &str) {
    let n = v.chars().count();
    if n < MIN_PASSWORD {
        e.add(field, format!("Use at least {MIN_PASSWORD} characters"));
    } else if v.len() > 200 {
        e.add(field, "Must be at most 200 characters");
    }
}

fn opt_phone(e: &mut Errors, field: &str, v: &Option<String>) -> String {
    match v.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => util::phone(e, field, p),
        None => String::new(),
    }
}

fn signed_in(s: &AppState, token: &str, g: GuestUser) -> Response {
    (
        [(
            header::SET_COOKIE,
            guest::guest_cookie(
                token,
                guest::GUEST_SESSION_TTL.as_secs(),
                s.config.cookie_secure,
            ),
        )],
        Json(g),
    )
        .into_response()
}

async fn load_guest(s: &AppState, id: Uuid) -> AppResult<GuestUser> {
    Ok(
        sqlx::query_as("SELECT id, email, name, phone, '' AS token_hash FROM guests WHERE id = $1")
            .bind(id)
            .fetch_one(&s.pool)
            .await?,
    )
}

fn invalid_link() -> AppError {
    AppError::new(
        StatusCode::BAD_REQUEST,
        "INVALID_TOKEN",
        "This link is invalid or has expired. Please request a new one.",
    )
}

// ------------------------------------------------------------------ sign-up & verification

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignupBody {
    pub name: String,
    pub email: String,
    pub phone: Option<String>,
    pub password: String,
}

/// Create an account. Always answers the same way (no account enumeration); the email holds
/// the verification link (or, for an existing verified account, a sign-in reminder).
#[utoipa::path(post, path = "/api/account/signup", operation_id = "account_post_signup", tag = "account", request_body = SignupBody,
    responses((status = 202, body = MessageDto), (status = 422, body = crate::error::ErrorBody), (status = 429, body = crate::error::ErrorBody)))]
pub async fn signup(
    State(s): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<SignupBody>,
) -> AppResult<(StatusCode, Json<MessageDto>)> {
    let ip = util::ip(&headers, &s);
    if let Some(ip) = &ip {
        enforce(
            &s.pool,
            &format!("guest:signup:ip:{ip}"),
            10,
            3600,
            "Too many sign-ups from your network. Please try again later.",
        )
        .await?;
    }
    let mut e = Errors::default();
    let name = util::text(&mut e, "name", &body.name, 2, 120);
    let email = util::email(&mut e, "email", &body.email);
    let phone = opt_phone(&mut e, "phone", &body.phone);
    password(&mut e, "password", &body.password);
    e.finish()?;
    enforce(&s.pool, &format!("guest:signup:email:{email}"), 3, 3600, "We've already sent several emails to this address. Please check your inbox or try again later.").await?;

    let hash = auth::hash_password(body.password).await?;
    let existing: Option<(Uuid, String, bool)> = sqlx::query_as(
        "SELECT id, name, email_verified_at IS NOT NULL FROM guests WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&s.pool)
    .await?;
    let (pool, mailer) = (s.pool.clone(), s.mailer.clone());
    match existing {
        Some((_, existing_name, true)) => {
            tokio::spawn(async move {
                crate::notify::guest_already_registered(&mailer, &email, &existing_name).await
            });
        }
        Some((id, _, false)) => {
            // Nobody has proved they own this address yet: the latest sign-up wins.
            sqlx::query("UPDATE guests SET name = $2, phone = $3, password_hash = $4, updated_at = now() WHERE id = $1")
                .bind(id)
                .bind(&name)
                .bind(&phone)
                .bind(&hash)
                .execute(&s.pool)
                .await?;
            let token = guest::issue_token(&s.pool, id, "VERIFY", VERIFY_TTL).await?;
            tokio::spawn(async move {
                crate::notify::guest_verify_email(&mailer, &email, &name, &token).await
            });
        }
        None => {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO guests (email, name, phone, password_hash) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (email) DO UPDATE SET updated_at = now() RETURNING id",
            )
            .bind(&email)
            .bind(&name)
            .bind(&phone)
            .bind(&hash)
            .fetch_one(&s.pool)
            .await?;
            let token = guest::issue_token(&s.pool, id, "VERIFY", VERIFY_TTL).await?;
            audit(
                &pool,
                None,
                "guest.signup",
                "Guest",
                Some(id.to_string()),
                None,
                ip.as_deref(),
            )
            .await;
            tokio::spawn(async move {
                crate::notify::guest_verify_email(&mailer, &email, &name, &token).await
            });
        }
    }
    Ok(accepted(
        "Check your email for a link to confirm your address.",
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct VerifyBody {
    pub token: String,
    /// The password chosen at sign-up. Required so that whoever confirms the inbox also owns
    /// the password: otherwise someone could sign up with another person's email, wait for
    /// them to click the link, and then sign in with their own password.
    pub password: String,
}

/// Confirm the email address from the link (with the account password), and sign in.
#[utoipa::path(post, path = "/api/account/verify", operation_id = "account_post_verify", tag = "account", request_body = VerifyBody,
    responses((status = 200, body = GuestUser), (status = 400, body = crate::error::ErrorBody), (status = 401, description = "Wrong password; the link stays valid", body = crate::error::ErrorBody), (status = 429, body = crate::error::ErrorBody)))]
pub async fn verify(
    State(s): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<VerifyBody>,
) -> AppResult<Response> {
    let ip = util::ip(&headers, &s);
    if let Some(ip) = &ip {
        enforce(
            &s.pool,
            &format!("guest:verify:ip:{ip}"),
            20,
            900,
            "Too many attempts. Please wait 15 minutes.",
        )
        .await?;
    }
    let token = body.token.trim();
    let id = guest::peek_token(&s.pool, token, "VERIFY")
        .await?
        .ok_or_else(invalid_link)?;
    enforce(
        &s.pool,
        &format!("guest:verify:guest:{id}"),
        10,
        900,
        "Too many attempts. Please wait 15 minutes.",
    )
    .await?;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM guests WHERE id = $1")
        .bind(id)
        .fetch_one(&s.pool)
        .await?;
    if body.password.len() > 200 || !auth::verify_password(body.password, hash).await {
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            "INVALID_CREDENTIALS",
            "That isn't the password chosen for this account. If you didn't sign up yourself, or forgot it, reset the password instead.",
        )
        .with_field("password"));
    }
    // Only now use up the link (guarded against double use).
    guest::consume_token(&s.pool, token, "VERIFY")
        .await?
        .filter(|g| *g == id)
        .ok_or_else(invalid_link)?;
    sqlx::query("UPDATE guests SET email_verified_at = COALESCE(email_verified_at, now()), last_login_at = now() WHERE id = $1").bind(id).execute(&s.pool).await?;
    let session = guest::create_guest_session(
        &s.pool,
        id,
        ip.as_deref(),
        util::user_agent(&headers).as_deref(),
    )
    .await?;
    audit(
        &s.pool,
        None,
        "guest.verified",
        "Guest",
        Some(id.to_string()),
        None,
        ip.as_deref(),
    )
    .await;
    Ok(signed_in(&s, &session, load_guest(&s, id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct EmailBody {
    pub email: String,
}

/// Send a new verification link (same answer whether or not the account exists).
#[utoipa::path(post, path = "/api/account/resend", operation_id = "account_post_resend", tag = "account", request_body = EmailBody, responses((status = 202, body = MessageDto), (status = 429, body = crate::error::ErrorBody)))]
pub async fn resend(
    State(s): State<AppState>,
    ApiJson(body): ApiJson<EmailBody>,
) -> AppResult<(StatusCode, Json<MessageDto>)> {
    let mut e = Errors::default();
    let email = util::email(&mut e, "email", &body.email);
    e.finish()?;
    enforce(&s.pool, &format!("guest:mail:email:{email}"), 3, 3600, "We've already sent several emails to this address. Please check your inbox or try again later.").await?;
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM guests WHERE email = $1 AND email_verified_at IS NULL",
    )
    .bind(&email)
    .fetch_optional(&s.pool)
    .await?;
    if let Some((id, name)) = row {
        let token = guest::issue_token(&s.pool, id, "VERIFY", VERIFY_TTL).await?;
        let mailer = s.mailer.clone();
        tokio::spawn(async move {
            crate::notify::guest_verify_email(&mailer, &email, &name, &token).await
        });
    }
    Ok(accepted(
        "If that account is waiting for confirmation, we've sent a new link.",
    ))
}

// ------------------------------------------------------------------ sign-in

#[derive(Deserialize, ToSchema)]
pub struct GuestLoginBody {
    pub email: String,
    pub password: String,
}

/// Sign in. Sets an HttpOnly guest session cookie (30 days).
#[utoipa::path(post, path = "/api/account/login", operation_id = "account_post_login", tag = "account", request_body = GuestLoginBody,
    responses((status = 200, body = GuestUser), (status = 401, body = crate::error::ErrorBody), (status = 403, description = "EMAIL_NOT_VERIFIED", body = crate::error::ErrorBody), (status = 429, body = crate::error::ErrorBody)))]
pub async fn login(
    State(s): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<GuestLoginBody>,
) -> AppResult<Response> {
    let ip = util::ip(&headers, &s);
    let email = body.email.trim().to_lowercase();
    let bad = || {
        AppError::new(
            StatusCode::UNAUTHORIZED,
            "INVALID_CREDENTIALS",
            "Incorrect email or password",
        )
    };
    if email.len() > 200 || body.password.len() > 200 {
        return Err(bad());
    }
    let mut keys = vec![format!("guest:login:email:{email}")];
    if let Some(ip) = &ip {
        keys.push(format!("guest:login:ip:{ip}"));
    }
    for key in keys {
        enforce(
            &s.pool,
            &key,
            10,
            900,
            "Too many sign-in attempts. Please wait 15 minutes.",
        )
        .await?;
    }
    let row: Option<(Uuid, String, bool)> = sqlx::query_as(
        "SELECT id, password_hash, email_verified_at IS NOT NULL FROM guests WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&s.pool)
    .await?;
    let hash = row
        .as_ref()
        .map(|r| r.1.clone())
        .unwrap_or_else(|| auth::dummy_hash().to_string());
    let ok = auth::verify_password(body.password, hash).await;
    let Some((id, _, verified)) = row.filter(|_| ok) else {
        return Err(bad());
    };
    if !verified {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "EMAIL_NOT_VERIFIED",
            "Please confirm your email first. We can send you a new link.",
        ));
    }
    let token = guest::create_guest_session(
        &s.pool,
        id,
        ip.as_deref(),
        util::user_agent(&headers).as_deref(),
    )
    .await?;
    sqlx::query("UPDATE guests SET last_login_at = now() WHERE id = $1")
        .bind(id)
        .execute(&s.pool)
        .await?;
    Ok(signed_in(&s, &token, load_guest(&s, id).await?))
}

#[utoipa::path(post, path = "/api/account/logout", operation_id = "account_post_logout", tag = "account", responses((status = 204)))]
pub async fn logout(State(s): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(tok) = auth::cookie_value(&headers, guest::GUEST_COOKIE) {
        sqlx::query("DELETE FROM guest_sessions WHERE token_hash = $1")
            .bind(auth::token_hash(&tok))
            .execute(&s.pool)
            .await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            guest::clear_guest_cookie(s.config.cookie_secure),
        )],
    )
        .into_response())
}

// ------------------------------------------------------------------ password reset

/// Email a password-reset link (same answer whether or not the account exists).
#[utoipa::path(post, path = "/api/account/forgot", operation_id = "account_post_forgot", tag = "account", request_body = EmailBody, responses((status = 202, body = MessageDto), (status = 429, body = crate::error::ErrorBody)))]
pub async fn forgot(
    State(s): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<EmailBody>,
) -> AppResult<(StatusCode, Json<MessageDto>)> {
    let mut e = Errors::default();
    let email = util::email(&mut e, "email", &body.email);
    e.finish()?;
    if let Some(ip) = util::ip(&headers, &s) {
        enforce(
            &s.pool,
            &format!("guest:forgot:ip:{ip}"),
            10,
            3600,
            "Too many requests. Please try again later.",
        )
        .await?;
    }
    enforce(&s.pool, &format!("guest:mail:email:{email}"), 3, 3600, "We've already sent several emails to this address. Please check your inbox or try again later.").await?;
    let row: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, name FROM guests WHERE email = $1")
            .bind(&email)
            .fetch_optional(&s.pool)
            .await?;
    if let Some((id, name)) = row {
        let token = guest::issue_token(&s.pool, id, "RESET", RESET_TTL).await?;
        let mailer = s.mailer.clone();
        tokio::spawn(async move {
            crate::notify::guest_reset_email(&mailer, &email, &name, &token).await
        });
    }
    Ok(accepted(
        "If there's an account for that email, we've sent a link to reset the password.",
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct ResetBody {
    pub token: String,
    pub password: String,
}

/// Set a new password from a reset link. Signs out every other session, then signs in.
#[utoipa::path(post, path = "/api/account/reset", operation_id = "account_post_reset", tag = "account", request_body = ResetBody,
    responses((status = 200, body = GuestUser), (status = 400, body = crate::error::ErrorBody), (status = 422, body = crate::error::ErrorBody)))]
pub async fn reset(
    State(s): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<ResetBody>,
) -> AppResult<Response> {
    let mut e = Errors::default();
    password(&mut e, "password", &body.password);
    e.finish()?;
    let id = guest::consume_token(&s.pool, body.token.trim(), "RESET")
        .await?
        .ok_or_else(invalid_link)?;
    let hash = auth::hash_password(body.password).await?;
    let mut tx = s.pool.begin().await?;
    // Clicking the emailed link also proves ownership of the address.
    sqlx::query("UPDATE guests SET password_hash = $2, email_verified_at = COALESCE(email_verified_at, now()), updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM guest_sessions WHERE guest_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM guest_tokens WHERE guest_id = $1 AND purpose = 'RESET'")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let ip = util::ip(&headers, &s);
    audit(
        &s.pool,
        None,
        "guest.password_reset",
        "Guest",
        Some(id.to_string()),
        None,
        ip.as_deref(),
    )
    .await;
    let token = guest::create_guest_session(
        &s.pool,
        id,
        ip.as_deref(),
        util::user_agent(&headers).as_deref(),
    )
    .await?;
    Ok(signed_in(&s, &token, load_guest(&s, id).await?))
}

// ------------------------------------------------------------------ profile

#[utoipa::path(get, path = "/api/account/me", operation_id = "account_get_me", tag = "account", responses((status = 200, body = GuestUser), (status = 401, body = crate::error::ErrorBody)))]
pub async fn me(g: GuestUser) -> Json<GuestUser> {
    Json(g)
}

#[derive(Deserialize, ToSchema)]
pub struct ProfileBody {
    pub name: String,
    pub phone: Option<String>,
}

#[utoipa::path(patch, path = "/api/account/me", operation_id = "account_patch_me", tag = "account", request_body = ProfileBody, responses((status = 200, body = GuestUser), (status = 422, body = crate::error::ErrorBody)))]
pub async fn update_me(
    State(s): State<AppState>,
    g: GuestUser,
    ApiJson(body): ApiJson<ProfileBody>,
) -> AppResult<Json<GuestUser>> {
    let mut e = Errors::default();
    let name = util::text(&mut e, "name", &body.name, 2, 120);
    let phone = opt_phone(&mut e, "phone", &body.phone);
    e.finish()?;
    sqlx::query("UPDATE guests SET name = $2, phone = $3, updated_at = now() WHERE id = $1")
        .bind(g.id)
        .bind(&name)
        .bind(&phone)
        .execute(&s.pool)
        .await?;
    Ok(Json(GuestUser { name, phone, ..g }))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GuestPasswordBody {
    pub current_password: String,
    pub new_password: String,
}

/// Change password; signs out all other sessions.
#[utoipa::path(post, path = "/api/account/password", operation_id = "account_post_password", tag = "account", request_body = GuestPasswordBody, responses((status = 204), (status = 422, body = crate::error::ErrorBody)))]
pub async fn change_password(
    State(s): State<AppState>,
    g: GuestUser,
    ApiJson(body): ApiJson<GuestPasswordBody>,
) -> AppResult<StatusCode> {
    let mut e = Errors::default();
    password(&mut e, "newPassword", &body.new_password);
    e.finish()?;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM guests WHERE id = $1")
        .bind(g.id)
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
    sqlx::query("UPDATE guests SET password_hash = $2, updated_at = now() WHERE id = $1")
        .bind(g.id)
        .bind(new_hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM guest_sessions WHERE guest_id = $1 AND token_hash <> $2")
        .bind(g.id)
        .bind(&g.token_hash)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ bookings

/// SQL condition: booking `b` belongs to guest ($1 = id, $2 = verified email).
macro_rules! owned {
    () => {
        "(b.guest_id = $1 OR b.guest_email = $2)"
    };
}

macro_rules! summary_cols {
    () => {
        "b.reference, b.status, b.payment_status, p.name AS property_name, p.slug AS property_slug,
         (SELECT '/api/images/' || i.id FROM property_images i WHERE i.property_id = p.id ORDER BY i.sort_order, i.created_at LIMIT 1) AS cover_image_url,
         b.check_in, b.check_out, b.nights, b.guests, b.total_amount, b.currency, b.created_at"
    };
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct GuestBookingSummary {
    pub reference: String,
    /// PENDING_APPROVAL | AWAITING_PAYMENT | PAYMENT_SUBMITTED | CONFIRMED | REJECTED | CANCELLED | COMPLETED
    pub status: String,
    pub payment_status: String,
    pub property_name: String,
    pub property_slug: String,
    pub cover_image_url: Option<String>,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub nights: i32,
    pub guests: i32,
    pub total_amount: i64,
    pub currency: String,
    pub created_at: DateTime<Utc>,
}

/// The signed-in guest's bookings, soonest check-in first.
#[utoipa::path(get, path = "/api/account/bookings", operation_id = "account_get_bookings", tag = "account", responses((status = 200, body = Vec<GuestBookingSummary>), (status = 401, body = crate::error::ErrorBody)))]
pub async fn bookings(
    State(s): State<AppState>,
    g: GuestUser,
) -> AppResult<Json<Vec<GuestBookingSummary>>> {
    let sql = concat!(
        "SELECT ",
        summary_cols!(),
        "
           FROM bookings b JOIN properties p ON p.id = b.property_id
          WHERE ",
        owned!(),
        "
          ORDER BY b.check_in, b.created_at
          LIMIT 200"
    );
    Ok(Json(
        sqlx::query_as(sql)
            .bind(g.id)
            .bind(&g.email)
            .fetch_all(&s.pool)
            .await?,
    ))
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct GuestBookingDetail {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub summary: GuestBookingSummary,
    pub guest_name: String,
    pub guest_phone: String,
    pub guest_message: Option<String>,
    pub nightly_rate: i64,
    pub subtotal: i64,
    pub cleaning_fee: i64,
    pub check_in_time: String,
    pub check_out_time: String,
    pub house_rules: Vec<String>,
    /// Public area description (e.g. "Uttara, Dhaka")
    pub location: String,
    /// Street address — only once the booking is confirmed
    pub address: Option<String>,
    /// True while a private street address is being held back until confirmation
    pub address_after_confirmation: bool,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub cancel_reason: Option<String>,
    /// Paid first (after approval)
    pub deposit_amount: i64,
    /// Paid at check-in
    pub balance_amount: i64,
    /// Money the host has received and verified
    pub amount_paid: i64,
    /// While AWAITING_PAYMENT: pay before this time (the page at /pay/{reference} takes the payment)
    pub payment_expires_at: Option<DateTime<Utc>>,
}

async fn find_detail(
    s: &AppState,
    g: &GuestUser,
    reference: &str,
) -> AppResult<GuestBookingDetail> {
    let sql = concat!(
        "SELECT ", summary_cols!(), ",
                b.guest_name, b.guest_phone, b.guest_message, b.nightly_rate, b.subtotal, b.cleaning_fee,
                p.check_in_time, p.check_out_time, p.house_rules,
                COALESCE(NULLIF(p.approx_location, ''), p.area || ', ' || p.city) AS location,
                CASE WHEN b.status IN ('CONFIRMED','COMPLETED') THEN NULLIF(p.address_line, '') END AS address,
                (b.status IN ('PENDING_APPROVAL','AWAITING_PAYMENT','PAYMENT_SUBMITTED') AND p.address_line <> '' AND p.address_line <> p.approx_location) AS address_after_confirmation,
                CASE WHEN b.status IN ('CONFIRMED','COMPLETED') THEN p.latitude END AS latitude,
                CASE WHEN b.status IN ('CONFIRMED','COMPLETED') THEN p.longitude END AS longitude,
                b.confirmed_at, b.cancelled_at, b.cancel_reason, b.deposit_amount, b.balance_amount,
                (SELECT COALESCE(sum(pm.amount), 0)::bigint FROM payments pm WHERE pm.booking_id = b.id AND pm.review = 'VERIFIED') AS amount_paid,
                CASE WHEN b.status = 'AWAITING_PAYMENT' THEN b.payment_expires_at END AS payment_expires_at
           FROM bookings b JOIN properties p ON p.id = b.property_id
          WHERE ", owned!(), " AND b.reference = $3"
    );
    sqlx::query_as(sql)
        .bind(g.id)
        .bind(&g.email)
        .bind(reference.trim().to_uppercase())
        .fetch_optional(&s.pool)
        .await?
        .ok_or_else(|| AppError::not_found("Booking"))
}

/// One of the signed-in guest's bookings, with stay details.
#[utoipa::path(get, path = "/api/account/bookings/{reference}", operation_id = "account_get_booking", tag = "account", params(("reference" = String, Path)),
    responses((status = 200, body = GuestBookingDetail), (status = 404, body = crate::error::ErrorBody)))]
pub async fn booking_detail(
    State(s): State<AppState>,
    g: GuestUser,
    Path(reference): Path<String>,
) -> AppResult<Json<GuestBookingDetail>> {
    if reference.len() > 20 {
        return Err(AppError::not_found("Booking"));
    }
    Ok(Json(find_detail(&s, &g, &reference).await?))
}

/// Withdraw a request that is waiting for approval or for payment. Once paid, the host handles changes.
#[utoipa::path(post, path = "/api/account/bookings/{reference}/cancel", operation_id = "account_post_bookings_cancel", tag = "account", params(("reference" = String, Path)),
    responses((status = 200, body = GuestBookingDetail), (status = 404, body = crate::error::ErrorBody), (status = 409, description = "NOT_CANCELLABLE", body = crate::error::ErrorBody)))]
pub async fn cancel_booking(
    State(s): State<AppState>,
    g: GuestUser,
    headers: HeaderMap,
    Path(reference): Path<String>,
) -> AppResult<Json<GuestBookingDetail>> {
    if reference.len() > 20 {
        return Err(AppError::not_found("Booking"));
    }
    let reference = reference.trim().to_uppercase();
    // Ownership and status are checked in the same statement that changes the row.
    let sql = concat!(
        "UPDATE bookings b SET status = 'CANCELLED', cancelled_at = now(), cancel_reason = 'Withdrawn by guest', updated_at = now()
          WHERE ", owned!(), " AND b.reference = $3 AND b.status IN ('PENDING_APPROVAL','AWAITING_PAYMENT')
         RETURNING ",
        crate::booking_cols!()
    );
    let updated: Option<Booking> = sqlx::query_as(sql)
        .bind(g.id)
        .bind(&g.email)
        .bind(&reference)
        .fetch_optional(&s.pool)
        .await?;
    let Some(b) = updated else {
        // Distinguish "not yours / doesn't exist" from "yours but not pending".
        let current = find_detail(&s, &g, &reference).await?;
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "NOT_CANCELLABLE",
            match current.summary.status.as_str() {
                "CANCELLED" | "REJECTED" => "This booking is already closed.",
                _ => {
                    "Requests can be withdrawn online until you pay. Please contact us to change a paid or confirmed booking."
                }
            },
        ));
    };
    let ip = util::ip(&headers, &s);
    audit(
        &s.pool,
        None,
        "booking.cancelled_by_guest",
        "Booking",
        Some(b.id.to_string()),
        Some(serde_json::json!({"reference": b.reference, "guestId": g.id})),
        ip.as_deref(),
    )
    .await;
    let (pool, mailer, b2) = (s.pool.clone(), s.mailer.clone(), b.clone());
    tokio::spawn(async move { crate::notify::booking_withdrawn(&mailer, &pool, &b2).await });
    Ok(Json(find_detail(&s, &g, &reference).await?))
}
