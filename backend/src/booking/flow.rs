//! The approval and payment flow. Every step is a conditional update
//! (`... WHERE id = $1 AND status = <expected>`): if the booking has moved on, nothing changes
//! and the caller gets `409 ALREADY_HANDLED` with the booking's current status, so a second
//! click, a second device or a co-host acting at the same moment can never apply a step twice.
//!
//!   PENDING_APPROVAL --approve--> AWAITING_PAYMENT --guest pays--> PAYMENT_SUBMITTED --verify--> CONFIRMED
//!          |                         |   ^                               |
//!        reject                  expires |___________reject payment______|
//!          v                         v
//!       REJECTED                 CANCELLED

use axum::http::StatusCode;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::availability::{find_conflicts, lock_property_calendar};
use super::service::{Booking, unavailable_error};
use crate::auth::{new_token, token_hash};
use crate::error::{AppError, AppResult, sqlstate};

pub const ALL_STATUSES: [&str; 7] = [
    "PENDING_APPROVAL",
    "AWAITING_PAYMENT",
    "PAYMENT_SUBMITTED",
    "CONFIRMED",
    "REJECTED",
    "CANCELLED",
    "COMPLETED",
];

/// How long a guest has to send payment after approval.
pub const PAY_WINDOW_HOURS: i32 = 6;

pub fn status_label(s: &str) -> &'static str {
    match s {
        "PENDING_APPROVAL" => "waiting for approval",
        "AWAITING_PAYMENT" => "approved, waiting for payment",
        "PAYMENT_SUBMITTED" => "payment submitted, waiting for verification",
        "CONFIRMED" => "confirmed",
        "REJECTED" => "rejected",
        "CANCELLED" => "cancelled",
        "COMPLETED" => "completed",
        _ => "changed",
    }
}

/// The booking was already moved on by someone else (or an earlier click).
pub fn already_handled(status: &str) -> AppError {
    AppError::new(
        StatusCode::CONFLICT,
        "ALREADY_HANDLED",
        format!(
            "This booking was already handled. It is now {}.",
            status_label(status)
        ),
    )
    .with_data(serde_json::json!({ "status": status }))
}

async fn current_status(conn: &mut PgConnection, id: Uuid) -> AppResult<String> {
    sqlx::query_scalar("SELECT status FROM bookings WHERE id = $1")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::not_found("Booking"))
}

async fn stale(conn: &mut PgConnection, id: Uuid) -> AppError {
    match current_status(conn, id).await {
        Ok(s) => already_handled(&s),
        Err(e) => e,
    }
}

fn overlap(e: sqlx::Error) -> AppError {
    if sqlstate(&e).as_deref() == Some("23P01") {
        unavailable_error("Those dates are already held by another booking.", &[])
    } else {
        AppError::Db(e)
    }
}

/// Cancel approved bookings whose payment window has passed, freeing their dates.
/// Never touches PAYMENT_SUBMITTED: that guest has already paid.
pub async fn expire_stale_holds(
    conn: &mut PgConnection,
    property_id: Option<Uuid>,
) -> sqlx::Result<Vec<Booking>> {
    sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'CANCELLED', cancelled_at = now(), cancel_reason = 'Payment was not received in time', expiry_notice_due = true, updated_at = now()
          WHERE status = 'AWAITING_PAYMENT' AND payment_expires_at < now() AND ($1::uuid IS NULL OR property_id = $1)
          RETURNING ",
        crate::booking_cols!()
    ))
    .bind(property_id)
    .fetch_all(conn)
    .await
}

/// Requests nobody answered within 24 hours: closed, and the guest told we could not reply in time.
pub async fn expire_unanswered_requests(conn: &mut PgConnection) -> sqlx::Result<u64> {
    Ok(sqlx::query(
        "UPDATE bookings SET status = 'REJECTED', rejected_at = now(), cancelled_at = now(),
                cancel_reason = 'We could not reply in time', expiry_notice_due = true, updated_at = now()
          WHERE status = 'PENDING_APPROVAL' AND approval_expires_at < now()",
    )
    .execute(conn)
    .await?
    .rows_affected())
}

async fn property_of(pool: &PgPool, id: Uuid) -> AppResult<Uuid> {
    sqlx::query_scalar("SELECT property_id FROM bookings WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::not_found("Booking"))
}

pub struct Approved {
    pub booking: Booking,
    /// Secret for the guest's payment link (only its hash is stored)
    pub pay_token: String,
}

/// Approve a request: re-check every calendar under the property lock, then hold the dates
/// and give the guest `PAY_WINDOW_HOURS` to pay. Call `refresh_stale` (Airbnb) before this.
pub async fn approve(pool: &PgPool, id: Uuid) -> AppResult<Approved> {
    let property_id = property_of(pool, id).await?;
    let mut tx = pool.begin().await?;
    lock_property_calendar(&mut tx, property_id).await?;
    expire_stale_holds(&mut tx, Some(property_id)).await?;
    let status = current_status(&mut tx, id).await?;
    if status != "PENDING_APPROVAL" {
        return Err(already_handled(&status));
    }
    let (ci, co): (chrono::NaiveDate, chrono::NaiveDate) =
        sqlx::query_as("SELECT check_in, check_out FROM bookings WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    let conflicts = find_conflicts(&mut tx, property_id, ci, co, Some(id)).await?;
    if !conflicts.is_empty() {
        let labels: Vec<_> = conflicts.iter().map(|c| c.label.clone()).collect();
        return Err(unavailable_error(
            &format!("Not approved: the dates clash with {}", labels.join("; ")),
            &conflicts,
        ));
    }
    let pay_token = new_token();
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'AWAITING_PAYMENT', approved_at = now(),
                payment_expires_at = now() + make_interval(hours => $2), pay_token_hash = $3
          WHERE id = $1 AND status = 'PENDING_APPROVAL' RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .bind(PAY_WINDOW_HOURS)
    .bind(token_hash(&pay_token))
    .fetch_optional(&mut *tx)
    .await
    .map_err(overlap)?;
    let Some(booking) = b else {
        return Err(stale(&mut tx, id).await);
    };
    tx.commit().await.map_err(overlap)?;
    Ok(Approved { booking, pay_token })
}

/// Confirm without an online payment (the guest paid in cash or another way).
pub async fn confirm_without_payment(pool: &PgPool, id: Uuid) -> AppResult<Booking> {
    let property_id = property_of(pool, id).await?;
    let mut tx = pool.begin().await?;
    lock_property_calendar(&mut tx, property_id).await?;
    expire_stale_holds(&mut tx, Some(property_id)).await?;
    let (status, ci, co): (String, chrono::NaiveDate, chrono::NaiveDate) =
        sqlx::query_as("SELECT status, check_in, check_out FROM bookings WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if status != "PENDING_APPROVAL" && status != "AWAITING_PAYMENT" {
        return Err(already_handled(&status));
    }
    let conflicts = find_conflicts(&mut tx, property_id, ci, co, Some(id)).await?;
    if !conflicts.is_empty() {
        let labels: Vec<_> = conflicts.iter().map(|c| c.label.clone()).collect();
        return Err(unavailable_error(
            &format!("Cannot confirm: the dates clash with {}", labels.join("; ")),
            &conflicts,
        ));
    }
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'CONFIRMED', confirmed_at = now(), approved_at = COALESCE(approved_at, now())
          WHERE id = $1 AND status IN ('PENDING_APPROVAL','AWAITING_PAYMENT') RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(overlap)?;
    let Some(b) = b else {
        return Err(stale(&mut tx, id).await);
    };
    tx.commit().await.map_err(overlap)?;
    Ok(b)
}

/// Turn down a request that is still waiting for approval.
pub async fn reject(pool: &PgPool, id: Uuid, reason: Option<String>) -> AppResult<Booking> {
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'REJECTED', rejected_at = now(), cancelled_at = now(), cancel_reason = $2
          WHERE id = $1 AND status = 'PENDING_APPROVAL' RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .bind(reason.filter(|r| !r.trim().is_empty()))
    .fetch_optional(pool)
    .await?;
    match b {
        Some(b) => Ok(b),
        None => Err(stale(&mut *pool.acquire().await?, id).await),
    }
}

/// Cancel a booking at any active stage (frees its dates).
pub async fn cancel(pool: &PgPool, id: Uuid, reason: Option<String>) -> AppResult<Booking> {
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'CANCELLED', cancelled_at = now(), cancel_reason = $2
          WHERE id = $1 AND status IN ('PENDING_APPROVAL','AWAITING_PAYMENT','PAYMENT_SUBMITTED','CONFIRMED') RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .bind(reason.filter(|r| !r.trim().is_empty()))
    .fetch_optional(pool)
    .await?;
    match b {
        Some(b) => Ok(b),
        None => Err(stale(&mut *pool.acquire().await?, id).await),
    }
}

#[derive(Debug, Clone)]
pub struct PaymentSubmission {
    /// BKASH | NAGAD
    pub method: String,
    pub sender_number: String,
    /// already trimmed and upper-cased
    pub trx_id: String,
}

/// The guest reports their bKash/Nagad payment. The amount is always the booking's deposit,
/// computed on the server, never a number sent by the client.
pub async fn submit_payment(pool: &PgPool, id: Uuid, p: &PaymentSubmission) -> AppResult<Booking> {
    let mut tx = pool.begin().await?;
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'PAYMENT_SUBMITTED'
          WHERE id = $1 AND status = 'AWAITING_PAYMENT' AND payment_expires_at > now() RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(b) = b else {
        let status = current_status(&mut tx, id).await?;
        return Err(if status == "AWAITING_PAYMENT" {
            AppError::new(
                StatusCode::CONFLICT,
                "PAYMENT_WINDOW_CLOSED",
                "The time to pay for this booking has passed. Please contact us.",
            )
        } else {
            already_handled(&status)
        });
    };
    sqlx::query(
        "INSERT INTO payments (booking_id, amount, currency, method, status, kind, trx_id, sender_number, review)
         VALUES ($1, $2, $3, $4, 'UNPAID', 'DEPOSIT', $5, $6, 'SUBMITTED')",
    )
    .bind(id)
    .bind(b.deposit_amount)
    .bind(&b.currency)
    .bind(&p.method)
    .bind(&p.trx_id)
    .bind(&p.sender_number)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        if sqlstate(&e).as_deref() == Some("23505") {
            AppError::new(StatusCode::CONFLICT, "DUPLICATE_TRX_ID", "This transaction ID has already been used. Please check it and try again.")
                .with_field("trxId")
        } else {
            AppError::Db(e)
        }
    })?;
    tx.commit().await?;
    Ok(b)
}

/// Sum of payments the host has verified (guest submissions don't count until verified).
pub async fn verified_paid(conn: &mut PgConnection, id: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COALESCE(sum(amount), 0)::bigint FROM payments WHERE booking_id = $1 AND review = 'VERIFIED'")
        .bind(id)
        .fetch_one(conn)
        .await
}

pub async fn recompute_payment_status(conn: &mut PgConnection, id: Uuid) -> sqlx::Result<String> {
    let paid = verified_paid(conn, id).await?;
    let (total, refunds): (i64, bool) = sqlx::query_as(
        "SELECT b.total_amount, EXISTS(SELECT 1 FROM payments p WHERE p.booking_id = b.id AND p.review = 'VERIFIED' AND p.amount < 0)
           FROM bookings b WHERE b.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let status = if paid <= 0 {
        if refunds { "REFUNDED" } else { "UNPAID" }
    } else if paid >= total {
        "PAID"
    } else {
        "PARTIALLY_PAID"
    };
    sqlx::query("UPDATE bookings SET payment_status = $2 WHERE id = $1")
        .bind(id)
        .bind(status)
        .execute(conn)
        .await?;
    Ok(status.to_string())
}

/// The host has seen the money arrive: confirm the booking.
pub async fn verify_payment(pool: &PgPool, id: Uuid, by: Uuid) -> AppResult<Booking> {
    let mut tx = pool.begin().await?;
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'CONFIRMED', confirmed_at = now()
          WHERE id = $1 AND status = 'PAYMENT_SUBMITTED' RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(_) = b else {
        return Err(stale(&mut tx, id).await);
    };
    sqlx::query(
        "UPDATE payments SET review = 'VERIFIED', status = 'PAID', verified_at = now(), verified_by = $2, paid_at = now()
          WHERE booking_id = $1 AND review = 'SUBMITTED'",
    )
    .bind(id)
    .bind(by)
    .execute(&mut *tx)
    .await?;
    recompute_payment_status(&mut tx, id).await?;
    let b: Booking = sqlx::query_as(concat!(
        "SELECT ",
        crate::booking_cols!(),
        " FROM bookings WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(b)
}

/// The money didn't arrive (or the TrxID is wrong): back to waiting for payment, with a fresh
/// window and a new payment link.
pub async fn reject_payment(pool: &PgPool, id: Uuid) -> AppResult<Approved> {
    let mut tx = pool.begin().await?;
    let pay_token = new_token();
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'AWAITING_PAYMENT', payment_expires_at = now() + make_interval(hours => $2), pay_token_hash = $3
          WHERE id = $1 AND status = 'PAYMENT_SUBMITTED' RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .bind(PAY_WINDOW_HOURS)
    .bind(token_hash(&pay_token))
    .fetch_optional(&mut *tx)
    .await?;
    let Some(booking) = b else {
        return Err(stale(&mut tx, id).await);
    };
    sqlx::query("UPDATE payments SET review = 'REJECTED', updated_at = now() WHERE booking_id = $1 AND review = 'SUBMITTED'")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Approved { booking, pay_token })
}

/// Record the remaining balance as received (amount computed here).
pub async fn record_balance(
    pool: &PgPool,
    id: Uuid,
    by: Uuid,
    method: &str,
) -> AppResult<(Booking, i64)> {
    let mut tx = pool.begin().await?;
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT status, total_amount FROM bookings WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (status, total) = row.ok_or_else(|| AppError::not_found("Booking"))?;
    if status != "CONFIRMED" && status != "COMPLETED" {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "INVALID_STATE",
            format!(
                "The booking is {}, so no balance is due.",
                status_label(&status)
            ),
        )
        .with_data(serde_json::json!({ "status": status })));
    }
    let due = total - verified_paid(&mut tx, id).await?;
    if due <= 0 {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "ALREADY_HANDLED",
            "The balance has already been received.",
        )
        .with_data(serde_json::json!({ "status": status })));
    }
    sqlx::query(
        "INSERT INTO payments (booking_id, amount, method, status, kind, review, verified_at, verified_by, paid_at)
         VALUES ($1, $2, $3, 'PAID', 'BALANCE', 'VERIFIED', now(), $4, now())",
    )
    .bind(id)
    .bind(due)
    .bind(method)
    .bind(by)
    .execute(&mut *tx)
    .await?;
    recompute_payment_status(&mut tx, id).await?;
    let b: Booking = sqlx::query_as(concat!(
        "SELECT ",
        crate::booking_cols!(),
        " FROM bookings WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((b, due))
}

/// Replace the guest's payment link (e.g. the email never arrived). Only while waiting for
/// payment; the old link stops working.
pub async fn new_pay_link(pool: &PgPool, id: Uuid) -> AppResult<Approved> {
    let pay_token = new_token();
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET pay_token_hash = $2 WHERE id = $1 AND status = 'AWAITING_PAYMENT' RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .bind(token_hash(&pay_token))
    .fetch_optional(pool)
    .await?;
    match b {
        Some(booking) => Ok(Approved { booking, pay_token }),
        None => {
            let mut conn = pool.acquire().await?;
            Err(already_handled(&current_status(&mut conn, id).await?))
        }
    }
}
