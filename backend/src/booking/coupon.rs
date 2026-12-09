//! Coupon codes. A guest applies one on the payment page before sending money; the
//! discount comes off the booking's total (and so its deposit and balance), all worked out
//! here. Once a payment has been reported the code is locked in.

use axum::http::StatusCode;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::flow::already_handled;
use super::service::{Booking, split_deposit};
use crate::error::{AppError, AppResult};

/// Normalise what a guest or host typed: trimmed, upper-case, no inner spaces.
pub fn normalise(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase()
}

pub fn valid_code(code: &str) -> bool {
    (3..=30).contains(&code.len())
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Taka off `base` (the price before any coupon). Never takes the total below ৳1, because
/// the guest still sends a payment the host verifies (and payment amounts can't be zero).
pub fn discount(kind: &str, value: i64, base: i64) -> i64 {
    let raw = match kind {
        "PERCENT" => base * value.clamp(0, 100) / 100,
        _ => value.max(0),
    };
    raw.min((base - 1).max(0))
}

fn bad(msg: &'static str) -> AppError {
    AppError::new(StatusCode::UNPROCESSABLE_ENTITY, "COUPON_INVALID", msg).with_field("couponCode")
}

/// Lock the booking and make sure its price can still change: approved, payment window
/// open, and nothing reported or received yet.
async fn lock_payable(conn: &mut PgConnection, id: Uuid) -> AppResult<(i64, i32, String)> {
    let row: Option<(String, i64, i64, i32, bool, bool)> = sqlx::query_as(
        "SELECT status, total_amount, discount_amount, nights, payment_expires_at > now(),
                EXISTS (SELECT 1 FROM payments p WHERE p.booking_id = b.id AND p.review IN ('SUBMITTED', 'VERIFIED'))
           FROM bookings b WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, total, disc, nights, open, paid)) = row else {
        return Err(AppError::not_found("Booking"));
    };
    if status != "AWAITING_PAYMENT" || paid {
        return Err(already_handled(&status));
    }
    if !open {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "PAYMENT_WINDOW_CLOSED",
            "The time to pay for this booking has passed. Please contact us.",
        ));
    }
    Ok((total + disc, nights, status))
}

async fn set_price(
    conn: &mut PgConnection,
    id: Uuid,
    base: i64,
    nights: i32,
    disc: i64,
    coupon: Option<(Uuid, &str)>,
) -> AppResult<Booking> {
    let total = base - disc;
    let (deposit, balance) = split_deposit(total, nights);
    Ok(sqlx::query_as(concat!(
        "UPDATE bookings SET total_amount = $2, deposit_amount = $3, balance_amount = $4, discount_amount = $5,
                coupon_id = $6, coupon_code = $7, updated_at = now()
          WHERE id = $1 RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .bind(total)
    .bind(deposit)
    .bind(balance)
    .bind(disc)
    .bind(coupon.map(|c| c.0))
    .bind(coupon.map(|c| c.1.to_string()))
    .fetch_one(conn)
    .await?)
}

/// Apply (or replace) the coupon on an approved, unpaid booking.
pub async fn apply(pool: &PgPool, id: Uuid, code: &str) -> AppResult<Booking> {
    let code = normalise(code);
    if !valid_code(&code) {
        return Err(bad("Enter the coupon code exactly as you received it"));
    }
    let mut tx = pool.begin().await?;
    let (base, nights, _) = lock_payable(&mut tx, id).await?;
    // Lock the coupon so two guests can't both take its last use.
    let c: Option<(Uuid, String, i64, Option<i32>, bool, bool)> = sqlx::query_as(
        "SELECT id, kind, value, max_uses, active, expires_at IS NOT NULL AND expires_at <= now()
           FROM coupons WHERE code = $1 FOR UPDATE",
    )
    .bind(&code)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((cid, kind, value, max_uses, active, expired)) = c else {
        return Err(bad("This coupon code is not valid"));
    };
    if !active {
        return Err(bad("This coupon code is not valid"));
    }
    if expired {
        return Err(bad("This coupon code has expired"));
    }
    if let Some(max) = max_uses {
        let used: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM bookings WHERE coupon_id = $1 AND id <> $2 AND status NOT IN ('REJECTED', 'CANCELLED')",
        )
        .bind(cid)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if used >= i64::from(max) {
            return Err(bad("This coupon code has already been used up"));
        }
    }
    let disc = discount(&kind, value, base);
    let b = set_price(&mut tx, id, base, nights, disc, Some((cid, &code))).await?;
    tx.commit().await?;
    Ok(b)
}

/// Take the coupon off again (back to the full price).
pub async fn remove(pool: &PgPool, id: Uuid) -> AppResult<Booking> {
    let mut tx = pool.begin().await?;
    let (base, nights, _) = lock_payable(&mut tx, id).await?;
    let b = set_price(&mut tx, id, base, nights, 0, None).await?;
    tx.commit().await?;
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discounts() {
        assert_eq!(discount("PERCENT", 10, 8000), 800);
        assert_eq!(discount("PERCENT", 15, 999), 149); // whole taka, rounded down
        assert_eq!(discount("AMOUNT", 500, 8000), 500);
        // never below ৳1
        assert_eq!(discount("PERCENT", 100, 8000), 7999);
        assert_eq!(discount("AMOUNT", 9000, 8000), 7999);
    }

    #[test]
    fn codes() {
        assert_eq!(normalise(" save 10 "), "SAVE10");
        assert!(valid_code("EID-2027"));
        assert!(!valid_code("AB"));
        assert!(!valid_code("SAVE%"));
    }
}
