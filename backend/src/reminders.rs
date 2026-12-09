//! Time-based checks, run by the outbox worker every 30 seconds. Each notice has a dedupe
//! key naming its event, so running these checks again never repeats a message.

use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

use crate::alerts::{self, Alert};
use crate::booking::service::Booking;
use crate::notify::{self, Mailer};
use crate::outbox::{self, Push};

/// Host reminders for unanswered requests, in hours after the request.
pub const HOST_REMINDERS_H: [i64; 2] = [2, 12];
/// Guest reminder when this little time is left to pay.
pub const PAY_REMINDER_H: i64 = 2;

pub async fn tick(pool: &sqlx::PgPool, m: &Mailer) {
    if let Err(e) = run(pool, m).await {
        tracing::warn!(error = %e, "reminder checks failed");
    }
}

async fn run(pool: &sqlx::PgPool, m: &Mailer) -> sqlx::Result<()> {
    // 1. Expire unpaid holds and unanswered requests (both flag the booking for a notice,
    //    in the same statement, so a crash can't lose it).
    {
        let mut conn = pool.acquire().await?;
        crate::booking::flow::expire_stale_holds(&mut conn, None).await?;
        crate::booking::flow::expire_unanswered_requests(&mut conn).await?;
    }

    // 2. Turn flagged bookings into notices (claiming the flag first).
    let due: Vec<Booking> = sqlx::query_as(concat!(
        "UPDATE bookings SET expiry_notice_due = false WHERE expiry_notice_due RETURNING ",
        crate::booking_cols!()
    ))
    .fetch_all(pool)
    .await?;
    for b in due {
        crate::security::audit(
            pool,
            None,
            if b.status == "REJECTED" {
                "booking.request_expired"
            } else {
                "booking.payment_expired"
            },
            "Booking",
            Some(b.id.to_string()),
            Some(serde_json::json!({ "reference": b.reference, "status": b.status })),
            None,
        )
        .await;
        if b.status == "REJECTED" {
            notify::request_expired(m, pool, &b).await;
            alerts::raise(
                pool,
                m,
                &Alert {
                    kind: "REQUEST_EXPIRED",
                    title: &format!("Request {} expired without an answer", b.reference),
                    message: "Nobody approved or rejected it within 24 hours. The guest was told we could not reply in time.",
                    booking_id: Some(b.id),
                    key: &format!("request_expired:{}", b.id),
                },
            )
            .await;
        } else {
            notify::booking_expired(m, pool, &b).await;
        }
    }

    // 3. Remind hosts about requests still waiting.
    for hours in HOST_REMINDERS_H {
        let waiting: Vec<(Uuid, String, String, String, NaiveDate, NaiveDate)> = sqlx::query_as(
            "SELECT b.id, b.reference, split_part(b.guest_name, ' ', 1), p.name, b.check_in, b.check_out
               FROM bookings b JOIN properties p ON p.id = b.property_id
              WHERE b.status = 'PENDING_APPROVAL' AND b.created_at < now() - make_interval(hours => $1::int)
                AND (b.approval_expires_at IS NULL OR b.approval_expires_at > now())
                AND NOT EXISTS (SELECT 1 FROM notification_outbox o WHERE o.dedupe_key LIKE 'remind' || $1::int || 'h:' || b.id || '%')",
        )
        .bind(hours as i32)
        .fetch_all(pool)
        .await?;
        for (id, reference, first, prop, ci, co) in waiting {
            let title = format!("Request waiting {hours} hours");
            let body = format!(
                "{reference}: {first}, {prop}, {} to {}. It expires 24 hours after it was sent.",
                ci.format("%-d %b"),
                co.format("%-d %b")
            );
            let link = format!("{}/admin", m.site_url);
            let text = format!("{title}\n\n{body}\n\nAnswer it: {link}");
            let html = format!(
                "<p><b>{}</b></p><p>{}</p><p><a href=\"{}\">Open the inbox</a></p>",
                notify::esc(&title),
                notify::esc(&body),
                notify::esc(&link)
            );
            outbox::notify_hosts(
                pool,
                m,
                &Push {
                    key: &format!("remind{hours}h:{id}"),
                    kind: "request_reminder",
                    title: &title,
                    body: &body,
                    url: "/admin",
                    booking_id: Some(id),
                    is_alert: false,
                },
                Some((
                    &format!("Reminder: request {reference} is waiting"),
                    &html,
                    &text,
                )),
            )
            .await;
        }
    }

    // 4. Remind guests whose payment deadline is close (only if they had time to pay already).
    let paying: Vec<Booking> = sqlx::query_as(concat!(
        "SELECT ",
        crate::booking_cols!(),
        " FROM bookings WHERE status = 'AWAITING_PAYMENT' AND payment_expires_at > now()
            AND payment_expires_at < now() + make_interval(hours => $1::int)
            AND approved_at < now() - interval '1 hour'"
    ))
    .bind(PAY_REMINDER_H as i32)
    .fetch_all(pool)
    .await?;
    for b in paying {
        notify::payment_reminder(m, pool, &b).await;
    }

    // 5. Airbnb reservations overlapping a held or confirmed direct booking: a double booking.
    let clashes: Vec<(Uuid, String, String, String, NaiveDate, NaiveDate, String)> = sqlx::query_as(concat!(
        "SELECT b.id, b.reference, e.uid, e.summary, e.start_date, e.end_date, c.name
           FROM bookings b
           JOIN external_calendar_events e ON e.property_id = b.property_id AND e.start_date < b.check_out AND e.end_date > b.check_in
           JOIN external_calendars c ON c.id = e.calendar_id AND c.is_active
          WHERE b.status IN ",
        crate::held_statuses!(),
        " AND NOT (b.status = 'AWAITING_PAYMENT' AND b.payment_expires_at < now()) AND b.check_out > CURRENT_DATE"
    ))
    .fetch_all(pool)
    .await?;
    for (id, reference, uid, summary, start, end, cal) in clashes {
        if !crate::calendar::sync::looks_like_reservation(&summary) {
            continue;
        }
        alerts::raise(
            pool,
            m,
            &Alert {
                kind: "AIRBNB_CLASH",
                title: &format!("Possible double booking: {reference}"),
                message: &format!(
                    "{cal} has a reservation from {} to {} that overlaps booking {reference}. Check Airbnb now and cancel one of them.",
                    start.format("%-d %b %Y"),
                    end.format("%-d %b %Y")
                ),
                booking_id: Some(id),
                key: &format!("clash:{id}:{uid}"),
            },
        )
        .await;
    }

    // 6. Calendars that have not synced successfully for 3 hours (one alert per calendar per day).
    let failing: Vec<(Uuid, String, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT c.id, c.name, p.name, c.last_success_at FROM external_calendars c JOIN properties p ON p.id = c.property_id
          WHERE c.is_active AND p.status = 'ACTIVE' AND c.last_error IS NOT NULL
            AND COALESCE(c.last_success_at, c.created_at) < now() - interval '3 hours'",
    )
    .fetch_all(pool)
    .await?;
    let today = crate::dates::today_in(crate::dates::DEFAULT_TZ, Utc::now());
    for (id, cal, prop, last) in failing {
        alerts::raise(
            pool,
            m,
            &Alert {
                kind: "CALENDAR_SYNC_FAILING",
                title: &format!("{cal} calendar for {prop} is not syncing"),
                message: &format!(
                    "The last successful import was {}. New Airbnb bookings may not block the website. Check the calendar link in the property settings.",
                    last.map(|t| t.with_timezone(&crate::dates::DEFAULT_TZ).format("%-d %b %Y, %-I:%M %p").to_string()).unwrap_or_else(|| "never".into())
                ),
                booking_id: None,
                key: &format!("syncfail:{id}:{today}"),
            },
        )
        .await;
    }
    Ok(())
}
