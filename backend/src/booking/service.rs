//! Transactional booking operations. Every write that can make dates unavailable takes the
//! property's advisory lock, re-checks all three availability sources, then writes. The
//! `bookings_no_overlap` EXCLUDE constraint is the final backstop (SQLSTATE 23P01).

use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use super::availability::{Conflict, find_conflicts, lock_property_calendar};
use super::rules::{StayRules, check_stay_rules, quote};
use crate::dates::{parse_tz, today_in};
use crate::error::{AppError, AppResult, sqlstate};

#[derive(Debug, Clone, FromRow, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Booking {
    pub id: Uuid,
    pub reference: String,
    pub property_id: Uuid,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub nights: i32,
    pub guests: i32,
    pub guest_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub guest_message: Option<String>,
    pub nightly_rate: i64,
    pub subtotal: i64,
    pub cleaning_fee: i64,
    pub total_amount: i64,
    pub currency: String,
    pub status: String,
    pub payment_status: String,
    pub source: String,
    pub internal_notes: Option<String>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub cancel_reason: Option<String>,
    /// Paid first (20% for stays of 7+ nights, otherwise the full total)
    pub deposit_amount: i64,
    /// Paid at check-in
    pub balance_amount: i64,
    /// Answer the request by this time
    pub approval_expires_at: Option<DateTime<Utc>>,
    /// Guest must submit payment by this time once approved
    pub payment_expires_at: Option<DateTime<Utc>>,
    pub approved_at: Option<DateTime<Utc>>,
    pub rejected_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Coupon the guest applied (already taken off the total)
    pub coupon_code: Option<String>,
    /// Taka taken off by the coupon; total_amount + discount_amount is the price before it
    pub discount_amount: i64,
}

/// Statuses that hold the dates (also the `bookings_no_overlap` constraint's WHERE).
#[macro_export]
macro_rules! held_statuses {
    () => {
        "('AWAITING_PAYMENT','PAYMENT_SUBMITTED','CONFIRMED','COMPLETED')"
    };
}

/// Stays of this many nights or more pay a deposit first; shorter stays pay in full.
pub const DEPOSIT_MIN_NIGHTS: i32 = 7;
pub const DEPOSIT_PERCENT: i64 = 20;

/// (deposit, balance) in whole taka. The deposit is rounded up.
pub fn split_deposit(total: i64, nights: i32) -> (i64, i64) {
    if nights >= DEPOSIT_MIN_NIGHTS {
        let deposit = (total * DEPOSIT_PERCENT + 99) / 100;
        (deposit, total - deposit)
    } else {
        (total, 0)
    }
}

#[macro_export]
macro_rules! booking_cols {
    () => {
        "id, reference, property_id, check_in, check_out, nights, guests, guest_name, guest_email, guest_phone, guest_message, nightly_rate, subtotal, cleaning_fee, total_amount, currency, status, payment_status, source, internal_notes, confirmed_at, cancelled_at, cancel_reason, deposit_amount, balance_amount, approval_expires_at, payment_expires_at, approved_at, rejected_at, created_at, updated_at, coupon_code, discount_amount"
    };
}

#[derive(Debug, Clone)]
pub struct NewBooking {
    pub property_id: Uuid,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub guests: i32,
    pub guest_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub guest_message: Option<String>,
    pub internal_notes: Option<String>,
    /// Guest account that made the request (signed-in website bookings).
    pub guest_id: Option<Uuid>,
    /// Personal details + ID photo (required for website requests; saved in the same transaction).
    pub details: Option<crate::booking::details::GuestDetails>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Website,
    Admin,
}

const REF_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789"; // no 0/O/1/I

pub fn generate_reference() -> String {
    let mut s = String::from("LS-");
    for _ in 0..8 {
        s.push(REF_ALPHABET[rand::random_range(0..REF_ALPHABET.len())] as char);
    }
    s
}

pub fn unavailable_error(message: &str, conflicts: &[Conflict]) -> AppError {
    let e = AppError::new(StatusCode::CONFLICT, "DATES_UNAVAILABLE", message).with_field("checkIn");
    if conflicts.is_empty() {
        e
    } else {
        e.with_data(serde_json::json!({ "conflicts": conflicts }))
    }
}

fn map_overlap(e: sqlx::Error, msg: &str) -> AppError {
    if sqlstate(&e).as_deref() == Some("23P01") {
        unavailable_error(msg, &[])
    } else {
        AppError::Db(e)
    }
}

#[derive(FromRow)]
struct PropRules {
    status: String,
    nightly_price: i64,
    cleaning_fee: i64,
    currency: String,
    min_nights: i32,
    max_nights: i32,
    max_guests: i32,
    timezone: String,
}

/// Create a PENDING request (website) or a CONFIRMED booking (admin, `confirm = true`).
pub async fn create_booking(
    pool: &PgPool,
    input: &NewBooking,
    source: Source,
    confirm: bool,
    now: DateTime<Utc>,
) -> AppResult<Booking> {
    let p: PropRules = sqlx::query_as(
        "SELECT status, nightly_price, cleaning_fee, currency, min_nights, max_nights, max_guests, timezone FROM properties WHERE id = $1",
    )
    .bind(input.property_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "PROPERTY_NOT_FOUND", "This property is not available for booking"))?;

    if p.status != "ACTIVE" && source == Source::Website {
        return Err(AppError::new(
            StatusCode::NOT_FOUND,
            "PROPERTY_NOT_FOUND",
            "This property is not available for booking",
        ));
    }
    if p.nightly_price <= 0 && source == Source::Website {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "RULE_VIOLATION",
            "This property is not open for online booking requests yet. Please contact us directly.",
        ));
    }
    let today = today_in(parse_tz(&p.timezone), now);
    let rules = StayRules {
        min_nights: p.min_nights,
        max_nights: p.max_nights,
        max_guests: p.max_guests,
    };
    if let Some(v) = check_stay_rules(
        rules,
        input.check_in,
        input.check_out,
        input.guests,
        today,
        false,
    ) {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "RULE_VIOLATION",
            v.message,
        )
        .with_field(v.field));
    }
    let price = quote(
        p.nightly_price,
        p.cleaning_fee,
        input.check_in,
        input.check_out,
    )
    .ok_or_else(|| AppError::bad_request("Invalid stay length"))?;

    let mut tx = pool.begin().await?;
    lock_property_calendar(&mut tx, input.property_id).await?;
    super::flow::expire_stale_holds(&mut tx, Some(input.property_id)).await?;
    let conflicts = find_conflicts(
        &mut tx,
        input.property_id,
        input.check_in,
        input.check_out,
        None,
    )
    .await?;
    if !conflicts.is_empty() {
        return Err(unavailable_error(
            "Sorry, some of those dates are no longer available. Please choose different dates.",
            &conflicts,
        ));
    }

    let status = if confirm {
        "CONFIRMED"
    } else {
        "PENDING_APPROVAL"
    };
    let (deposit, balance) = split_deposit(price.total, price.nights as i32);
    let source_s = if source == Source::Admin {
        "ADMIN"
    } else {
        "WEBSITE"
    };
    let sql: &'static str = concat!("INSERT INTO bookings (reference, property_id, check_in, check_out, nights, guests, guest_name, guest_email, guest_phone,
             guest_message, internal_notes, nightly_rate, subtotal, cleaning_fee, total_amount, currency, status, source, confirmed_at, guest_id,
             deposit_amount, balance_amount, approval_expires_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18, CASE WHEN $17 = 'CONFIRMED' THEN now() END, $19,
             $20, $21, CASE WHEN $17 = 'PENDING_APPROVAL' THEN now() + interval '24 hours' END)
         -- Only the reference's unique index is targeted: exclusion-constraint violations
         -- (double bookings) must still raise.
         ON CONFLICT (reference) DO NOTHING
         RETURNING ", crate::booking_cols!(), "");
    let mut booking = None;
    for _ in 0..5 {
        let res = sqlx::query_as::<_, Booking>(sql)
            .bind(generate_reference())
            .bind(input.property_id)
            .bind(input.check_in)
            .bind(input.check_out)
            .bind(price.nights as i32)
            .bind(input.guests)
            .bind(&input.guest_name)
            .bind(&input.guest_email)
            .bind(&input.guest_phone)
            .bind(&input.guest_message)
            .bind(&input.internal_notes)
            .bind(price.nightly_rate)
            .bind(price.subtotal)
            .bind(price.cleaning_fee)
            .bind(price.total)
            .bind(&p.currency)
            .bind(status)
            .bind(source_s)
            .bind(input.guest_id)
            .bind(deposit)
            .bind(balance)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| {
                map_overlap(
                    e,
                    "Those dates were just booked. Please choose different dates.",
                )
            })?;
        if res.is_some() {
            booking = res;
            break;
        } // else: reference collision → try a new reference
    }
    let booking = booking.ok_or_else(|| {
        AppError::Other(anyhow::anyhow!("could not allocate a booking reference"))
    })?;
    if let Some(d) = &input.details {
        crate::booking::details::insert(&mut tx, booking.id, d).await?;
    }
    tx.commit().await.map_err(|e| {
        map_overlap(
            e,
            "Those dates were just booked. Please choose different dates.",
        )
    })?;
    Ok(booking)
}

pub async fn complete_booking(
    pool: &PgPool,
    booking_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Booking> {
    let row: Option<(String, NaiveDate, String)> = sqlx::query_as(
        "SELECT b.status, b.check_out, p.timezone FROM bookings b JOIN properties p ON p.id = b.property_id WHERE b.id = $1",
    )
    .bind(booking_id)
    .fetch_optional(pool)
    .await?;
    let (status, check_out, tz) = row.ok_or_else(|| AppError::not_found("Booking"))?;
    if status != "CONFIRMED" {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "INVALID_STATE",
            "Only confirmed bookings can be completed",
        ));
    }
    if check_out > today_in(parse_tz(&tz), now) {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "INVALID_STATE",
            "A booking can be marked completed on or after its checkout date",
        ));
    }
    Ok(sqlx::query_as(concat!("UPDATE bookings SET status = 'COMPLETED' WHERE id = $1 AND status = 'CONFIRMED' RETURNING ", crate::booking_cols!(), ""))
        .bind(booking_id)
        .fetch_one(pool)
        .await?)
}

/// Mark confirmed bookings whose checkout date has passed as COMPLETED.
pub async fn auto_complete(pool: &PgPool, now: DateTime<Utc>) -> sqlx::Result<u64> {
    let today = today_in(crate::dates::DEFAULT_TZ, now);
    Ok(sqlx::query(
        "UPDATE bookings SET status = 'COMPLETED' WHERE status = 'CONFIRMED' AND check_out <= $1",
    )
    .bind(today)
    .execute(pool)
    .await?
    .rows_affected())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reference_format() {
        let r = super::generate_reference();
        assert_eq!(r.len(), 11);
        assert!(r.starts_with("LS-"));
        assert!(r[3..].bytes().all(|b| super::REF_ALPHABET.contains(&b)));
    }
}
