//! Pure stay-rule validation and pricing (no I/O).

use chrono::NaiveDate;
use serde::Serialize;
use utoipa::ToSchema;

use crate::dates::{add_days, nights_between};

pub const MAX_ADVANCE_DAYS: i64 = 540;

#[derive(Debug, Clone, Copy)]
pub struct StayRules {
    pub min_nights: i32,
    pub max_nights: i32,
    pub max_guests: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RuleViolation {
    pub field: &'static str,
    pub message: String,
}

pub fn check_stay_rules(
    r: StayRules,
    check_in: NaiveDate,
    check_out: NaiveDate,
    guests: i32,
    today: NaiveDate,
    allow_past: bool,
) -> Option<RuleViolation> {
    let v = |field, message: String| Some(RuleViolation { field, message });
    if !allow_past && check_in < today {
        return v("checkIn", "Check-in date cannot be in the past".into());
    }
    if check_out <= check_in {
        return v("checkOut", "Check-out must be after check-in".into());
    }
    if check_in > add_days(today, MAX_ADVANCE_DAYS) {
        return v("checkIn", "That date is too far in advance".into());
    }
    let nights = nights_between(check_in, check_out);
    if nights < r.min_nights as i64 {
        let s = if r.min_nights == 1 { "" } else { "s" };
        return v(
            "checkOut",
            format!("Minimum stay is {} night{s}", r.min_nights),
        );
    }
    if nights > r.max_nights as i64 {
        return v(
            "checkOut",
            format!("Maximum stay is {} nights", r.max_nights),
        );
    }
    if guests < 1 {
        return v("guests", "At least 1 guest".into());
    }
    if guests > r.max_guests {
        return v(
            "guests",
            format!("This property accommodates up to {} guests", r.max_guests),
        );
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PriceQuote {
    pub nights: i64,
    pub nightly_rate: i64,
    pub subtotal: i64,
    pub cleaning_fee: i64,
    pub total: i64,
}

/// All amounts in whole BDT. Seasonal pricing can later replace `nightly * nights` here.
pub fn quote(
    nightly_price: i64,
    cleaning_fee: i64,
    check_in: NaiveDate,
    check_out: NaiveDate,
) -> Option<PriceQuote> {
    let nights = nights_between(check_in, check_out);
    if nights <= 0 {
        return None;
    }
    let subtotal = nightly_price.checked_mul(nights)?;
    Some(PriceQuote {
        nights,
        nightly_rate: nightly_price,
        subtotal,
        cleaning_fee,
        total: subtotal.checked_add(cleaning_fee)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    const R: StayRules = StayRules {
        min_nights: 2,
        max_nights: 30,
        max_guests: 4,
    };
    const TODAY: &str = "2026-06-10";

    #[test]
    fn min_stay() {
        let e = check_stay_rules(R, d("2026-07-01"), d("2026-07-02"), 2, d(TODAY), false).unwrap();
        assert_eq!(e.message, "Minimum stay is 2 nights");
        assert!(
            check_stay_rules(R, d("2026-07-01"), d("2026-07-03"), 2, d(TODAY), false).is_none()
        );
    }

    #[test]
    fn other_rules() {
        assert_eq!(
            check_stay_rules(R, d("2026-07-01"), d("2026-08-01"), 2, d(TODAY), false)
                .unwrap()
                .field,
            "checkOut"
        );
        assert_eq!(
            check_stay_rules(R, d("2026-07-01"), d("2026-07-05"), 5, d(TODAY), false)
                .unwrap()
                .field,
            "guests"
        );
        assert_eq!(
            check_stay_rules(R, d("2026-06-09"), d("2026-06-12"), 2, d(TODAY), false)
                .unwrap()
                .field,
            "checkIn"
        );
        assert_eq!(
            check_stay_rules(R, d("2026-07-05"), d("2026-07-01"), 2, d(TODAY), false)
                .unwrap()
                .field,
            "checkOut"
        );
        assert!(
            check_stay_rules(R, d("2026-06-10"), d("2026-06-12"), 2, d(TODAY), false).is_none()
        );
        assert_eq!(
            check_stay_rules(R, d("2028-06-10"), d("2028-06-12"), 2, d(TODAY), false)
                .unwrap()
                .field,
            "checkIn"
        );
    }

    #[test]
    fn pricing() {
        assert_eq!(
            quote(4500, 800, d("2026-12-30"), d("2027-01-02")),
            Some(PriceQuote {
                nights: 3,
                nightly_rate: 4500,
                subtotal: 13500,
                cleaning_fee: 800,
                total: 14300
            })
        );
        assert_eq!(quote(1, 0, d("2026-01-01"), d("2026-01-01")), None);
    }
}
