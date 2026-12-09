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
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[macro_export]
macro_rules! booking_cols {
    () => {
        "id, reference, property_id, check_in, check_out, nights, guests, guest_name, guest_email, guest_phone, guest_message, nightly_rate, subtotal, cleaning_fee, total_amount, currency, status, payment_status, source, internal_notes, confirmed_at, cancelled_at, cancel_reason, created_at, updated_at"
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

    let status = if confirm { "CONFIRMED" } else { "PENDING" };
    let source_s = if source == Source::Admin {
        "ADMIN"
    } else {
        "WEBSITE"
    };
    let sql: &'static str = concat!("INSERT INTO bookings (reference, property_id, check_in, check_out, nights, guests, guest_name, guest_email, guest_phone,
             guest_message, internal_notes, nightly_rate, subtotal, cleaning_fee, total_amount, currency, status, source, confirmed_at, guest_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18, CASE WHEN $17 = 'CONFIRMED' THEN now() END, $19)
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

/// Admin confirms a PENDING request; imported Airbnb events and manual blocks also prevent it.
pub async fn confirm_booking(pool: &PgPool, booking_id: Uuid) -> AppResult<Booking> {
    let property_id: Uuid = sqlx::query_scalar("SELECT property_id FROM bookings WHERE id = $1")
        .bind(booking_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::not_found("Booking"))?;

    let mut tx = pool.begin().await?;
    lock_property_calendar(&mut tx, property_id).await?;
    let b: Booking = sqlx::query_as(concat!(
        "SELECT ",
        crate::booking_cols!(),
        " FROM bookings WHERE id = $1 FOR UPDATE"
    ))
    .bind(booking_id)
    .fetch_one(&mut *tx)
    .await?;
    if b.status != "PENDING" {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "INVALID_STATE",
            format!(
                "Only pending requests can be confirmed (this one is {})",
                b.status.to_lowercase()
            ),
        ));
    }
    let conflicts =
        find_conflicts(&mut tx, b.property_id, b.check_in, b.check_out, Some(b.id)).await?;
    if !conflicts.is_empty() {
        let labels: Vec<_> = conflicts.iter().map(|c| c.label.clone()).collect();
        return Err(unavailable_error(
            &format!("Cannot confirm: dates conflict with {}", labels.join("; ")),
            &conflicts,
        ));
    }
    let updated: Booking = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'CONFIRMED', confirmed_at = now() WHERE id = $1 RETURNING ",
        crate::booking_cols!(),
        ""
    ))
    .bind(b.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| map_overlap(e, "Cannot confirm: dates overlap another confirmed booking"))?;
    tx.commit()
        .await
        .map_err(|e| map_overlap(e, "Cannot confirm: dates overlap another confirmed booking"))?;
    Ok(updated)
}

pub async fn cancel_booking(
    pool: &PgPool,
    booking_id: Uuid,
    reason: Option<String>,
) -> AppResult<Booking> {
    let b: Option<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET status = 'CANCELLED', cancelled_at = now(), cancel_reason = $2
          WHERE id = $1 AND status IN ('PENDING','CONFIRMED') RETURNING ",
        crate::booking_cols!(),
        ""
    ))
    .bind(booking_id)
    .bind(reason.filter(|r| !r.trim().is_empty()))
    .fetch_optional(pool)
    .await?;
    match b {
        Some(b) => Ok(b),
        None => {
            let exists: Option<String> =
                sqlx::query_scalar("SELECT status FROM bookings WHERE id = $1")
                    .bind(booking_id)
                    .fetch_optional(pool)
                    .await?;
            match exists {
                None => Err(AppError::not_found("Booking")),
                Some(s) => Err(AppError::new(
                    StatusCode::CONFLICT,
                    "INVALID_STATE",
                    format!("A {} booking cannot be cancelled", s.to_lowercase()),
                )),
            }
        }
    }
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
