//! Guest payment page: after approval the guest pays by bKash/Nagad and reports the TrxID.
//! Access needs the secret from the emailed link (`t`), or a signed-in guest account that owns
//! the booking. The amount always comes from the booking, never from the request.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::util::{self, ApiJson, Errors};
use crate::auth::token_hash;
use crate::booking::flow::{self, PaymentSubmission};
use crate::error::{AppError, AppResult};
use crate::guest::GuestUser;
use crate::security::{audit, enforce};
use crate::state::AppState;

#[derive(Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PayInfo {
    pub reference: String,
    pub status: String,
    pub property_name: String,
    pub guest_name: String,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub nights: i32,
    pub guests: i32,
    pub total_amount: i64,
    /// Price before the coupon (equals total_amount when there is none)
    pub original_amount: i64,
    /// Taka taken off by the coupon
    pub discount_amount: i64,
    pub coupon_code: Option<String>,
    /// Pay this now
    pub deposit_amount: i64,
    /// Pay at check-in
    pub balance_amount: i64,
    pub payment_expires_at: Option<DateTime<Utc>>,
    pub bkash_number: String,
    pub nagad_number: String,
    pub payment_instructions: String,
    /// The host's bKash QR as a `data:` URL, if one was uploaded
    pub bkash_qr: Option<String>,
    /// The TrxID the guest already submitted (while waiting for verification)
    pub submitted_trx_id: Option<String>,
}

async fn find(
    s: &AppState,
    reference: &str,
    t: Option<&str>,
    guest: Option<&GuestUser>,
) -> AppResult<Uuid> {
    if reference.len() > 20 {
        return Err(AppError::not_found("Booking"));
    }
    let reference = reference.trim().to_uppercase();
    let token = t.map(str::trim).filter(|t| !t.is_empty() && t.len() <= 200);
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM bookings
          WHERE reference = $1
            AND ((($2::text IS NOT NULL) AND pay_token_hash = $2)
              OR ($3::uuid IS NOT NULL AND (guest_id = $3 OR guest_email = $4)))",
    )
    .bind(&reference)
    .bind(token.map(token_hash))
    .bind(guest.map(|g| g.id))
    .bind(guest.map(|g| g.email.clone()))
    .fetch_optional(&s.pool)
    .await?;
    // Same answer for a wrong link and a missing booking.
    id.ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "LINK_INVALID",
            "This payment link is not valid. Please use the latest link we emailed you.",
        )
    })
}

async fn info(s: &AppState, id: Uuid) -> AppResult<PayInfo> {
    Ok(sqlx::query_as(
        "SELECT b.reference, b.status, p.name AS property_name, b.guest_name, b.check_in, b.check_out, b.nights, b.guests,
                b.total_amount, b.total_amount + b.discount_amount AS original_amount, b.discount_amount, b.coupon_code,
                b.deposit_amount, b.balance_amount, b.payment_expires_at,
                st.bkash_number, st.nagad_number, st.payment_instructions,
                CASE WHEN st.bkash_qr IS NOT NULL THEN 'data:' || st.bkash_qr_type || ';base64,' || translate(encode(st.bkash_qr, 'base64'), E'\n', '') END AS bkash_qr,
                (SELECT pm.trx_id FROM payments pm WHERE pm.booking_id = b.id AND pm.review = 'SUBMITTED' ORDER BY pm.created_at DESC LIMIT 1) AS submitted_trx_id
           FROM bookings b JOIN properties p ON p.id = b.property_id CROSS JOIN site_settings st
          WHERE b.id = $1 AND st.id = 1",
    )
    .bind(id)
    .fetch_one(&s.pool)
    .await?)
}

/// What to pay, where, and by when. The secret from the payment link goes in the
/// `X-Pay-Token` header (never the URL, so it stays out of request logs).
#[utoipa::path(get, path = "/api/pay/{reference}", tag = "public",
    params(("reference" = String, Path), ("X-Pay-Token" = Option<String>, Header, description = "Secret from the payment link")),
    responses((status = 200, body = PayInfo), (status = 404, body = crate::error::ErrorBody)))]
pub async fn get_pay(
    State(s): State<AppState>,
    guest: Option<GuestUser>,
    headers: HeaderMap,
    Path(reference): Path<String>,
) -> AppResult<Json<PayInfo>> {
    let t = headers
        .get("x-pay-token")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if let Some(ip) = util::ip(&headers, &s) {
        enforce(
            &s.pool,
            &format!("pay:view:ip:{ip}"),
            60,
            600,
            "Too many requests. Please wait a few minutes.",
        )
        .await?;
    }
    let id = find(&s, &reference, t.as_deref(), guest.as_ref()).await?;
    Ok(Json(info(&s, id).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PayBody {
    /// Secret from the payment link (not needed when signed in as the booking's guest)
    pub t: Option<String>,
    /// BKASH | NAGAD
    pub method: String,
    /// The number the money was sent from
    pub sender_number: String,
    /// Transaction ID from the bKash/Nagad confirmation SMS
    pub trx_id: String,
}

/// Report a bKash/Nagad payment. The booking moves to PAYMENT_SUBMITTED for the host to verify.
#[utoipa::path(post, path = "/api/pay/{reference}", tag = "public", params(("reference" = String, Path)), request_body = PayBody,
    responses((status = 200, body = PayInfo), (status = 409, description = "ALREADY_HANDLED, PAYMENT_WINDOW_CLOSED or DUPLICATE_TRX_ID", body = crate::error::ErrorBody),
              (status = 422, body = crate::error::ErrorBody), (status = 429, body = crate::error::ErrorBody)))]
pub async fn submit_pay(
    State(s): State<AppState>,
    guest: Option<GuestUser>,
    headers: HeaderMap,
    Path(reference): Path<String>,
    ApiJson(body): ApiJson<PayBody>,
) -> AppResult<Json<PayInfo>> {
    let ip = util::ip(&headers, &s);
    if let Some(ip) = &ip {
        enforce(
            &s.pool,
            &format!("pay:submit:ip:{ip}"),
            10,
            3600,
            "Too many attempts. Please wait and try again, or contact us.",
        )
        .await?;
    }
    let id = find(&s, &reference, body.t.as_deref(), guest.as_ref()).await?;
    enforce(
        &s.pool,
        &format!("pay:submit:booking:{id}"),
        6,
        3600,
        "Too many attempts for this booking. Please contact us.",
    )
    .await?;

    let mut e = Errors::default();
    let method = body.method.trim().to_uppercase();
    if method != "BKASH" && method != "NAGAD" {
        e.add("method", "Choose bKash or Nagad");
    }
    let sender = util::phone(&mut e, "senderNumber", &body.sender_number);
    let trx: String = body
        .trx_id
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase();
    if trx.len() < 6 || trx.len() > 20 || !trx.chars().all(|c| c.is_ascii_alphanumeric()) {
        e.add(
            "trxId",
            "Enter the transaction ID from your confirmation SMS (letters and numbers)",
        );
    }
    e.finish()?;

    let b = flow::submit_payment(
        &s.pool,
        id,
        &PaymentSubmission {
            method: method.clone(),
            sender_number: sender.clone(),
            trx_id: trx.clone(),
        },
    )
    .await?;
    audit(&s.pool, None, "payment.submitted", "Booking", Some(id.to_string()),
        Some(serde_json::json!({ "reference": b.reference, "status": b.status, "method": method, "amount": b.deposit_amount })), ip.as_deref()).await;
    let (pool, m, b2) = (s.pool.clone(), s.mailer.clone(), b.clone());
    tokio::spawn(async move {
        crate::notify::payment_submitted(&m, &pool, &b2, &method, &sender, &trx).await
    });
    Ok(Json(info(&s, id).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CouponBody {
    /// Secret from the payment link (not needed when signed in as the booking's guest)
    pub t: Option<String>,
    /// The code to apply; leave out to remove the current one
    pub code: Option<String>,
}

/// Apply a coupon code before paying (or remove it by sending no code). The new amounts are
/// worked out on the server. Only while the booking is waiting for payment.
#[utoipa::path(post, path = "/api/pay/{reference}/coupon", tag = "public", params(("reference" = String, Path)), request_body = CouponBody,
    responses((status = 200, body = PayInfo), (status = 409, description = "ALREADY_HANDLED or PAYMENT_WINDOW_CLOSED", body = crate::error::ErrorBody),
              (status = 422, description = "COUPON_INVALID", body = crate::error::ErrorBody), (status = 429, body = crate::error::ErrorBody)))]
pub async fn coupon(
    State(s): State<AppState>,
    guest: Option<GuestUser>,
    headers: HeaderMap,
    Path(reference): Path<String>,
    ApiJson(body): ApiJson<CouponBody>,
) -> AppResult<Json<PayInfo>> {
    let ip = util::ip(&headers, &s);
    if let Some(ip) = &ip {
        enforce(
            &s.pool,
            &format!("pay:coupon:ip:{ip}"),
            20,
            3600,
            "Too many attempts. Please wait and try again.",
        )
        .await?;
    }
    let id = find(&s, &reference, body.t.as_deref(), guest.as_ref()).await?;
    // stops guessing codes through one booking
    enforce(
        &s.pool,
        &format!("pay:coupon:booking:{id}"),
        10,
        3600,
        "Too many attempts for this booking. Please contact us.",
    )
    .await?;
    let code = body
        .code
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty());
    let b = match code {
        Some(c) => crate::booking::coupon::apply(&s.pool, id, c).await?,
        None => crate::booking::coupon::remove(&s.pool, id).await?,
    };
    audit(&s.pool, None, if code.is_some() { "coupon.applied" } else { "coupon.removed" }, "Booking", Some(id.to_string()),
        Some(serde_json::json!({ "reference": b.reference, "code": b.coupon_code, "discount": b.discount_amount, "total": b.total_amount })), ip.as_deref()).await;
    Ok(Json(info(&s, id).await?))
}
