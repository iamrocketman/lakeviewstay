//! Availability = confirmed/completed direct bookings ∪ events from ACTIVE external
//! calendars ∪ manual blocks. PENDING requests never hold dates.

use chrono::NaiveDate;
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ConflictKind {
    Booking,
    External,
    Block,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Conflict {
    pub kind: ConflictKind,
    pub id: Uuid,
    pub start: NaiveDate,
    /// exclusive
    pub end: NaiveDate,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct DateRange {
    pub start: NaiveDate,
    /// exclusive
    pub end: NaiveDate,
}

/// All conflicts with [check_in, check_out). Overlap: existing.start < req.end AND existing.end > req.start
pub async fn find_conflicts(
    conn: &mut PgConnection,
    property_id: Uuid,
    check_in: NaiveDate,
    check_out: NaiveDate,
    exclude_booking: Option<Uuid>,
) -> sqlx::Result<Vec<Conflict>> {
    let rows: Vec<(String, Uuid, NaiveDate, NaiveDate, String)> = sqlx::query_as(concat!(
        r#"
        SELECT 'booking', id, check_in, check_out, 'Direct booking ' || reference
          FROM bookings
         WHERE property_id = $1 AND status IN "#, crate::held_statuses!(), r#"
           -- an approved guest whose time to pay has run out no longer holds the dates
           AND NOT (status = 'AWAITING_PAYMENT' AND payment_expires_at < now())
           AND check_in < $3 AND check_out > $2
           AND ($4::uuid IS NULL OR id <> $4)
        UNION ALL
        SELECT 'external', e.id, e.start_date, e.end_date, c.name || ': ' || COALESCE(NULLIF(e.summary, ''), 'Blocked')
          FROM external_calendar_events e JOIN external_calendars c ON c.id = e.calendar_id
         WHERE e.property_id = $1 AND c.is_active
           AND e.start_date < $3 AND e.end_date > $2
        UNION ALL
        SELECT 'block', id, start_date, end_date, 'Manual block' || COALESCE(': ' || NULLIF(reason, ''), '')
          FROM blocked_dates
         WHERE property_id = $1 AND start_date < $3 AND end_date > $2
        ORDER BY 3
        "#
    ))
    .bind(property_id)
    .bind(check_in)
    .bind(check_out)
    .bind(exclude_booking)
    .fetch_all(conn)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(k, id, start, end, label)| Conflict {
            kind: match k.as_str() {
                "booking" => ConflictKind::Booking,
                "external" => ConflictKind::External,
                _ => ConflictKind::Block,
            },
            id,
            start,
            end,
            label,
        })
        .collect())
}

/// Merge overlapping or adjacent half-open ranges.
pub fn merge_ranges(mut ranges: Vec<DateRange>) -> Vec<DateRange> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<DateRange> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => {
                if r.end > last.end {
                    last.end = r.end;
                }
            }
            _ => out.push(r),
        }
    }
    out
}

/// Unavailable ranges without source details (for the public calendar). UI hint only —
/// the server always re-checks inside a locked transaction.
pub async fn unavailable_ranges(
    conn: &mut PgConnection,
    property_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<Vec<DateRange>> {
    let c = find_conflicts(conn, property_id, from, to, None).await?;
    Ok(merge_ranges(
        c.into_iter()
            .map(|c| DateRange {
                start: c.start.max(from),
                end: c.end.min(to),
            })
            .collect(),
    ))
}

/// Serialise availability-changing writes for one property. Transaction-scoped, so it is
/// released at COMMIT/ROLLBACK (also safe behind a transaction-mode pooler).
pub async fn lock_property_calendar(
    conn: &mut PgConnection,
    property_id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))::text")
        .bind(format!("lakeviewstay:property:{property_id}"))
        .execute(conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(a: &str, b: &str) -> DateRange {
        DateRange {
            start: a.parse().unwrap(),
            end: b.parse().unwrap(),
        }
    }
    #[test]
    fn merges() {
        assert_eq!(
            merge_ranges(vec![
                r("2026-01-05", "2026-01-07"),
                r("2026-01-01", "2026-01-03"),
                r("2026-01-03", "2026-01-04"),
                r("2026-01-06", "2026-01-09")
            ]),
            vec![r("2026-01-01", "2026-01-04"), r("2026-01-05", "2026-01-09")]
        );
    }
}
