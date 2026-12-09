//! Email notifications through the Resend HTTP API (optional). When RESEND_API_KEY /
//! EMAIL_FROM are not configured, emails are skipped with a warning — booking requests are
//! always stored and visible in the admin dashboard regardless.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::booking::service::Booking;
use crate::config::Config;
use crate::webpush::{self, Vapid};

/// An email recorded instead of sent (tests).
#[derive(Debug, Clone)]
pub struct SentEmail {
    pub to: String,
    pub subject: String,
    pub text: String,
}

/// A push recorded instead of sent (tests).
#[derive(Debug, Clone)]
pub struct SentPush {
    pub subscription_endpoint: String,
    pub payload: serde_json::Value,
}

/// What happened to one delivery attempt.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Sent,
    /// Not configured here (no Resend key / no VAPID keys): nothing to retry
    Skipped(String),
    /// Worth retrying later
    Failed(String),
    /// Push subscription no longer exists
    Gone,
}

/// Delivery transport for email (Resend) and Web Push. Everything booking-related is queued
/// in the outbox first (see `crate::outbox`), which calls these methods.
pub struct Mailer {
    client: reqwest::Client,
    api_key: Option<String>,
    from: Option<String>,
    pub site_url: String,
    /// Local development only (COOKIE_SECURE=false): when email isn't configured, write the
    /// message text (including account links) to the log so sign-up can be tested.
    dev_log: bool,
    outbox: Option<Arc<Mutex<Vec<SentEmail>>>>,
    pushes: Option<Arc<Mutex<Vec<SentPush>>>>,
    /// Tests: make the next N deliveries fail
    fail_next: Arc<AtomicU32>,
    pub vapid: Option<Arc<Vapid>>,
}

impl Mailer {
    pub fn new(cfg: &Config) -> Self {
        let vapid = match Vapid::from_env() {
            None => None,
            Some(Ok(v)) => Some(Arc::new(v)),
            Some(Err(e)) => {
                tracing::error!(error = %e, "VAPID keys are invalid; push notifications are disabled");
                None
            }
        };
        Mailer {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("client"),
            api_key: cfg.resend_api_key.clone(),
            from: cfg.email_from.clone(),
            site_url: cfg.site_url.trim_end_matches('/').to_string(),
            dev_log: !cfg.cookie_secure,
            outbox: None,
            pushes: None,
            fail_next: Arc::new(AtomicU32::new(0)),
            vapid,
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
            pushes: None,
            fail_next: Arc::new(AtomicU32::new(0)),
            vapid: None,
        }
    }

    /// Records every email in memory instead of sending it (tests).
    pub fn capturing(site_url: &str) -> (Self, Arc<Mutex<Vec<SentEmail>>>) {
        let outbox = Arc::new(Mutex::new(Vec::new()));
        let (public, private) = Vapid::generate();
        let _ = public;
        let m = Mailer {
            client: reqwest::Client::new(),
            api_key: None,
            from: None,
            site_url: site_url.to_string(),
            dev_log: false,
            outbox: Some(outbox.clone()),
            pushes: Some(Arc::new(Mutex::new(Vec::new()))),
            fail_next: Arc::new(AtomicU32::new(0)),
            vapid: Some(Arc::new(
                Vapid::new(&private, "mailto:test@example.com").unwrap(),
            )),
        };
        (m, outbox)
    }

    /// Tests: pushes recorded by a capturing mailer.
    pub fn captured_pushes(&self) -> Vec<SentPush> {
        self.pushes
            .as_ref()
            .map(|p| p.lock().unwrap().clone())
            .unwrap_or_default()
    }

    /// Tests: make the next `n` deliveries fail.
    pub fn fail_next(&self, n: u32) {
        self.fail_next.store(n, Ordering::SeqCst);
    }

    fn should_fail(&self) -> bool {
        self.fail_next
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
    }

    pub async fn deliver_email(
        &self,
        to: &str,
        subject: &str,
        html: &str,
        text: &str,
        reply_to: Option<&str>,
    ) -> Outcome {
        if let Some(outbox) = &self.outbox {
            if self.should_fail() {
                return Outcome::Failed("test failure".into());
            }
            outbox.lock().unwrap().push(SentEmail {
                to: to.to_string(),
                subject: subject.to_string(),
                text: text.to_string(),
            });
            return Outcome::Sent;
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
            return Outcome::Skipped("email not configured".into());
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
            Ok(r) if r.status().is_success() => Outcome::Sent,
            Ok(r) => Outcome::Failed(format!("Resend returned {}", r.status())),
            Err(e) => Outcome::Failed(format!("network: {}", e.without_url())),
        }
    }

    pub async fn deliver_push(
        &self,
        endpoint: &str,
        p256dh: &str,
        auth: &str,
        payload: &serde_json::Value,
    ) -> Outcome {
        let Some(vapid) = &self.vapid else {
            return Outcome::Skipped("push not configured".into());
        };
        if let Some(p) = &self.pushes {
            if self.should_fail() {
                return Outcome::Failed("test failure".into());
            }
            if endpoint.contains("gone") {
                return Outcome::Gone;
            }
            p.lock().unwrap().push(SentPush {
                subscription_endpoint: endpoint.to_string(),
                payload: payload.clone(),
            });
            return Outcome::Sent;
        }
        match webpush::send(
            &self.client,
            vapid,
            endpoint,
            p256dh,
            auth,
            payload.to_string().as_bytes(),
            24 * 3600,
        )
        .await
        {
            Ok(()) => Outcome::Sent,
            Err(webpush::PushError::Gone) => Outcome::Gone,
            Err(webpush::PushError::Failed(e)) => Outcome::Failed(e),
        }
    }

    /// Direct send without the outbox: only for account emails (verify / reset), which carry
    /// short-lived secrets and which the guest can simply request again.
    async fn send(
        &self,
        to: &str,
        subject: &str,
        html: String,
        text: String,
        reply_to: Option<&str>,
    ) {
        if let Outcome::Failed(e) = self
            .deliver_email(to, subject, &html, &text, reply_to)
            .await
        {
            tracing::error!(error = %e, subject, "email send failed");
        }
    }
}

/// Queue a booking email in the outbox and try to deliver it now.
#[allow(clippy::too_many_arguments)]
async fn queue(
    m: &Mailer,
    pool: &PgPool,
    key: String,
    kind: &str,
    to: &str,
    subject: &str,
    html: String,
    text: String,
    reply_to: Option<&str>,
    booking: Option<Uuid>,
) {
    let id = crate::outbox::enqueue_email(
        pool,
        &crate::outbox::Email {
            key: &key,
            kind,
            to,
            subject,
            html: &html,
            text: &text,
            reply_to,
            booking_id: booking,
            is_alert: false,
        },
    )
    .await;
    match id {
        Ok(Some(id)) => crate::outbox::deliver(pool, m, id).await,
        Ok(None) => {}
        Err(e) => tracing::error!(error = %e, kind, "could not queue email"),
    }
}

fn short_hash(token: &str) -> String {
    crate::auth::token_hash(token)[..16].to_string()
}

pub fn esc(s: &str) -> String {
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

/// Like `layout`, with a call-to-action button under the details table.
fn layout_rows_button(
    title: &str,
    intro: &str,
    rows: &[(String, String)],
    button: &str,
    link: &str,
    footer: &str,
) -> (String, String) {
    let (html, text) = layout(title, intro, rows, footer);
    let btn = format!(
        "</table><p style=\"margin:20px 0\"><a href=\"{}\" style=\"display:inline-block;background:#B51F26;color:#fff;text-decoration:none;font-weight:700;padding:12px 22px;border-radius:999px\">{}</a></p>",
        esc(link),
        esc(button)
    );
    let html = html.replacen("</table>", &btn, 1);
    // Link once, just before the footer (the last paragraph).
    let text = match text.rfind("\n\n") {
        Some(i) => format!("{}\n\n{button}: {link}{}", &text[..i], &text[i..]),
        None => format!("{text}\n\n{button}: {link}"),
    };
    (html, text)
}

/// Where host notifications go: the address in Admin -> Settings plus ADMIN_NOTIFY_EMAILS
/// (comma-separated), without duplicates.
pub async fn admin_recipients(pool: &PgPool) -> Vec<String> {
    let c = contact(pool).await;
    let mut out: Vec<String> = vec![];
    let env = std::env::var("ADMIN_NOTIFY_EMAILS").unwrap_or_default();
    let legacy = std::env::var("ADMIN_NOTIFICATION_EMAIL").unwrap_or_default();
    for e in std::iter::once(c.notification_email.as_str())
        .chain(env.split(','))
        .chain(std::iter::once(legacy.as_str()))
    {
        let e = e.trim().to_lowercase();
        if e.contains('@') && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

fn dhaka_time(t: chrono::DateTime<chrono::Utc>) -> String {
    t.with_timezone(&crate::dates::DEFAULT_TZ)
        .format("%-I:%M %p, %a %-d %b")
        .to_string()
}

struct PayTo {
    bkash: String,
    nagad: String,
    instructions: String,
}

async fn pay_to(pool: &PgPool) -> PayTo {
    let r: Option<(String, String, String)> = sqlx::query_as(
        "SELECT bkash_number, nagad_number, payment_instructions FROM site_settings WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    let (bkash, nagad, instructions) = r.unwrap_or_default();
    PayTo {
        bkash,
        nagad,
        instructions,
    }
}

pub fn pay_link(site_url: &str, b: &Booking, token: &str) -> String {
    format!("{site_url}/pay/{}?t={token}", b.reference)
}

/// Approved: ask the guest to pay the deposit (or the full amount for short stays).
pub async fn payment_requested(m: &Mailer, pool: &PgPool, b: &Booking, token: &str) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let to = pay_to(pool).await;
    let mut r = rows(b, &p);
    r.push((
        if b.balance_amount > 0 {
            "Pay now (20% deposit)"
        } else {
            "Pay now"
        }
        .into(),
        bdt(b.deposit_amount),
    ));
    if b.balance_amount > 0 {
        r.push(("Pay at check-in".into(), bdt(b.balance_amount)));
    }
    if let Some(t) = b.payment_expires_at {
        r.push(("Pay before".into(), dhaka_time(t)));
    }
    if !to.bkash.is_empty() {
        r.push(("bKash (Send Money)".into(), to.bkash.clone()));
    }
    if !to.nagad.is_empty() {
        r.push(("Nagad (Send Money)".into(), to.nagad.clone()));
    }
    let (html, text) = layout_rows_button(
        "Your dates are available. Please pay to confirm.",
        &format!(
            "Hello {}, we have approved your request for {}. We are holding the dates for you. Open the link below to pay {} by bKash or Nagad (you can apply a coupon code there first), then enter your transaction ID (TrxID) on the same page. {}",
            b.guest_name,
            p.name,
            bdt(b.deposit_amount),
            to.instructions
        ),
        &r,
        "Pay now",
        &pay_link(&m.site_url, b, token),
        &format!(
            "If we don't receive payment in time, the dates are released.{}",
            if c.phone.is_empty() {
                String::new()
            } else {
                format!(" Questions? Call or WhatsApp {}.", c.phone)
            }
        ),
    );
    queue(
        m,
        pool,
        format!("pay_requested:{}:{}", b.id, short_hash(token)),
        "payment_requested",
        &b.guest_email,
        &format!("Payment needed to confirm {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;
}

/// The request was turned down.
pub async fn booking_rejected(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let reason = b
        .cancel_reason
        .as_deref()
        .map(|r| format!(" Note from the host: {r}"))
        .unwrap_or_default();
    let (html, text) = layout(
        "We can't accept your request",
        &format!(
            "Dear {}, we are sorry, but we can't accept your booking request {} at {} for these dates.{reason}",
            b.guest_name, b.reference, p.name
        ),
        &rows(b, &p),
        &format!(
            "Nothing has been charged. You are welcome to request other dates at {}.",
            m.site_url
        ),
    );
    queue(
        m,
        pool,
        format!("rejected:{}", b.id),
        "booking_rejected",
        &b.guest_email,
        &format!("Booking request not accepted – {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;
}

/// A guest reported a payment: ask the hosts to check it.
pub async fn payment_submitted(
    m: &Mailer,
    pool: &PgPool,
    b: &Booking,
    method: &str,
    sender: &str,
    trx_id: &str,
) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    push_hosts(
        m,
        pool,
        format!("push_pay_submitted:{}:{trx_id}", b.id),
        "payment_submitted",
        "Payment to verify",
        format!(
            "{}: {} sent {} by {}. Check it arrived.",
            b.reference,
            first_name(&b.guest_name),
            bdt(b.deposit_amount),
            if method == "NAGAD" { "Nagad" } else { "bKash" }
        ),
        "/admin/payments",
        b.id,
    )
    .await;
    let mut r = rows(b, &p);
    r.push(("Guest".into(), b.guest_name.clone()));
    r.push(("Expected amount".into(), bdt(b.deposit_amount)));
    r.push(("Method".into(), method.to_string()));
    r.push(("Sender number".into(), sender.to_string()));
    r.push(("TrxID".into(), trx_id.to_string()));
    let (html, text) = layout_rows_button(
        &format!("Payment submitted for {}", b.reference),
        "Check that this payment has arrived in your account, then verify it to confirm the booking.",
        &r,
        "Verify payment",
        &format!("{}/admin/payments", m.site_url),
        "The booking is confirmed only after you verify the payment.",
    );
    for to in admin_recipients(pool).await {
        queue(
            m,
            pool,
            format!("pay_submitted:{}:{}:{}", b.id, trx_id, to),
            "payment_submitted",
            &to,
            &format!("Payment to verify {} – {}", b.reference, p.name),
            html.clone(),
            text.clone(),
            Some(&b.guest_email),
            Some(b.id),
        )
        .await;
    }
}

/// The host could not find the payment: ask the guest to check and resubmit.
pub async fn payment_rejected(m: &Mailer, pool: &PgPool, b: &Booking, token: &str) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let mut r = rows(b, &p);
    r.push(("Amount due".into(), bdt(b.deposit_amount)));
    if let Some(t) = b.payment_expires_at {
        r.push(("Pay before".into(), dhaka_time(t)));
    }
    let (html, text) = layout_rows_button(
        "We could not verify your payment",
        &format!(
            "Hello {}, we could not find a payment matching the transaction ID you gave for {}. Please check the TrxID and amount, then submit again. Your dates are still held until the time below.",
            b.guest_name, b.reference
        ),
        &r,
        "Submit payment again",
        &pay_link(&m.site_url, b, token),
        &if c.phone.is_empty() {
            "Reply to this email if you need help.".to_string()
        } else {
            format!("Need help? Call or WhatsApp {}.", c.phone)
        },
    );
    queue(
        m,
        pool,
        format!("pay_rejected:{}:{}", b.id, short_hash(token)),
        "payment_rejected",
        &b.guest_email,
        &format!("Payment not verified – {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;
}

/// The guest didn't pay in time: the dates were released.
pub async fn booking_expired(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let (html, text) = layout(
        "Your booking was released",
        &format!(
            "Dear {}, we did not receive payment for {} in time, so the dates have been released.",
            b.guest_name, b.reference
        ),
        &rows(b, &p),
        &format!(
            "If you already paid, please contact us right away{} with your TrxID.",
            if c.phone.is_empty() {
                String::new()
            } else {
                format!(" on {}", c.phone)
            }
        ),
    );
    queue(
        m,
        pool,
        format!("released:{}", b.id),
        "booking_released",
        &b.guest_email,
        &format!("Booking released – {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;
}

/// Nobody answered the request within 24 hours.
pub async fn request_expired(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let c = contact(pool).await;
    let (html, text) = layout(
        "We could not reply to your request in time",
        &format!(
            "Dear {}, we are sorry: we were not able to reply to your request {} for {} in time, so it has been closed. Nothing has been charged.",
            b.guest_name, b.reference, p.name
        ),
        &rows(b, &p),
        &format!(
            "If you still want to stay, please send a new request at {}{}.",
            m.site_url,
            if c.phone.is_empty() {
                String::new()
            } else {
                format!(" or call us on {}", c.phone)
            }
        ),
    );
    queue(
        m,
        pool,
        format!("request_expired:{}", b.id),
        "request_expired",
        &b.guest_email,
        &format!("About your request {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;
}

/// The payment deadline is close (the link itself is only in the first email: we keep just its hash).
pub async fn payment_reminder(m: &Mailer, pool: &PgPool, b: &Booking) {
    let Some(p) = prop_info(pool, b).await else {
        return;
    };
    let Some(until) = b.payment_expires_at else {
        return;
    };
    let c = contact(pool).await;
    let mut r = rows(b, &p);
    r.push(("Amount due".into(), bdt(b.deposit_amount)));
    r.push(("Pay before".into(), dhaka_time(until)));
    let (html, text) = layout(
        "Reminder: please pay to keep your dates",
        &format!(
            "Hello {}, we are still holding {} for you, but we have not received your payment yet. Please pay and enter your TrxID using the link in our earlier email, or sign in to your account at {}/account.",
            b.guest_name, p.name, m.site_url
        ),
        &r,
        "If payment does not arrive in time, the dates are released.",
    );
    queue(
        m,
        pool,
        format!("pay_reminder:{}:{}", b.id, until.timestamp()),
        "payment_reminder",
        &b.guest_email,
        &format!("Reminder: payment for {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;
}

/// Push to every host device (the matching emails are sent separately).
#[allow(clippy::too_many_arguments)]
async fn push_hosts(
    m: &Mailer,
    pool: &PgPool,
    key: String,
    kind: &str,
    title: &str,
    body: String,
    url: &str,
    booking: Uuid,
) {
    crate::outbox::notify_hosts(
        pool,
        m,
        &crate::outbox::Push {
            key: &key,
            kind,
            title,
            body: &body,
            url,
            booking_id: Some(booking),
            is_alert: false,
        },
        None,
    )
    .await;
}

fn first_name(full: &str) -> &str {
    full.split_whitespace().next().unwrap_or("Guest")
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
    push_hosts(
        m,
        pool,
        format!("push_requested:{}", b.id),
        "new_request",
        "New booking request",
        format!(
            "{}: {}, {}, {} to {}, {} guest{}",
            b.reference,
            first_name(&b.guest_name),
            p.name,
            b.check_in.format("%-d %b"),
            b.check_out.format("%-d %b"),
            b.guests,
            if b.guests > 1 { "s" } else { "" }
        ),
        "/admin",
        b.id,
    )
    .await;
    let c = contact(pool).await;
    let (html, text) = layout(
        "We received your booking request",
        &format!(
            "Hello {}, thank you for choosing Lakeview Stay. We will check your request and, if the dates are free, email you a link to pay {}{} and secure them. The dates are not reserved until then.",
            b.guest_name,
            bdt(b.deposit_amount),
            if b.balance_amount > 0 {
                " (a 20% deposit)"
            } else {
                ""
            }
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
    queue(
        m,
        pool,
        format!("requested:{}", b.id),
        "booking_requested",
        &b.guest_email,
        &format!("Booking request received – {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;

    for admin_to in admin_recipients(pool).await {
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
        queue(
            m,
            pool,
            format!("requested_host:{}:{}", b.id, admin_to),
            "booking_requested_host",
            &admin_to,
            &format!("New booking request {} – {}", b.reference, p.name),
            html,
            text,
            Some(&b.guest_email),
            Some(b.id),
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
            "Hello {}, your booking at {} is confirmed. We look forward to hosting you.",
            b.guest_name, p.name
        ),
        &{
            let mut r = rows(b, &p);
            if b.balance_amount > 0 {
                r.push(("Balance to pay at check-in".into(), bdt(b.balance_amount)));
            }
            r
        },
        &format!(
            "Address and arrival details will be shared before check-in.{}",
            if c.phone.is_empty() {
                String::new()
            } else {
                format!(" Phone/WhatsApp: {}.", c.phone)
            }
        ),
    );
    queue(
        m,
        pool,
        format!("confirmed:{}", b.id),
        "booking_confirmed",
        &b.guest_email,
        &format!("Booking confirmed – {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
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
    queue(
        m,
        pool,
        format!(
            "cancelled:{}:{}",
            b.id,
            b.cancelled_at.map(|t| t.timestamp()).unwrap_or(0)
        ),
        "booking_cancelled",
        &b.guest_email,
        &format!("Booking cancelled – {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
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
    queue(
        m,
        pool,
        format!("withdrawn:{}", b.id),
        "booking_withdrawn",
        &b.guest_email,
        &format!("Request withdrawn – {}", b.reference),
        html,
        text,
        Some(&c.email),
        Some(b.id),
    )
    .await;

    for admin_to in admin_recipients(pool).await {
        let mut r = rows(b, &p);
        r.push(("Guest".into(), b.guest_name.clone()));
        r.push(("Email".into(), b.guest_email.clone()));
        let (html, text) = layout(
            &format!("Request {} withdrawn by the guest", b.reference),
            "The guest withdrew this request from their account. The dates are free again. No action is needed.",
            &r,
            &format!("See it at {}/admin/bookings/{}", m.site_url, b.id),
        );
        queue(
            m,
            pool,
            format!("withdrawn_host:{}:{}", b.id, admin_to),
            "booking_withdrawn_host",
            &admin_to,
            &format!("Request withdrawn {} – {}", b.reference, p.name),
            html,
            text,
            Some(&b.guest_email),
            Some(b.id),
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
