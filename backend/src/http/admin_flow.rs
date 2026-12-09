//! Host / co-host work queues and the approval-and-payment actions.
//! Booking actions are open to both roles; every one is a conditional update (see
//! `booking::flow`), so a stale page or a double click gets `409 ALREADY_HANDLED`.

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use super::util::{self, ApiJson};
use crate::auth::AdminUser;
use crate::booking::availability::find_conflicts;
use crate::booking::flow;
use crate::booking::service::Booking;
use crate::dates::{DEFAULT_TZ, add_days, today_in};
use crate::error::{AppError, AppResult};
use crate::security::audit;
use crate::state::AppState;

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: Uuid,
    pub reference: String,
    pub property_id: Uuid,
    pub property_name: String,
    pub status: String,
    pub guest_name: String,
    pub guest_phone: String,
    pub guest_email: String,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub nights: i32,
    pub guests: i32,
    pub total_amount: i64,
    pub deposit_amount: i64,
    pub balance_amount: i64,
    /// Coupon the guest applied (already taken off the total)
    pub coupon_code: Option<String>,
    pub discount_amount: i64,
    pub created_at: DateTime<Utc>,
    pub approval_expires_at: Option<DateTime<Utc>>,
    pub payment_expires_at: Option<DateTime<Utc>>,
    /// Verified money received so far
    pub amount_paid: i64,
    /// "free" or "clash", from Airbnb, manual blocks and other held bookings
    #[sqlx(skip)]
    pub availability: String,
    /// What it clashes with
    #[sqlx(skip)]
    pub clashes: Vec<String>,
    /// For PAYMENT_SUBMITTED: what the guest reported
    #[sqlx(skip)]
    pub payment: Option<SubmittedPayment>,
    /// Oldest "last successful Airbnb check" among this property's active calendars
    /// (null if it has none). Shows how fresh the availability above is.
    #[sqlx(skip)]
    pub calendar_checked_at: Option<DateTime<Utc>>,
    /// True when the property has a calendar that has never synced or whose last attempt failed
    #[sqlx(skip)]
    pub calendar_problem: bool,
}

#[derive(Serialize, FromRow, ToSchema, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SubmittedPayment {
    pub id: Uuid,
    pub amount: i64,
    pub method: String,
    pub sender_number: Option<String>,
    pub trx_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

macro_rules! queue_select {
    () => {
        "SELECT b.id, b.reference, b.property_id, p.name AS property_name, b.status, b.guest_name, b.guest_phone, b.guest_email,
                b.check_in, b.check_out, b.nights, b.guests, b.total_amount, b.deposit_amount, b.balance_amount, b.coupon_code, b.discount_amount, b.created_at,
                b.approval_expires_at, b.payment_expires_at,
                (SELECT COALESCE(sum(pm.amount), 0)::bigint FROM payments pm WHERE pm.booking_id = b.id AND pm.review = 'VERIFIED') AS amount_paid
           FROM bookings b JOIN properties p ON p.id = b.property_id "
    };
}

async fn with_availability(s: &AppState, mut items: Vec<QueueItem>) -> AppResult<Vec<QueueItem>> {
    let mut conn = s.pool.acquire().await?;
    for it in &mut items {
        let c = find_conflicts(
            &mut conn,
            it.property_id,
            it.check_in,
            it.check_out,
            Some(it.id),
        )
        .await?;
        it.availability = if c.is_empty() { "free" } else { "clash" }.into();
        it.clashes = c.into_iter().map(|c| c.label).collect();
        let (checked, problem): (Option<DateTime<Utc>>, Option<bool>) = sqlx::query_as(
            "SELECT min(last_success_at), bool_or(last_success_at IS NULL OR last_error IS NOT NULL)
               FROM external_calendars WHERE property_id = $1 AND is_active",
        )
        .bind(it.property_id)
        .fetch_one(&mut *conn)
        .await?;
        it.calendar_checked_at = checked;
        it.calendar_problem = problem.unwrap_or(false);
    }
    Ok(items)
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    /// New requests waiting for approve / reject
    pub pending_approval: i64,
    /// Guest payments waiting for verification
    pub payments_to_verify: i64,
    /// Confirmed stays starting within 7 days (or in progress) with a balance still due (same list as /admin/checkins)
    pub balances_due: i64,
    /// Newest request time, so an open page can tell a new one arrived
    pub latest_request_at: Option<DateTime<Utc>>,
    /// Newest guest payment report waiting for verification
    pub latest_payment_at: Option<DateTime<Utc>>,
    /// Unresolved alerts (possible double bookings, sync problems, failed notifications)
    pub open_alerts: i64,
}

/// Small, fast numbers for the header badge (polled by open admin pages).
#[utoipa::path(get, path = "/api/admin/counts", tag = "admin", responses((status = 200, body = Counts)))]
pub async fn counts(State(s): State<AppState>, _u: AdminUser) -> AppResult<Json<Counts>> {
    let today = today_in(DEFAULT_TZ, Utc::now());
    let (pending_approval, payments_to_verify, latest_request_at): (i64, i64, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'PENDING_APPROVAL'), count(*) FILTER (WHERE status = 'PAYMENT_SUBMITTED'),
                max(created_at) FILTER (WHERE status = 'PENDING_APPROVAL')
           FROM bookings WHERE status IN ('PENDING_APPROVAL','PAYMENT_SUBMITTED')",
    )
    .fetch_one(&s.pool)
    .await?;
    let balances_due: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bookings b
          WHERE b.status = 'CONFIRMED' AND b.check_in <= $1 AND b.check_out >= $2
            AND b.total_amount > (SELECT COALESCE(sum(pm.amount), 0) FROM payments pm WHERE pm.booking_id = b.id AND pm.review = 'VERIFIED')",
    )
    .bind(add_days(today, 7))
    .bind(today)
    .fetch_one(&s.pool)
    .await?;
    let (open_alerts, latest_payment_at): (i64, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM admin_alerts WHERE resolved_at IS NULL),
                (SELECT max(created_at) FROM payments WHERE review = 'SUBMITTED')",
    )
    .fetch_one(&s.pool)
    .await?;
    Ok(Json(Counts {
        pending_approval,
        payments_to_verify,
        balances_due,
        latest_request_at,
        latest_payment_at,
        open_alerts,
    }))
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Inbox {
    /// Newest first
    pub pending: Vec<QueueItem>,
    /// Approved, guest has not paid yet (dates held until paymentExpiresAt)
    pub awaiting_payment: Vec<QueueItem>,
}

/// New requests (newest first) and approved bookings waiting for the guest's payment.
#[utoipa::path(get, path = "/api/admin/inbox", tag = "admin", responses((status = 200, body = Inbox)))]
pub async fn inbox(State(s): State<AppState>, _u: AdminUser) -> AppResult<Json<Inbox>> {
    let pending: Vec<QueueItem> = sqlx::query_as(concat!(
        queue_select!(),
        "WHERE b.status = 'PENDING_APPROVAL' ORDER BY b.created_at DESC LIMIT 100"
    ))
    .fetch_all(&s.pool)
    .await?;
    let awaiting: Vec<QueueItem> = sqlx::query_as(concat!(
        queue_select!(),
        "WHERE b.status = 'AWAITING_PAYMENT' AND b.payment_expires_at > now() ORDER BY b.payment_expires_at LIMIT 100"
    ))
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(Inbox {
        pending: with_availability(&s, pending).await?,
        awaiting_payment: with_availability(&s, awaiting).await?,
    }))
}

/// Guest payments waiting for verification, oldest first.
#[utoipa::path(get, path = "/api/admin/payments-to-verify", tag = "admin", responses((status = 200, body = Vec<QueueItem>)))]
pub async fn payments_to_verify(
    State(s): State<AppState>,
    _u: AdminUser,
) -> AppResult<Json<Vec<QueueItem>>> {
    let mut items: Vec<QueueItem> = sqlx::query_as(concat!(
        queue_select!(),
        "WHERE b.status = 'PAYMENT_SUBMITTED' ORDER BY b.updated_at LIMIT 100"
    ))
    .fetch_all(&s.pool)
    .await?;
    for it in &mut items {
        it.payment = sqlx::query_as(
            "SELECT id, amount, method, sender_number, trx_id, created_at FROM payments
              WHERE booking_id = $1 AND review = 'SUBMITTED' ORDER BY created_at DESC LIMIT 1",
        )
        .bind(it.id)
        .fetch_optional(&s.pool)
        .await?;
    }
    Ok(Json(with_availability(&s, items).await?))
}

/// Confirmed stays starting in the next 7 days (or already in progress) with a balance due.
#[utoipa::path(get, path = "/api/admin/checkins", tag = "admin", responses((status = 200, body = Vec<QueueItem>)))]
pub async fn checkins(State(s): State<AppState>, _u: AdminUser) -> AppResult<Json<Vec<QueueItem>>> {
    let today = today_in(DEFAULT_TZ, Utc::now());
    let items: Vec<QueueItem> = sqlx::query_as(concat!(
        "SELECT * FROM (",
        queue_select!(),
        "WHERE b.status = 'CONFIRMED' AND b.check_in <= $1 AND b.check_out >= $2) q
          WHERE q.total_amount > q.amount_paid ORDER BY q.check_in LIMIT 100"
    ))
    .bind(add_days(today, 7))
    .bind(today)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(
        items
            .into_iter()
            .map(|mut i| {
                i.availability = "free".into();
                i
            })
            .collect(),
    ))
}

#[derive(Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct ActionBody {
    /// Shown to the guest (reject / reject payment)
    pub reason: Option<String>,
    /// Email the guest (default true)
    pub notify: Option<bool>,
    /// For "balance received": CASH | BKASH | NAGAD | BANK_TRANSFER | CARD | OTHER (default CASH)
    pub method: Option<String>,
}

fn reason(b: &ActionBody) -> Option<String> {
    b.reason
        .as_deref()
        .map(|r| util::clean(r).chars().take(500).collect::<String>())
        .filter(|r| !r.is_empty())
}

async fn log(s: &AppState, u: &AdminUser, action: &str, b: &Booking, details: serde_json::Value) {
    let mut d = details;
    d["reference"] = b.reference.clone().into();
    d["status"] = b.status.clone().into();
    audit(
        &s.pool,
        Some(u.id),
        action,
        "Booking",
        Some(b.id.to_string()),
        Some(d),
        None,
    )
    .await;
}

/// Approve a request: fresh Airbnb check first; if free, hold the dates for 6 hours and
/// email the guest a payment link.
#[utoipa::path(post, path = "/api/admin/bookings/{id}/approve", tag = "admin", params(("id" = Uuid, Path)), request_body = ActionBody,
    responses((status = 200, body = WithPayLink), (status = 409, description = "ALREADY_HANDLED (data.status) or DATES_UNAVAILABLE (data.conflicts)", body = crate::error::ErrorBody)))]
pub async fn approve(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ActionBody>,
) -> AppResult<Json<WithPayLink>> {
    let (bkash, nagad): (String, String) =
        sqlx::query_as("SELECT bkash_number, nagad_number FROM site_settings WHERE id = 1")
            .fetch_one(&s.pool)
            .await?;
    if bkash.trim().is_empty() && nagad.trim().is_empty() {
        return Err(AppError::new(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "PAYMENT_NUMBERS_MISSING",
            "Add your bKash or Nagad number in Settings first, so the guest knows where to pay.",
        ));
    }
    // Fresh Airbnb availability check, outside the lock (network call).
    if let Some(pid) =
        sqlx::query_scalar::<_, Uuid>("SELECT property_id FROM bookings WHERE id = $1")
            .bind(id)
            .fetch_optional(&s.pool)
            .await?
    {
        crate::calendar::sync::refresh_stale(
            &s.pool,
            s.feeds.as_ref(),
            pid,
            std::time::Duration::from_secs(60),
            std::time::Duration::from_secs(8),
        )
        .await;
    }
    let r = match flow::approve(&s.pool, id).await {
        Ok(r) => r,
        Err(e) => {
            if e.code() == Some("DATES_UNAVAILABLE") {
                audit(
                    &s.pool,
                    Some(u.id),
                    "booking.approve_blocked_by_clash",
                    "Booking",
                    Some(id.to_string()),
                    None,
                    None,
                )
                .await;
            }
            return Err(e);
        }
    };
    log(
        &s,
        &u,
        "booking.approved",
        &r.booking,
        serde_json::json!({ "paymentExpiresAt": r.booking.payment_expires_at }),
    )
    .await;
    let link_token = r.pay_token.clone();
    if body.notify.unwrap_or(true) {
        let (pool, m, b, t) = (
            s.pool.clone(),
            s.mailer.clone(),
            r.booking.clone(),
            r.pay_token,
        );
        tokio::spawn(async move { crate::notify::payment_requested(&m, &pool, &b, &t).await });
    }
    Ok(Json(with_link(&s, r.booking, &link_token)))
}

/// Reject a request that is still waiting for approval.
#[utoipa::path(post, path = "/api/admin/bookings/{id}/reject", tag = "admin", params(("id" = Uuid, Path)), request_body = ActionBody,
    responses((status = 200, body = Booking), (status = 409, body = crate::error::ErrorBody)))]
pub async fn reject(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ActionBody>,
) -> AppResult<Json<Booking>> {
    let b = flow::reject(&s.pool, id, reason(&body)).await?;
    log(
        &s,
        &u,
        "booking.rejected",
        &b,
        serde_json::json!({ "reason": b.cancel_reason }),
    )
    .await;
    if body.notify.unwrap_or(true) {
        let (pool, m, b2) = (s.pool.clone(), s.mailer.clone(), b.clone());
        tokio::spawn(async move { crate::notify::booking_rejected(&m, &pool, &b2).await });
    }
    Ok(Json(b))
}

/// The money has arrived: confirm the booking (only while PAYMENT_SUBMITTED).
#[utoipa::path(post, path = "/api/admin/bookings/{id}/verify-payment", tag = "admin", params(("id" = Uuid, Path)), request_body = ActionBody,
    responses((status = 200, body = Booking), (status = 409, body = crate::error::ErrorBody)))]
pub async fn verify_payment(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ActionBody>,
) -> AppResult<Json<Booking>> {
    let b = flow::verify_payment(&s.pool, id, u.id).await?;
    log(
        &s,
        &u,
        "payment.verified",
        &b,
        serde_json::json!({ "amount": b.deposit_amount }),
    )
    .await;
    if body.notify.unwrap_or(true) {
        let (pool, m, b2) = (s.pool.clone(), s.mailer.clone(), b.clone());
        tokio::spawn(async move { crate::notify::booking_confirmed(&m, &pool, &b2).await });
    }
    Ok(Json(b))
}

/// The payment can't be found: back to waiting for payment, with a fresh 6-hour window.
#[utoipa::path(post, path = "/api/admin/bookings/{id}/reject-payment", tag = "admin", params(("id" = Uuid, Path)), request_body = ActionBody,
    responses((status = 200, body = WithPayLink), (status = 409, body = crate::error::ErrorBody)))]
pub async fn reject_payment(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ActionBody>,
) -> AppResult<Json<WithPayLink>> {
    let r = flow::reject_payment(&s.pool, id).await?;
    let link_token = r.pay_token.clone();
    log(
        &s,
        &u,
        "payment.rejected",
        &r.booking,
        serde_json::json!({ "reason": reason(&body) }),
    )
    .await;
    if body.notify.unwrap_or(true) {
        let (pool, m, b, t) = (
            s.pool.clone(),
            s.mailer.clone(),
            r.booking.clone(),
            r.pay_token,
        );
        tokio::spawn(async move { crate::notify::payment_rejected(&m, &pool, &b, &t).await });
    }
    Ok(Json(with_link(&s, r.booking, &link_token)))
}

/// Record that the remaining balance was paid (the amount is worked out here).
#[utoipa::path(post, path = "/api/admin/bookings/{id}/balance-received", tag = "admin", params(("id" = Uuid, Path)), request_body = ActionBody,
    responses((status = 200, body = Booking), (status = 409, body = crate::error::ErrorBody)))]
pub async fn balance_received(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ActionBody>,
) -> AppResult<Json<Booking>> {
    let method = body.method.clone().unwrap_or_else(|| "CASH".into());
    if !["CASH", "BANK_TRANSFER", "BKASH", "NAGAD", "CARD", "OTHER"].contains(&method.as_str()) {
        return Err(AppError::bad_request("Invalid method"));
    }
    let (b, amount) = flow::record_balance(&s.pool, id, u.id, &method).await?;
    log(
        &s,
        &u,
        "payment.balance_received",
        &b,
        serde_json::json!({ "amount": amount, "method": method }),
    )
    .await;
    Ok(Json(b))
}

/// A booking plus the guest's payment link, returned once when the link is made, so the host
/// can also send it by WhatsApp (only its hash is stored, so it can't be shown again later).
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WithPayLink {
    #[serde(flatten)]
    pub booking: Booking,
    pub pay_link: String,
}

fn with_link(s: &AppState, booking: Booking, token: &str) -> WithPayLink {
    let pay_link = crate::notify::pay_link(&s.mailer.site_url, &booking, token);
    WithPayLink { booking, pay_link }
}

/// Make a new payment link for a booking waiting for payment (the old one stops working).
#[utoipa::path(post, path = "/api/admin/bookings/{id}/pay-link", tag = "admin", params(("id" = Uuid, Path)),
    responses((status = 200, body = WithPayLink), (status = 409, description = "ALREADY_HANDLED", body = crate::error::ErrorBody)))]
pub async fn new_pay_link(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<WithPayLink>> {
    let r = flow::new_pay_link(&s.pool, id).await?;
    log(
        &s,
        &u,
        "booking.pay_link_renewed",
        &r.booking,
        serde_json::json!({}),
    )
    .await;
    Ok(Json(with_link(&s, r.booking, &r.pay_token)))
}
