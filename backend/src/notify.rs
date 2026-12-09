//! Email notifications through the Resend HTTP API (optional). When RESEND_API_KEY /
//! EMAIL_FROM are not configured, emails are skipped with a warning — booking requests are
//! always stored and visible in the admin dashboard regardless.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use sqlx::PgPool;

use crate::booking::service::Booking;
use crate::config::Config;

/// An email recorded instead of sent (tests).
#[derive(Debug, Clone)]
pub struct SentEmail {
    pub to: String,
    pub subject: String,
    pub text: String,
}

pub struct Mailer {
    client: reqwest::Client,
    api_key: Option<String>,
    from: Option<String>,
    site_url: String,
    /// Local development only (COOKIE_SECURE=false): when email isn't configured, write the
    /// message text (including account links) to the log so sign-up can be tested.
    dev_log: bool,
    outbox: Option<Arc<Mutex<Vec<SentEmail>>>>,
}

impl Mailer {
    pub fn new(cfg: &Config) -> Self {
        Mailer {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .expect("client"),
            api_key: cfg.resend_api_key.clone(),
            from: cfg.email_from.clone(),
            site_url: cfg.site_url.trim_end_matches('/').to_string(),
            dev_log: !cfg.cookie_secure,
            outbox: None,
        }
    }

    pub fn disabled() -> Self {
        Mailer {
            client: reqwest::Client::new(),
            api_key: None,
            from: None,
            site_url: String::new(),
            dev_log: false,
            outbox: None,
        }
    }

    /// Records every email in memory instead of sending it (tests).
    pub fn capturing(site_url: &str) -> (Self, Arc<Mutex<Vec<SentEmail>>>) {
        let outbox = Arc::new(Mutex::new(Vec::new()));
        let m = Mailer {
            client: reqwest::Client::new(),
            api_key: None,
            from: None,
            site_url: site_url.to_string(),
            dev_log: false,
            outbox: Some(outbox.clone()),
        };
        (m, outbox)
    }

    async fn send(
        &self,
        to: &str,
        subject: &str,
        html: String,
        text: String,
        reply_to: Option<&str>,
    ) {
        if let Some(outbox) = &self.outbox {
            outbox.lock().unwrap().push(SentEmail {
                to: to.to_string(),
                subject: subject.to_string(),
                text,
            });
            return;
        }
        let (Some(key), Some(from)) = (&self.api_key, &self.from) else {
            if self.dev_log {
                tracing::info!(
                    to,
                    subject,
                    "email not configured; DEV copy of the message follows\n{text}"
                );
            } else {
                tracing::warn!(
                    subject,
                    "email not configured (RESEND_API_KEY/EMAIL_FROM); skipped"
                );
            }
            return;
        };
        let mut body =
            json!({ "from": from, "to": [to], "subject": subject, "html": html, "text": text });
        if let Some(r) = reply_to.filter(|r| !r.is_empty()) {
            body["reply_to"] = json!(r);
        }
        match self
            .client
            .post("https://api.resend.com/emails")
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => {}
            Ok(r) => tracing::error!(status = %r.status(), subject, "email send failed"),
            Err(e) => tracing::error!(error = %e, subject, "email send failed"),
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn bdt(n: i64) -> String {
    // Indian digit grouping (e.g. 1,23,456)
    let s = n.abs().to_string();
    let (head, tail) = if s.len() > 3 {
        s.split_at(s.len() - 3)
    } else {
        ("", s.as_str())
    };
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
        "<div style=\"font-family:Montserrat,Arial,sans-serif;background:#F8F4EC;padding:24px\"><div style=\"max-width:560px;margin:auto;background:#fff;border-radius:16px;padding:28px\">\
<div style=\"font-family:Montserrat,Arial,sans-serif;font-size:22px;font-weight:800;color:#202020\">Lakeview <span style=\"color:#B51F26\">Stay</span></div>\
<h1 style=\"font-family:Montserrat,Arial,sans-serif;font-size:20px;color:#202020;margin:20px 0 8px\">{}</h1><p style=\"color:#444;line-height:1.6\">{}</p>\
<table style=\"font-size:14px;margin:16px 0\">{table}</table><p style=\"color:#777;font-size:13px;line-height:1.6\">{}</p></div></div>",
        esc(title),
        esc(intro),
        esc(footer)
    );
    let text = format!(
        "{title}\n\n{intro}\n\n{}\n\n{footer}",
        rows.iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    (html, text)
}

pub struct PropInfo {
    pub name: String,
    pub check_in_time: String,
    pub check_out_time: String,
}

pub async fn prop_info(pool: &PgPool, b: &Booking) -> Option<PropInfo> {
    sqlx::query_as::<_, (String, String, String)>(
        "SELECT name, check_in_time, check_out_time FROM properties WHERE id = $1",
    )
    .bind(b.property_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|(name, check_in_time, check_out_time)| PropInfo {
        name,
        check_in_time,
        check_out_time,
    })
}

fn rows(b: &Booking, p: &PropInfo) -> Vec<(String, String)> {
    vec![
        ("Reference".into(), b.reference.clone()),
        ("Property".into(), p.name.clone()),
        (
            "Check-in".into(),
            format!(
                "{} from {}",
                b.check_in.format("%a %-d %b %Y"),
                p.check_in_time
            ),
        ),
        (
            "Check-out".into(),
            format!(
                "{} by {}",
                b.check_out.format("%a %-d %b %Y"),
                p.check_out_time
            ),
        ),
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
        sqlx::query_as("SELECT phone, email, notification_email FROM site_settings WHERE id = 1")
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let (phone, email, notification_email) = r.unwrap_or_default();
    Contact {
        phone,
        email,
        notification_email,
    }
}

pub async fn booking_requested(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let (html, text) = layout(
        "We received your booking request",
        &format!(
            "Hello {}, thank you for choosing Lakeview Stay. Your request is PENDING — the dates are not reserved until we confirm. We will contact you shortly.",
            b.guest_name
        ),
        &rows(b, &p),
        &format!(
            "Keep your reference {}. Check its status at {}/booking/status.{}",
            b.reference,
            m.site_url,
            if c.phone.is_empty() {
                String::new()
            } else {
                format!(" Questions? Call or WhatsApp {}.", c.phone)
            }
        ),
    );
    m.send(
        &b.guest_email,
        &format!("Booking request received – {}", b.reference),
        html,
        text,
        Some(&c.email),
    )
    .await;

    let admin_to = if c.notification_email.is_empty() {
        std::env::var("ADMIN_NOTIFICATION_EMAIL").unwrap_or_default()
    } else {
        c.notification_email
    };
    if !admin_to.is_empty() {
        let mut r = rows(b, &p);
        r.push(("Guest".into(), b.guest_name.clone()));
        r.push(("Email".into(), b.guest_email.clone()));
        r.push(("Phone".into(), b.guest_phone.clone()));
        r.push((
            "Message".into(),
            b.guest_message.clone().unwrap_or_else(|| "—".into()),
        ));
        let (html, text) = layout(
            &format!("New booking request {}", b.reference),
            "A new booking request is waiting for your review.",
            &r,
            &format!("Review it at {}/admin/bookings/{}", m.site_url, b.id),
        );
        m.send(
            &admin_to,
            &format!("New booking request {} – {}", b.reference, p.name),
            html,
            text,
            Some(&b.guest_email),
        )
        .await;
    }
}

pub async fn booking_confirmed(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let (html, text) = layout(
        "Your stay is confirmed",
        &format!(
            "Great news, {}! Your booking at {} is confirmed. We look forward to hosting you.",
            b.guest_name, p.name
        ),
        &rows(b, &p),
        &format!(
            "Address and arrival details will be shared before check-in.{}",
            if c.phone.is_empty() {
                String::new()
            } else {
                format!(" Phone/WhatsApp: {}.", c.phone)
            }
        ),
    );
    m.send(
        &b.guest_email,
        &format!("Booking confirmed – {}", b.reference),
        html,
        text,
        Some(&c.email),
    )
    .await;
}

pub async fn booking_cancelled(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let reason = b
        .cancel_reason
        .as_deref()
        .map(|r| format!(" Reason: {r}"))
        .unwrap_or_default();
    let (html, text) = layout(
        "Your booking has been cancelled",
        &format!(
            "Dear {}, your booking {} at {} has been cancelled.{reason}",
            b.guest_name, b.reference, p.name
        ),
        &rows(b, &p),
        &format!(
            "If you think this is a mistake, please contact us{}.",
            if c.phone.is_empty() {
                String::new()
            } else {
                format!(" on {}", c.phone)
            }
        ),
    );
    m.send(
        &b.guest_email,
        &format!("Booking cancelled – {}", b.reference),
        html,
        text,
        Some(&c.email),
    )
    .await;
}

/// A guest withdrew their own pending request: tell the guest and the host.
pub async fn booking_withdrawn(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let (html, text) = layout(
        "Your request has been withdrawn",
        &format!(
            "Hello {}, you withdrew your booking request {} at {}. Nothing else is needed.",
            b.guest_name, b.reference, p.name
        ),
        &rows(b, &p),
        "We hope to host you another time.",
    );
    m.send(
        &b.guest_email,
        &format!("Request withdrawn – {}", b.reference),
        html,
        text,
        Some(&c.email),
    )
    .await;

    let admin_to = if c.notification_email.is_empty() {
        std::env::var("ADMIN_NOTIFICATION_EMAIL").unwrap_or_default()
    } else {
        c.notification_email
    };
    if !admin_to.is_empty() {
        let mut r = rows(b, &p);
        r.push(("Guest".into(), b.guest_name.clone()));
        r.push(("Email".into(), b.guest_email.clone()));
        let (html, text) = layout(
            &format!("Request {} withdrawn by the guest", b.reference),
            "The guest cancelled this pending request from their account. No action is needed.",
            &r,
            &format!("See it at {}/admin/bookings/{}", m.site_url, b.id),
        );
        m.send(
            &admin_to,
            &format!("Request withdrawn {} – {}", b.reference, p.name),
            html,
            text,
            Some(&b.guest_email),
        )
        .await;
    }
}

/// Account emails: verification and password reset links.
pub async fn guest_verify_email(m: &Mailer, to: &str, name: &str, token: &str) {
    let link = format!("{}/account/verify?token={token}", m.site_url);
    let (html, text) = layout_with_button(
        "Confirm your email",
        &format!(
            "Hello {name}, welcome to Lakeview Stay. Please confirm your email address to finish creating your account."
        ),
        "Confirm email",
        &link,
        "This link expires in 24 hours. If you didn't create an account, you can ignore this email.",
    );
    m.send(to, "Confirm your Lakeview Stay account", html, text, None)
        .await;
}

pub async fn guest_reset_email(m: &Mailer, to: &str, name: &str, token: &str) {
    let link = format!("{}/account/reset?token={token}", m.site_url);
    let (html, text) = layout_with_button(
        "Reset your password",
        &format!("Hello {name}, we received a request to reset your Lakeview Stay password."),
        "Choose a new password",
        &link,
        "This link expires in 1 hour and can be used once. If you didn't ask for this, you can ignore this email; your password won't change.",
    );
    m.send(to, "Reset your Lakeview Stay password", html, text, None)
        .await;
}

/// Someone tried to sign up with an address that already has a verified account.
pub async fn guest_already_registered(m: &Mailer, to: &str, name: &str) {
    let link = format!("{}/account/login", m.site_url);
    let (html, text) = layout_with_button(
        "You already have an account",
        &format!(
            "Hello {name}, someone (probably you) tried to create a Lakeview Stay account with this email, but you already have one."
        ),
        "Sign in",
        &link,
        &format!(
            "Forgot your password? Reset it at {}/account/forgot.",
            m.site_url
        ),
    );
    m.send(to, "Your Lakeview Stay account", html, text, None)
        .await;
}

fn layout_with_button(
    title: &str,
    intro: &str,
    button: &str,
    link: &str,
    footer: &str,
) -> (String, String) {
    let html = format!(
        "<div style=\"font-family:Montserrat,Arial,sans-serif;background:#F8F4EC;padding:24px\"><div style=\"max-width:560px;margin:auto;background:#fff;border-radius:16px;padding:28px\">\
<div style=\"font-size:22px;font-weight:800;color:#202020\">Lakeview <span style=\"color:#B51F26\">Stay</span></div>\
<h1 style=\"font-size:20px;color:#202020;margin:20px 0 8px\">{}</h1><p style=\"color:#444;line-height:1.6\">{}</p>\
<p style=\"margin:24px 0\"><a href=\"{}\" style=\"background:#B51F26;color:#fff;text-decoration:none;font-weight:700;padding:12px 22px;border-radius:999px;display:inline-block\">{}</a></p>\
<p style=\"color:#777;font-size:13px;line-height:1.6\">Or paste this link into your browser:<br>{}</p><p style=\"color:#777;font-size:13px;line-height:1.6\">{}</p></div></div>",
        esc(title),
        esc(intro),
        esc(link),
        esc(button),
        esc(link),
        esc(footer)
    );
    let text = format!("{title}\n\n{intro}\n\n{button}: {link}\n\n{footer}");
    (html, text)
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
