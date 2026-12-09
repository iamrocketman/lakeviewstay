//! Reliable notifications. Every booking email and every push is first written to
//! `notification_outbox` (with a dedupe key naming one event), then delivered.
//!
//! - A row is *claimed* (status SENDING with a 2-minute lease) by one conditional update, so
//!   the immediate send and the background worker can never both deliver it. A lease that
//!   runs out (crash mid-send) makes the row due again.
//! - Failures retry after 1 min, 5 min, 30 min, 2 h; the 5th failure marks the row DEAD and
//!   raises a host alert (unless the row was itself an alert notice, to avoid loops).
//! - Message content is erased once a row is finished: it may contain a payment link.
//! - Push endpoints are never logged (they work like credentials).

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use sqlx::{FromRow, PgExecutor, PgPool};
use uuid::Uuid;

use crate::notify::{Mailer, Outcome};

pub const MAX_ATTEMPTS: i32 = 5;

/// Delay before attempt n+1 after n failed attempts.
pub fn backoff(attempts: i32) -> chrono::Duration {
    match attempts {
        ..=1 => chrono::Duration::minutes(1),
        2 => chrono::Duration::minutes(5),
        3 => chrono::Duration::minutes(30),
        _ => chrono::Duration::hours(2),
    }
}

pub struct Email<'a> {
    pub key: &'a str,
    pub kind: &'a str,
    pub to: &'a str,
    pub subject: &'a str,
    pub html: &'a str,
    pub text: &'a str,
    pub reply_to: Option<&'a str>,
    pub booking_id: Option<Uuid>,
    pub is_alert: bool,
}

/// Queue an email. Returns None if this event was already queued (same dedupe key).
pub async fn enqueue_email<'e>(
    exec: impl PgExecutor<'e>,
    e: &Email<'_>,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar(
        "INSERT INTO notification_outbox (channel, dedupe_key, kind, recipient, subject, body_html, body_text, reply_to, booking_id, is_alert)
         VALUES ('EMAIL', $1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (dedupe_key) DO NOTHING RETURNING id",
    )
    .bind(e.key)
    .bind(e.kind)
    .bind(e.to)
    .bind(e.subject)
    .bind(e.html)
    .bind(e.text)
    .bind(e.reply_to)
    .bind(e.booking_id)
    .bind(e.is_alert)
    .fetch_optional(exec)
    .await
}

/// What a push notification shows. Keep it short and free of personal detail beyond a first
/// name: it appears on lock screens. No emojis.
pub struct Push<'a> {
    pub key: &'a str,
    pub kind: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// Page to open when tapped, e.g. /admin/payments
    pub url: &'a str,
    pub booking_id: Option<Uuid>,
    pub is_alert: bool,
}

/// Queue a push to every device of every active admin user. Returns the new row ids.
pub async fn enqueue_push_to_hosts(pool: &PgPool, p: &Push<'_>) -> sqlx::Result<Vec<Uuid>> {
    let payload = json!({ "title": p.title, "body": p.body, "url": p.url, "tag": p.kind });
    sqlx::query_scalar(
        "INSERT INTO notification_outbox (channel, dedupe_key, kind, recipient, subject, push_payload, booking_id, is_alert)
         SELECT 'PUSH', $1 || ':' || s.id, $2, s.id::text, $3, $4, $5, $6
           FROM push_subscriptions s JOIN users u ON u.id = s.user_id
          WHERE u.is_active
         ON CONFLICT (dedupe_key) DO NOTHING RETURNING id",
    )
    .bind(p.key)
    .bind(p.kind)
    .bind(p.title)
    .bind(payload)
    .bind(p.booking_id)
    .bind(p.is_alert)
    .fetch_all(pool)
    .await
}

/// Push + email to the hosts, delivered now (retried later if needed).
pub async fn notify_hosts(
    pool: &PgPool,
    m: &Mailer,
    p: &Push<'_>,
    email: Option<(&str, &str, &str)>,
) {
    let mut ids = enqueue_push_to_hosts(pool, p).await.unwrap_or_else(|e| {
        tracing::error!(error = %e, kind = p.kind, "could not queue push");
        vec![]
    });
    if let Some((subject, html, text)) = email {
        for to in crate::notify::admin_recipients(pool).await {
            let key = format!("{}:mail:{to}", p.key);
            let e = Email {
                key: &key,
                kind: p.kind,
                to: &to,
                subject,
                html,
                text,
                reply_to: None,
                booking_id: p.booking_id,
                is_alert: p.is_alert,
            };
            if let Ok(Some(id)) = enqueue_email(pool, &e).await {
                ids.push(id);
            }
        }
    }
    for id in ids {
        deliver(pool, m, id).await;
    }
}

#[derive(FromRow)]
struct Claimed {
    id: Uuid,
    channel: String,
    kind: String,
    recipient: String,
    subject: String,
    body_html: Option<String>,
    body_text: Option<String>,
    reply_to: Option<String>,
    push_payload: Option<serde_json::Value>,
    booking_id: Option<Uuid>,
    is_alert: bool,
    attempts: i32,
}

macro_rules! claim_sql {
    ($filter:literal) => {
        concat!(
            "UPDATE notification_outbox SET status = 'SENDING', locked_until = now() + interval '2 minutes', attempts = attempts + 1
              WHERE id = (SELECT id FROM notification_outbox
                           WHERE ((status IN ('PENDING','FAILED') AND next_attempt_at <= now())
                                  OR (status = 'SENDING' AND locked_until < now()))",
            $filter,
            " ORDER BY next_attempt_at LIMIT 1 FOR UPDATE SKIP LOCKED)
              RETURNING id, channel, kind, recipient, subject, body_html, body_text, reply_to, push_payload, booking_id, is_alert, attempts"
        )
    };
}

/// Try to deliver one row now (no-op if someone else holds it or it is not due).
pub async fn deliver(pool: &PgPool, m: &Mailer, id: Uuid) {
    match sqlx::query_as::<_, Claimed>(claim_sql!(" AND id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(c)) => attempt(pool, m, c).await,
        Ok(None) => {}
        Err(e) => tracing::error!(error = %e, "outbox claim failed"),
    }
}

/// Deliver everything that is due (worker). Returns how many rows were attempted.
pub async fn run_due(pool: &PgPool, m: &Mailer, max: usize) -> usize {
    let mut n = 0;
    while n < max {
        match sqlx::query_as::<_, Claimed>(claim_sql!(""))
            .fetch_optional(pool)
            .await
        {
            Ok(Some(c)) => {
                attempt(pool, m, c).await;
                n += 1;
            }
            Ok(None) => break,
            Err(e) => {
                tracing::error!(error = %e, "outbox claim failed");
                break;
            }
        }
    }
    n
}

async fn attempt(pool: &PgPool, m: &Mailer, c: Claimed) {
    let outcome = if c.channel == "EMAIL" {
        m.deliver_email(
            &c.recipient,
            &c.subject,
            c.body_html.as_deref().unwrap_or(""),
            c.body_text.as_deref().unwrap_or(""),
            c.reply_to.as_deref(),
        )
        .await
    } else {
        let sub: Option<(String, String, String)> = match Uuid::parse_str(&c.recipient) {
            Ok(sid) => sqlx::query_as(
                "SELECT s.endpoint, s.p256dh, s.auth FROM push_subscriptions s JOIN users u ON u.id = s.user_id WHERE s.id = $1 AND u.is_active",
            )
            .bind(sid)
            .fetch_optional(pool)
            .await
            .unwrap_or(None),
            Err(_) => None,
        };
        match sub {
            None => Outcome::Skipped("subscription removed".into()),
            Some((endpoint, p256dh, auth)) => {
                let o = m
                    .deliver_push(
                        &endpoint,
                        &p256dh,
                        &auth,
                        c.push_payload.as_ref().unwrap_or(&json!({})),
                    )
                    .await;
                match &o {
                    Outcome::Gone => {
                        let _ = sqlx::query("DELETE FROM push_subscriptions WHERE id::text = $1")
                            .bind(&c.recipient)
                            .execute(pool)
                            .await;
                        tracing::info!(subscription = %c.recipient, "push subscription expired; removed");
                    }
                    Outcome::Sent => {
                        let _ = sqlx::query("UPDATE push_subscriptions SET last_used_at = now() WHERE id::text = $1").bind(&c.recipient).execute(pool).await;
                    }
                    _ => {}
                }
                o
            }
        }
    };

    // Finished rows lose their content; only failures that will be retried keep it.
    macro_rules! finish {
        ($set:literal) => {
            concat!("UPDATE notification_outbox SET ", $set, ", body_html = NULL, body_text = NULL, push_payload = NULL, locked_until = NULL WHERE id = $1")
        };
    }
    let r = match &outcome {
        Outcome::Sent => {
            sqlx::query(finish!(
                "status = 'SENT', sent_at = now(), last_error = NULL"
            ))
            .bind(c.id)
            .execute(pool)
            .await
        }
        Outcome::Skipped(why) => {
            sqlx::query(finish!("status = 'SKIPPED', last_error = $2"))
                .bind(c.id)
                .bind(why)
                .execute(pool)
                .await
        }
        Outcome::Gone => {
            sqlx::query(finish!(
                "status = 'SKIPPED', last_error = 'subscription gone'"
            ))
            .bind(c.id)
            .execute(pool)
            .await
        }
        Outcome::Failed(why) => {
            let why: String = why.chars().take(300).collect();
            if c.attempts >= MAX_ATTEMPTS {
                tracing::error!(id = %c.id, kind = c.kind, channel = c.channel, error = %why, "notification failed for good");
                let r = sqlx::query(finish!("status = 'DEAD', last_error = $2"))
                    .bind(c.id)
                    .bind(&why)
                    .execute(pool)
                    .await;
                if !c.is_alert {
                    let to = if c.channel == "EMAIL" {
                        c.recipient.clone()
                    } else {
                        "a host's device".into()
                    };
                    // Boxed: raising an alert delivers notices, which may come back here.
                    Box::pin(crate::alerts::raise(
                        pool,
                        m,
                        &crate::alerts::Alert {
                            kind: "NOTIFICATION_FAILED",
                            title: &format!(
                                "Could not send a notification ({})",
                                c.kind.replace('_', " ")
                            ),
                            message: &format!(
                                "{} to {to} failed {MAX_ATTEMPTS} times. Last error: {why}",
                                c.channel.to_lowercase()
                            ),
                            booking_id: c.booking_id,
                            key: &format!("dead:{}", c.id),
                        },
                    ))
                    .await;
                }
                r
            } else {
                tracing::warn!(id = %c.id, kind = c.kind, channel = c.channel, attempt = c.attempts, error = %why, "notification failed; will retry");
                sqlx::query("UPDATE notification_outbox SET status = 'FAILED', last_error = $2, locked_until = NULL, next_attempt_at = now() + $3 WHERE id = $1")
                    .bind(c.id)
                    .bind(&why)
                    .bind(backoff(c.attempts))
                    .execute(pool)
                    .await
            }
        }
    };
    if let Err(e) = r {
        tracing::error!(error = %e, "outbox update failed");
    }
}

/// Background worker: delivers due rows and runs the time-based checks every 30 seconds.
pub fn spawn_worker(pool: PgPool, m: Arc<Mailer>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            crate::reminders::tick(&pool, &m).await;
            run_due(&pool, &m, 200).await;
            // Old finished rows are kept 30 days for troubleshooting (their content is already erased).
            let _ = sqlx::query("DELETE FROM notification_outbox WHERE status IN ('SENT','SKIPPED','DEAD') AND created_at < now() - interval '30 days'")
                .execute(&pool)
                .await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}
