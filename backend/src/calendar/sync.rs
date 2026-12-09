//! iCal synchronisation.
//!
//! LIMITS (inherent to iCal, not this code): it is periodic polling, never real-time;
//! Airbnb refreshes its export every few hours and imports ours on its own schedule; only
//! dates are exchanged — no guest details, prices or reservation management.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use super::export::{ExportEvent, build_ics};
use super::fetch::FeedSource;
use super::parse::parse_ics;
use crate::booking::availability::lock_property_calendar;
use crate::dates::{add_days, parse_tz, ranges_overlap, today_in};

const PAST_KEEP_DAYS: i64 = 60;
const FUTURE_KEEP_DAYS: i64 = 800;

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub calendar_id: Uuid,
    pub ok: bool,
    pub added: i32,
    pub updated: i32,
    pub removed: i32,
    pub conflicts: i32,
    pub message: Option<String>,
}

/// Imported events that look like real reservations (vs. "Not available" blocks, which
/// include Airbnb's echo of our own export).
pub(crate) fn looks_like_reservation(summary: &str) -> bool {
    let s = summary.to_ascii_lowercase();
    s.contains("reserved")
        || s.contains("reservation")
        || s.contains("booking")
        || s.contains("booked")
}

#[derive(FromRow)]
struct CalRow {
    id: Uuid,
    property_id: Uuid,
    url: String,
    timezone: String,
}

#[derive(FromRow)]
struct EventRow {
    id: Uuid,
    uid: String,
    summary: String,
    start_date: NaiveDate,
    end_date: NaiveDate,
}

pub async fn sync_calendar(
    pool: &PgPool,
    source: &dyn FeedSource,
    calendar_id: Uuid,
    trigger: &str,
    now: DateTime<Utc>,
) -> SyncResult {
    let mut result = SyncResult {
        calendar_id,
        ok: false,
        added: 0,
        updated: 0,
        removed: 0,
        conflicts: 0,
        message: None,
    };
    let cal: Option<CalRow> = match sqlx::query_as(
        "SELECT c.id, c.property_id, c.url, p.timezone FROM external_calendars c JOIN properties p ON p.id = c.property_id WHERE c.id = $1",
    )
    .bind(calendar_id)
    .fetch_optional(pool)
    .await
    {
        Ok(c) => c,
        Err(e) => {
            result.message = Some(format!("database error: {e}"));
            return result;
        }
    };
    let Some(cal) = cal else {
        result.message = Some("Calendar not found".into());
        return result;
    };
    let started_at = Utc::now();

    match run_sync(pool, source, &cal, now).await {
        Ok((added, updated, removed, conflicts, count, warnings)) => {
            let mut parts = vec![format!("{count} event(s) in feed")];
            if conflicts > 0 {
                parts.push(format!("{conflicts} imported reservation(s) overlap confirmed direct bookings — review now"));
            }
            parts.extend(warnings.into_iter().take(3));
            let message = parts.join(" · ");
            let _ = sqlx::query(
                "UPDATE external_calendars SET last_sync_at = $2, last_success_at = $2, last_error = NULL, last_event_count = $3 WHERE id = $1",
            )
            .bind(cal.id)
            .bind(started_at)
            .bind(count)
            .execute(pool)
            .await;
            log(
                pool,
                cal.id,
                trigger,
                true,
                &message,
                (added, updated, removed, conflicts),
                started_at,
            )
            .await;
            SyncResult {
                calendar_id,
                ok: true,
                added,
                updated,
                removed,
                conflicts,
                message: Some(message),
            }
        }
        Err(message) => {
            tracing::warn!(calendar_id = %cal.id, error = %message, "calendar sync failed");
            // Fail closed: previously imported events stay, so dates remain blocked.
            let _ = sqlx::query(
                "UPDATE external_calendars SET last_sync_at = $2, last_error = $3 WHERE id = $1",
            )
            .bind(cal.id)
            .bind(started_at)
            .bind(&message)
            .execute(pool)
            .await;
            log(
                pool,
                cal.id,
                trigger,
                false,
                &message,
                (0, 0, 0, 0),
                started_at,
            )
            .await;
            result.message = Some(message);
            result
        }
    }
}

async fn log(
    pool: &PgPool,
    cal: Uuid,
    trigger: &str,
    ok: bool,
    message: &str,
    c: (i32, i32, i32, i32),
    started_at: DateTime<Utc>,
) {
    let r = sqlx::query(
        "INSERT INTO calendar_sync_logs (calendar_id, trigger, ok, message, added, updated, removed, conflicts, started_at, finished_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9, now())",
    )
    .bind(cal)
    .bind(trigger)
    .bind(ok)
    .bind(message.chars().take(1000).collect::<String>())
    .bind(c.0)
    .bind(c.1)
    .bind(c.2)
    .bind(c.3)
    .bind(started_at)
    .execute(pool)
    .await;
    if let Err(e) = r {
        tracing::error!(error = %e, "failed to write sync log");
    }
}

type SyncCounts = (i32, i32, i32, i32, i32, Vec<String>);

async fn run_sync(
    pool: &PgPool,
    source: &dyn FeedSource,
    cal: &CalRow,
    now: DateTime<Utc>,
) -> Result<SyncCounts, String> {
    let tz = parse_tz(&cal.timezone);
    let text = source.fetch(&cal.url).await.map_err(|e| e.0)?;
    let parsed = parse_ics(&text, tz).map_err(|e| e.0)?;
    let today = today_in(tz, now);
    let lo = add_days(today, -PAST_KEEP_DAYS);
    let hi = add_days(today, FUTURE_KEEP_DAYS);
    let relevant: Vec<_> = parsed
        .events
        .into_iter()
        .filter(|e| e.end > lo && e.start < hi)
        .collect();

    let db = |e: sqlx::Error| format!("database error: {e}");
    let mut tx = pool.begin().await.map_err(db)?;
    lock_property_calendar(&mut tx, cal.property_id)
        .await
        .map_err(db)?;
    let existing: Vec<EventRow> = sqlx::query_as("SELECT id, uid, summary, start_date, end_date FROM external_calendar_events WHERE calendar_id = $1")
        .bind(cal.id)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
    let by_uid: HashMap<&str, &EventRow> = existing.iter().map(|e| (e.uid.as_str(), e)).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let (mut added, mut updated) = (0, 0);

    for ev in &relevant {
        seen.insert(ev.uid.as_str());
        match by_uid.get(ev.uid.as_str()) {
            None => {
                sqlx::query(
                    "INSERT INTO external_calendar_events (calendar_id, property_id, uid, summary, start_date, end_date) VALUES ($1,$2,$3,$4,$5,$6)",
                )
                .bind(cal.id)
                .bind(cal.property_id)
                .bind(&ev.uid)
                .bind(&ev.summary)
                .bind(ev.start)
                .bind(ev.end)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
                added += 1;
            }
            Some(prev)
                if prev.start_date != ev.start
                    || prev.end_date != ev.end
                    || prev.summary != ev.summary =>
            {
                sqlx::query("UPDATE external_calendar_events SET summary = $2, start_date = $3, end_date = $4, last_seen_at = now() WHERE id = $1")
                    .bind(prev.id)
                    .bind(&ev.summary)
                    .bind(ev.start)
                    .bind(ev.end)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
                updated += 1;
            }
            Some(_) => {}
        }
    }
    sqlx::query("UPDATE external_calendar_events SET last_seen_at = now() WHERE calendar_id = $1")
        .bind(cal.id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;

    // Events gone from the feed (e.g. cancelled on Airbnb) are removed.
    let stale: Vec<Uuid> = existing
        .iter()
        .filter(|e| !seen.contains(e.uid.as_str()))
        .map(|e| e.id)
        .collect();
    if !stale.is_empty() {
        sqlx::query("DELETE FROM external_calendar_events WHERE id = ANY($1)")
            .bind(&stale)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }

    let confirmed: Vec<(NaiveDate, NaiveDate)> = sqlx::query_as(concat!(
        "SELECT check_in, check_out FROM bookings WHERE property_id = $1 AND status IN ",
        crate::held_statuses!(),
        " AND check_out > $2"
    ))
    .bind(cal.property_id)
    .bind(today)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let conflicts = relevant
        .iter()
        .filter(|e| {
            looks_like_reservation(&e.summary)
                && confirmed
                    .iter()
                    .any(|(a, b)| ranges_overlap(e.start, e.end, *a, *b))
        })
        .count() as i32;
    tx.commit().await.map_err(db)?;
    Ok((
        added,
        updated,
        stale.len() as i32,
        conflicts,
        relevant.len() as i32,
        parsed.warnings,
    ))
}

pub async fn sync_all(pool: &PgPool, source: &dyn FeedSource, trigger: &str) -> Vec<SyncResult> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.id FROM external_calendars c JOIN properties p ON p.id = c.property_id WHERE c.is_active AND p.status = 'ACTIVE'",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(sync_calendar(pool, source, id, trigger, Utc::now()).await);
    }
    out
}

/// Before accepting a booking request: re-sync this property's calendars that are older
/// than `max_age`, waiting at most `budget`. On timeout we continue with what we have
/// (availability is still enforced server-side; admin re-checks on confirmation).
pub async fn refresh_stale(
    pool: &PgPool,
    source: &dyn FeedSource,
    property_id: Uuid,
    max_age: Duration,
    budget: Duration,
) {
    let cutoff = Utc::now() - chrono::Duration::from_std(max_age).unwrap_or_default();
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM external_calendars WHERE property_id = $1 AND is_active AND (last_sync_at IS NULL OR last_sync_at < $2)",
    )
    .bind(property_id)
    .bind(cutoff)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    let work = futures_util::future::join_all(
        ids.into_iter()
            .map(|id| sync_calendar(pool, source, id, "on-demand", Utc::now())),
    );
    let _ = tokio::time::timeout(budget, work).await;
}

/// Export feed: confirmed direct bookings + manual blocks (never imported events, to
/// avoid echo loops). Returns None for an unknown token.
pub async fn build_property_export(pool: &PgPool, token: &str) -> sqlx::Result<Option<String>> {
    let prop: Option<(Uuid, String, String)> =
        sqlx::query_as("SELECT id, name, timezone FROM properties WHERE ical_export_token = $1")
            .bind(token)
            .fetch_optional(pool)
            .await?;
    let Some((pid, name, tz)) = prop else {
        return Ok(None);
    };
    let from = add_days(today_in(parse_tz(&tz), Utc::now()), -30);
    let bookings: Vec<(Uuid, NaiveDate, NaiveDate, DateTime<Utc>)> = sqlx::query_as(
        concat!(
            "SELECT id, check_in, check_out, updated_at FROM bookings WHERE property_id = $1 AND status IN ",
            crate::held_statuses!(),
            " AND NOT (status = 'AWAITING_PAYMENT' AND payment_expires_at < now()) AND check_out > $2 ORDER BY check_in"
        ),
    )
    .bind(pid)
    .bind(from)
    .fetch_all(pool)
    .await?;
    let blocks: Vec<(Uuid, NaiveDate, NaiveDate, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, start_date, end_date, created_at FROM blocked_dates WHERE property_id = $1 AND end_date > $2 ORDER BY start_date",
    )
    .bind(pid)
    .bind(from)
    .fetch_all(pool)
    .await?;
    let mut events: Vec<ExportEvent> = bookings
        .into_iter()
        .map(|(id, s, e, stamp)| ExportEvent {
            uid: format!("booking-{id}@lakeviewstay"),
            start: s,
            end: e,
            summary: "Reserved (Lakeview Stay direct booking)".into(),
            stamp,
        })
        .collect();
    events.extend(blocks.into_iter().map(|(id, s, e, stamp)| ExportEvent {
        uid: format!("block-{id}@lakeviewstay"),
        start: s,
        end: e,
        summary: "Not available (Lakeview Stay)".into(),
        stamp,
    }));
    Ok(Some(build_ics(&format!("Lakeview Stay – {name}"), &events)))
}
