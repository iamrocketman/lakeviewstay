//! Email notifications through the Resend HTTP API (optional). When RESEND_API_KEY /
//! EMAIL_FROM are not configured, emails are skipped with a warning — booking requests are
//! always stored and visible in the admin dashboard regardless.

use std::time::Duration;

use serde_json::json;
use sqlx::PgPool;

use crate::booking::service::Booking;
use crate::config::Config;

pub struct Mailer {
    client: reqwest::Client,
    api_key: Option<String>,
    from: Option<String>,
    site_url: String,
}

impl Mailer {
    pub fn new(cfg: &Config) -> Self {
        Mailer {
            client: reqwest::Client::builder().timeout(Duration::from_secs(10)).build().expect("client"),
            api_key: cfg.resend_api_key.clone(),
            from: cfg.email_from.clone(),
            site_url: cfg.site_url.trim_end_matches('/').to_string(),
        }
    }

    pub fn disabled() -> Self {
        Mailer { client: reqwest::Client::new(), api_key: None, from: None, site_url: String::new() }
    }

    async fn send(&self, to: &str, subject: &str, html: String, text: String, reply_to: Option<&str>) {
        let (Some(key), Some(from)) = (&self.api_key, &self.from) else {
            tracing::warn!(subject, "email not configured (RESEND_API_KEY/EMAIL_FROM); skipped");
            return;
        };
        let mut body = json!({ "from": from, "to": [to], "subject": subject, "html": html, "text": text });
        if let Some(r) = reply_to.filter(|r| !r.is_empty()) {
            body["reply_to"] = json!(r);
        }
        match self.client.post("https://api.resend.com/emails").bearer_auth(key).json(&body).send().await {
            Ok(r) if r.status().is_success() => {}
            Ok(r) => tracing::error!(status = %r.status(), subject, "email send failed"),
            Err(e) => tracing::error!(error = %e, subject, "email send failed"),
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn bdt(n: i64) -> String {
    // Indian digit grouping (e.g. 1,23,456)
    let s = n.abs().to_string();
    let (head, tail) = if s.len() > 3 { s.split_at(s.len() - 3) } else { ("", s.as_str()) };
    let mut groups = vec![];
    let mut h = head.to_string();
    while h.len() > 2 {
        groups.insert(0, h.split_off(h.len() - 2));
    }
    if !h.is_empty() {
        groups.insert(0, h);
    }
    groups.push(tail.to_string());
    format!("{}৳{}", if n < 0 { "-" } else { "" }, groups.join(","))
}

fn layout(title: &str, intro: &str, rows: &[(String, String)], footer: &str) -> (String, String) {
    let table: String = rows
        .iter()
        .map(|(k, v)| format!("<tr><td style=\"padding:6px 12px 6px 0;color:#777\">{}</td><td style=\"padding:6px 0;color:#202020;font-weight:600\">{}</td></tr>", esc(k), esc(v)))
        .collect();
    let html = format!(
        "<div style=\"font-family:Inter,Arial,sans-serif;background:#F8F4EC;padding:24px\"><div style=\"max-width:560px;margin:auto;background:#fff;border-radius:16px;padding:28px\">\
<div style=\"font-family:Montserrat,Arial,sans-serif;font-size:22px;font-weight:800;color:#202020\">Lakeview <span style=\"color:#B51F26\">Stay</span></div>\
<h1 style=\"font-family:Montserrat,Arial,sans-serif;font-size:20px;color:#202020;margin:20px 0 8px\">{}</h1><p style=\"color:#444;line-height:1.6\">{}</p>\
<table style=\"font-size:14px;margin:16px 0\">{table}</table><p style=\"color:#777;font-size:13px;line-height:1.6\">{}</p></div></div>",
        esc(title),
        esc(intro),
        esc(footer)
    );
    let text = format!("{title}\n\n{intro}\n\n{}\n\n{footer}", rows.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n"));
    (html, text)
}

pub struct PropInfo {
    pub name: String,
    pub check_in_time: String,
    pub check_out_time: String,
}

pub async fn prop_info(pool: &PgPool, b: &Booking) -> Option<PropInfo> {
    sqlx::query_as::<_, (String, String, String)>("SELECT name, check_in_time, check_out_time FROM properties WHERE id = $1")
        .bind(b.property_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|(name, check_in_time, check_out_time)| PropInfo { name, check_in_time, check_out_time })
}

fn rows(b: &Booking, p: &PropInfo) -> Vec<(String, String)> {
    vec![
        ("Reference".into(), b.reference.clone()),
        ("Property".into(), p.name.clone()),
        ("Check-in".into(), format!("{} from {}", b.check_in.format("%a %-d %b %Y"), p.check_in_time)),
        ("Check-out".into(), format!("{} by {}", b.check_out.format("%a %-d %b %Y"), p.check_out_time)),
        ("Nights".into(), b.nights.to_string()),
        ("Guests".into(), b.guests.to_string()),
        ("Total".into(), bdt(b.total_amount)),
    ]
}

struct Contact {
    phone: String,
    email: String,
    notification_email: String,
}

async fn contact(pool: &PgPool) -> Contact {
    let r: Option<(String, String, String)> =
        sqlx::query_as("SELECT phone, email, notification_email FROM site_settings WHERE id = 1").fetch_optional(pool).await.ok().flatten();
    let (phone, email, notification_email) = r.unwrap_or_default();
    Contact { phone, email, notification_email }
}

pub async fn booking_requested(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else { return };
    let c = contact(pool).await;
    let (html, text) = layout(
        "We received your booking request",
        &format!("Hello {}, thank you for choosing Lakeview Stay. Your request is PENDING — the dates are not reserved until we confirm. We will contact you shortly.", b.guest_name),
        &rows(b, &p),
        &format!("Keep your reference {}. Check its status at {}/booking/status.{}", b.reference, m.site_url, if c.phone.is_empty() { String::new() } else { format!(" Questions? Call or WhatsApp {}.", c.phone) }),
    );
    m.send(&b.guest_email, &format!("Booking request received – {}", b.reference), html, text, Some(&c.email)).await;

    let admin_to = if c.notification_email.is_empty() { std::env::var("ADMIN_NOTIFICATION_EMAIL").unwrap_or_default() } else { c.notification_email };
    if !admin_to.is_empty() {
        let mut r = rows(b, &p);
        r.push(("Guest".into(), b.guest_name.clone()));
        r.push(("Email".into(), b.guest_email.clone()));
        r.push(("Phone".into(), b.guest_phone.clone()));
        r.push(("Message".into(), b.guest_message.clone().unwrap_or_else(|| "—".into())));
        let (html, text) = layout(
            &format!("New booking request {}", b.reference),
            "A new booking request is waiting for your review.",
            &r,
            &format!("Review it at {}/admin/bookings/{}", m.site_url, b.id),
        );
        m.send(&admin_to, &format!("New booking request {} – {}", b.reference, p.name), html, text, Some(&b.guest_email)).await;
    }
}

pub async fn booking_confirmed(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else { return };
    let c = contact(pool).await;
    let (html, text) = layout(
        "Your stay is confirmed",
        &format!("Great news, {}! Your booking at {} is confirmed. We look forward to hosting you.", b.guest_name, p.name),
        &rows(b, &p),
        &format!("Address and arrival details will be shared before check-in.{}", if c.phone.is_empty() { String::new() } else { format!(" Phone/WhatsApp: {}.", c.phone) }),
    );
    m.send(&b.guest_email, &format!("Booking confirmed – {}", b.reference), html, text, Some(&c.email)).await;
}

pub async fn booking_cancelled(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else { return };
    let c = contact(pool).await;
    let reason = b.cancel_reason.as_deref().map(|r| format!(" Reason: {r}")).unwrap_or_default();
    let (html, text) = layout(
        "Your booking has been cancelled",
        &format!("Dear {}, your booking {} at {} has been cancelled.{reason}", b.guest_name, b.reference, p.name),
        &rows(b, &p),
        &format!("If you think this is a mistake, please contact us{}.", if c.phone.is_empty() { String::new() } else { format!(" on {}", c.phone) }),
    );
    m.send(&b.guest_email, &format!("Booking cancelled – {}", b.reference), html, text, Some(&c.email)).await;
}

#[cfg(test)]
mod tests {
    #[test]
    fn bdt_grouping() {
        assert_eq!(super::bdt(1234567), "৳12,34,567");
        assert_eq!(super::bdt(4500), "৳4,500");
        assert_eq!(super::bdt(999), "৳999");
        assert!(super::esc("<b>&").contains("&lt;b&gt;&amp;"));
    }
}
