//! Date-only helpers. Stay dates are `NaiveDate`s in the property's timezone and ranges
//! are half-open `[start, end)`: the end (checkout) day is not occupied.

use chrono::{DateTime, Days, NaiveDate, Utc};
use chrono_tz::Tz;

pub const DEFAULT_TZ: Tz = chrono_tz::Asia::Dhaka;

pub fn parse_tz(name: &str) -> Tz {
    name.parse().unwrap_or(DEFAULT_TZ)
}

/// Today's calendar date in `tz` at instant `now`.
pub fn today_in(tz: Tz, now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&tz).date_naive()
}

pub fn add_days(d: NaiveDate, n: i64) -> NaiveDate {
    if n >= 0 {
        d.checked_add_days(Days::new(n as u64))
            .expect("date overflow")
    } else {
        d.checked_sub_days(Days::new((-n) as u64))
            .expect("date underflow")
    }
}

pub fn nights_between(check_in: NaiveDate, check_out: NaiveDate) -> i64 {
    (check_out - check_in).num_days()
}

/// Half-open overlap: [a_start, a_end) ∩ [b_start, b_end) ≠ ∅
pub fn ranges_overlap(
    a_start: NaiveDate,
    a_end: NaiveDate,
    b_start: NaiveDate,
    b_end: NaiveDate,
) -> bool {
    a_start < b_end && b_start < a_end
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn nights_across_boundaries() {
        assert_eq!(nights_between(d("2026-12-30"), d("2027-01-02")), 3);
        assert_eq!(nights_between(d("2028-02-28"), d("2028-03-01")), 2);
        assert_eq!(add_days(d("2026-12-31"), 1), d("2027-01-01"));
        assert_eq!(add_days(d("2026-03-01"), -1), d("2026-02-28"));
    }

    #[test]
    fn half_open_ranges() {
        assert!(!ranges_overlap(
            d("2026-05-01"),
            d("2026-05-03"),
            d("2026-05-03"),
            d("2026-05-05")
        ));
        assert!(ranges_overlap(
            d("2026-05-01"),
            d("2026-05-04"),
            d("2026-05-03"),
            d("2026-05-05")
        ));
        assert!(ranges_overlap(
            d("2026-05-02"),
            d("2026-05-03"),
            d("2026-05-01"),
            d("2026-05-10")
        ));
    }

    #[test]
    fn today_is_computed_in_dhaka() {
        let now: DateTime<Utc> = "2026-06-01T20:30:00Z".parse().unwrap();
        assert_eq!(today_in(DEFAULT_TZ, now), d("2026-06-02"));
        assert_eq!(today_in(chrono_tz::UTC, now), d("2026-06-01"));
    }
}
