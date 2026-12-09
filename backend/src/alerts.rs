//! Host alerts: problems someone must look at. Each is raised once (dedupe key), listed on
//! /admin/alerts until resolved, and pushed + emailed to the hosts as an "alert" notice
//! (whose own failures never raise further alerts).

use uuid::Uuid;

use crate::notify::Mailer;
use crate::outbox::{self, Push};

pub struct Alert<'a> {
    /// e.g. AIRBNB_CLASH, CALENDAR_SYNC_FAILING, NOTIFICATION_FAILED, REQUEST_EXPIRED
    pub kind: &'a str,
    pub title: &'a str,
    pub message: &'a str,
    pub booking_id: Option<Uuid>,
    pub key: &'a str,
}

/// Returns true if this alert is new.
pub async fn raise(pool: &sqlx::PgPool, m: &Mailer, a: &Alert<'_>) -> bool {
    let id: Option<Uuid> = match sqlx::query_scalar(
        "INSERT INTO admin_alerts (kind, title, message, booking_id, dedupe_key) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (dedupe_key) DO NOTHING RETURNING id",
    )
    .bind(a.kind)
    .bind(a.title)
    .bind(a.message)
    .bind(a.booking_id)
    .bind(a.key)
    .fetch_optional(pool)
    .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::error!(error = %e, kind = a.kind, "could not record alert");
            return false;
        }
    };
    let Some(id) = id else { return false };
    tracing::warn!(kind = a.kind, title = a.title, "host alert raised");
    let url = "/admin/alerts";
    let link = format!("{}{url}", m.site_url);
    let text = format!("{}\n\n{}\n\nOpen alerts: {link}", a.title, a.message);
    let html = format!(
        "<p style=\"font-family:Arial,sans-serif;font-size:16px;font-weight:bold\">{}</p><p style=\"font-family:Arial,sans-serif\">{}</p><p><a href=\"{}\">Open alerts</a></p>",
        crate::notify::esc(a.title),
        crate::notify::esc(a.message),
        crate::notify::esc(&link)
    );
    outbox::notify_hosts(
        pool,
        m,
        &Push {
            key: &format!("alert:{id}"),
            kind: "alert",
            title: a.title,
            body: a.message,
            url,
            booking_id: a.booking_id,
            is_alert: true,
        },
        Some((&format!("Alert: {}", a.title), &html, &text)),
    )
    .await;
    true
}
