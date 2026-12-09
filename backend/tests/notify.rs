//! Notifications: the outbox (dedupe, claiming, retries, dead letters), Web Push
//! subscriptions, reminders, expiry and host alerts.

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::*;
use futures_util::future::BoxFuture;
use http_body_util::BodyExt;
use lakeviewstay_api::booking::flow;
use lakeviewstay_api::booking::service::{Booking, Source, create_booking};
use lakeviewstay_api::calendar::fetch::{FeedFetchError, FeedSource};
use lakeviewstay_api::config::Config;
use lakeviewstay_api::notify::{self, Mailer, SentEmail};
use lakeviewstay_api::state::AppState;
use lakeviewstay_api::{outbox, reminders};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

struct NoFeeds;
impl FeedSource for NoFeeds {
    fn fetch<'a>(&'a self, _u: &'a str) -> BoxFuture<'a, Result<String, FeedFetchError>> {
        Box::pin(async { Err(FeedFetchError("offline".into())) })
    }
}

struct Env {
    app: Router,
    pool: PgPool,
    m: Arc<Mailer>,
    mails: Arc<std::sync::Mutex<Vec<SentEmail>>>,
}

fn env(pool: &PgPool) -> Env {
    let (mailer, mails) = Mailer::capturing("http://localhost:3000");
    let m = Arc::new(mailer);
    let state = AppState {
        pool: pool.clone(),
        config: Arc::new(Config {
            client_ip_header: Some("x-forwarded-for".into()),
            ..Config::for_tests("unused")
        }),
        feeds: Arc::new(NoFeeds),
        mailer: m.clone(),
    };
    Env {
        app: lakeviewstay_api::http::router(state),
        pool: pool.clone(),
        m,
        mails,
    }
}

impl Env {
    fn emails_to(&self, to: &str) -> Vec<SentEmail> {
        self.mails
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.to == to)
            .cloned()
            .collect()
    }
    async fn call(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        cookie: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-forwarded-for", "10.9.9.9")
            .header(header::ORIGIN, "http://localhost:3000");
        if body.is_some() {
            b = b.header(header::CONTENT_TYPE, "application/json");
        }
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        let res = self
            .app
            .clone()
            .oneshot(
                b.body(
                    body.map(|v| Body::from(v.to_string()))
                        .unwrap_or_else(Body::empty),
                )
                .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
    async fn login(&self, email: &str) -> String {
        lakeviewstay_api::auth::upsert_admin(&self.pool, email, "a-long-test-password", None)
            .await
            .unwrap();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/auth/login")
            .header(header::ORIGIN, "http://localhost:3000")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"email": email, "password": "a-long-test-password"}).to_string(),
            ))
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        res.headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }
    async fn subscribe(&self, cookie: &str, endpoint: &str) -> (StatusCode, Value) {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        // a real P-256 point, so the keys pass validation
        let (public, _) = lakeviewstay_api::webpush::Vapid::generate();
        self.call(
            Method::POST,
            "/api/admin/push/subscribe",
            Some(json!({"endpoint": endpoint, "keys": {"p256dh": public, "auth": b64.encode([7u8; 16])}, "device": "Test phone"})),
            Some(cookie),
        )
        .await
    }
    /// Make every unfinished row due now, then run the worker once.
    async fn retry_now(&self) {
        sqlx::query(
            "UPDATE notification_outbox SET next_attempt_at = now() WHERE status = 'FAILED'",
        )
        .execute(&self.pool)
        .await
        .unwrap();
        outbox::run_due(&self.pool, &self.m, 100).await;
    }
}

async fn booking(pool: &PgPool, ci: &str, co: &str) -> Booking {
    let p = make_property(pool, PropOpts::default()).await;
    let mut s = stay(p, ci, co);
    s.guest_name = "Rahim Uddin".into();
    s.guest_email = "rahim@example.com".into();
    s.guest_phone = "+8801712345678".into();
    create_booking(pool, &s, Source::Website, false, now())
        .await
        .unwrap()
}

async fn rows(pool: &PgPool, kind: &str) -> Vec<(String, i32, bool)> {
    sqlx::query_as("SELECT status, attempts, body_text IS NOT NULL FROM notification_outbox WHERE kind = $1 ORDER BY created_at")
        .bind(kind)
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn the_same_event_is_sent_once_and_its_content_is_erased(pool: PgPool) {
    let e = env(&pool);
    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    notify::booking_confirmed(&e.m, &pool, &b).await;
    notify::booking_confirmed(&e.m, &pool, &b).await;
    assert_eq!(e.emails_to("rahim@example.com").len(), 1);
    assert_eq!(
        rows(&pool, "booking_confirmed").await,
        vec![("SENT".into(), 1, false)]
    );
}

#[sqlx::test]
async fn a_failed_send_is_retried_with_backoff(pool: PgPool) {
    let e = env(&pool);
    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    e.m.fail_next(1);
    notify::booking_confirmed(&e.m, &pool, &b).await;
    assert!(e.emails_to("rahim@example.com").is_empty());
    assert_eq!(
        rows(&pool, "booking_confirmed").await,
        vec![("FAILED".into(), 1, true)]
    );
    let wait: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM next_attempt_at - now())::float8 FROM notification_outbox",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        (50.0..=61.0).contains(&wait),
        "first retry after about a minute, got {wait}"
    );
    // not due yet: the worker leaves it alone
    outbox::run_due(&pool, &e.m, 100).await;
    assert!(e.emails_to("rahim@example.com").is_empty());
    e.retry_now().await;
    assert_eq!(e.emails_to("rahim@example.com").len(), 1);
    assert_eq!(
        rows(&pool, "booking_confirmed").await,
        vec![("SENT".into(), 2, false)]
    );
    assert_eq!(outbox::backoff(2), chrono::Duration::minutes(5));
    assert_eq!(outbox::backoff(4), chrono::Duration::hours(2));
}

#[sqlx::test]
async fn five_failures_mark_it_dead_and_raise_one_alert(pool: PgPool) {
    let e = env(&pool);
    sqlx::query("UPDATE site_settings SET notification_email = 'host@example.com' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    e.m.fail_next(5);
    notify::booking_confirmed(&e.m, &pool, &b).await;
    for _ in 0..4 {
        e.retry_now().await;
    }
    assert_eq!(
        rows(&pool, "booking_confirmed").await,
        vec![("DEAD".into(), 5, false)]
    );
    let alerts: Vec<(String, Option<Uuid>)> =
        sqlx::query_as("SELECT kind, booking_id FROM admin_alerts")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        alerts,
        vec![("NOTIFICATION_FAILED".to_string(), Some(b.id))]
    );
    // the hosts were told by email
    assert_eq!(
        e.emails_to("host@example.com")
            .iter()
            .filter(|m| m.subject.starts_with("Alert:"))
            .count(),
        1
    );
    e.retry_now().await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_alerts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test]
async fn failing_alert_notices_do_not_raise_more_alerts(pool: PgPool) {
    let e = env(&pool);
    sqlx::query("UPDATE site_settings SET notification_email = 'host@example.com' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    e.m.fail_next(1000);
    lakeviewstay_api::alerts::raise(
        &pool,
        &e.m,
        &lakeviewstay_api::alerts::Alert {
            kind: "TEST",
            title: "Test",
            message: "x",
            booking_id: None,
            key: "t1",
        },
    )
    .await;
    for _ in 0..6 {
        e.retry_now().await;
    }
    let dead: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notification_outbox WHERE status = 'DEAD' AND is_alert",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(dead, 1);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_alerts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test]
async fn only_one_sender_can_claim_a_row_and_a_stuck_claim_is_retried(pool: PgPool) {
    let e = env(&pool);
    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    let id = outbox::enqueue_email(
        &pool,
        &outbox::Email {
            key: "race",
            kind: "race",
            to: "x@example.com",
            subject: "s",
            html: "h",
            text: "t",
            reply_to: None,
            booking_id: Some(b.id),
            is_alert: false,
        },
    )
    .await
    .unwrap()
    .unwrap();
    let (m1, m2) = (e.m.clone(), e.m.clone());
    let (p1, p2) = (pool.clone(), pool.clone());
    let _ = tokio::join!(
        tokio::spawn(async move { outbox::deliver(&p1, &m1, id).await }),
        tokio::spawn(async move { outbox::deliver(&p2, &m2, id).await }),
        outbox::run_due(&pool, &e.m, 10),
    );
    assert_eq!(e.emails_to("x@example.com").len(), 1);

    // a sender that crashed mid-send leaves SENDING with a lease; once it runs out the row is due again
    let id2 = outbox::enqueue_email(
        &pool,
        &outbox::Email {
            key: "stuck",
            kind: "stuck",
            to: "y@example.com",
            subject: "s",
            html: "h",
            text: "t",
            reply_to: None,
            booking_id: None,
            is_alert: false,
        },
    )
    .await
    .unwrap()
    .unwrap();
    sqlx::query("UPDATE notification_outbox SET status = 'SENDING', locked_until = now() + interval '1 minute' WHERE id = $1").bind(id2).execute(&pool).await.unwrap();
    outbox::run_due(&pool, &e.m, 10).await;
    assert!(e.emails_to("y@example.com").is_empty(), "lease still held");
    sqlx::query(
        "UPDATE notification_outbox SET locked_until = now() - interval '1 second' WHERE id = $1",
    )
    .bind(id2)
    .execute(&pool)
    .await
    .unwrap();
    outbox::run_due(&pool, &e.m, 10).await;
    assert_eq!(e.emails_to("y@example.com").len(), 1);
}

#[sqlx::test]
async fn hosts_get_a_push_for_new_requests_and_payments(pool: PgPool) {
    let e = env(&pool);
    let host = e.login("host@example.com").await;
    let (st, info) = e
        .subscribe(&host, "https://fcm.googleapis.com/fcm/send/device-1")
        .await;
    assert_eq!(st, StatusCode::OK, "{info}");
    assert_eq!(info["devices"].as_array().unwrap().len(), 1);
    {
        use sha2::Digest;
        let tag = hex::encode(sha2::Sha256::digest(
            b"https://fcm.googleapis.com/fcm/send/device-1",
        ));
        assert_eq!(info["devices"][0]["endpointTag"], tag[..16]);
        assert!(info["devices"][0].get("endpoint").is_none());
    }
    assert!(info["publicKey"].as_str().unwrap().len() > 80);

    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    notify::booking_requested(&e.m, &pool, &b).await;
    let pushes = e.m.captured_pushes();
    assert_eq!(pushes.len(), 1);
    let p = &pushes[0].payload;
    assert_eq!(p["title"], "New booking request");
    assert_eq!(p["url"], "/admin");
    let body = p["body"].as_str().unwrap();
    assert!(body.contains(&b.reference) && body.contains("Rahim"));
    // lock screens see this: no surname, email or phone
    assert!(
        !body.contains("Uddin") && !body.contains("@") && !body.contains("1712"),
        "{body}"
    );

    notify::payment_submitted(&e.m, &pool, &b, "BKASH", "01811222333", "TRX12345").await;
    let pushes = e.m.captured_pushes();
    assert_eq!(pushes.len(), 2);
    assert_eq!(pushes[1].payload["url"], "/admin/payments");
    // a re-sent event is not pushed again
    notify::booking_requested(&e.m, &pool, &b).await;
    assert_eq!(e.m.captured_pushes().len(), 2);

    // test button
    let (st, r) = e
        .call(Method::POST, "/api/admin/push/test", None, Some(&host))
        .await;
    assert_eq!((st, r["queued"].as_i64()), (StatusCode::OK, Some(1)));
}

#[sqlx::test]
async fn push_subscriptions_are_validated_owned_and_cleaned_up(pool: PgPool) {
    let e = env(&pool);
    let host = e.login("host@example.com").await;
    assert_eq!(
        e.call(Method::GET, "/api/admin/push", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    // only real push services: the server POSTs to this URL
    for bad in [
        "https://evil.example.com/x",
        "http://fcm.googleapis.com/x",
        "https://fcm.googleapis.com:8443/x",
        "https://169.254.169.254/latest",
    ] {
        assert_eq!(
            e.subscribe(&host, bad).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}"
        );
    }
    // a subscription the push service says is gone is deleted at the next send
    assert_eq!(
        e.subscribe(&host, "https://fcm.googleapis.com/fcm/send/gone-1")
            .await
            .0,
        StatusCode::OK
    );
    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    notify::booking_requested(&e.m, &pool, &b).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM push_subscriptions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // a deactivated co-host stops receiving pushes at once
    let admin = e.login("owner@example.com").await;
    let staff = e.login("cohost@example.com").await;
    assert_eq!(
        e.subscribe(&staff, "https://web.push.apple.com/device-2")
            .await
            .0,
        StatusCode::OK
    );
    let staff_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'cohost@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let (st, _) = e
        .call(
            Method::PATCH,
            &format!("/api/admin/users/{staff_id}"),
            Some(json!({"isActive": false})),
            Some(&admin),
        )
        .await;
    assert!(st.is_success(), "{st}");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM push_subscriptions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // unsubscribe removes only your own device
    assert_eq!(
        e.subscribe(&host, "https://fcm.googleapis.com/fcm/send/device-3")
            .await
            .0,
        StatusCode::OK
    );
    let (_, r) = e
        .call(
            Method::POST,
            "/api/admin/push/unsubscribe",
            Some(json!({"endpoint": "https://fcm.googleapis.com/fcm/send/device-3"})),
            Some(&admin),
        )
        .await;
    assert_eq!(r["devices"].as_array().unwrap().len(), 0);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM push_subscriptions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let (_, r) = e
        .call(
            Method::POST,
            "/api/admin/push/unsubscribe",
            Some(json!({"endpoint": "https://fcm.googleapis.com/fcm/send/device-3"})),
            Some(&host),
        )
        .await;
    assert_eq!(r["devices"].as_array().unwrap().len(), 0);
}

#[sqlx::test]
async fn waiting_requests_remind_hosts_once_and_expire_after_24_hours(pool: PgPool) {
    let e = env(&pool);
    let host = e.login("host@example.com").await;
    e.subscribe(&host, "https://fcm.googleapis.com/fcm/send/device-1")
        .await;
    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    sqlx::query("UPDATE bookings SET created_at = now() - interval '3 hours' WHERE id = $1")
        .bind(b.id)
        .execute(&pool)
        .await
        .unwrap();
    reminders::tick(&pool, &e.m).await;
    reminders::tick(&pool, &e.m).await;
    let titles: Vec<String> =
        e.m.captured_pushes()
            .iter()
            .map(|p| p.payload["title"].as_str().unwrap().to_string())
            .collect();
    assert_eq!(titles, vec!["Request waiting 2 hours"]);

    sqlx::query("UPDATE bookings SET created_at = now() - interval '25 hours', approval_expires_at = now() - interval '1 hour' WHERE id = $1")
        .bind(b.id)
        .execute(&pool)
        .await
        .unwrap();
    reminders::tick(&pool, &e.m).await;
    let status: String = sqlx::query_scalar("SELECT status FROM bookings WHERE id = $1")
        .bind(b.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "REJECTED");
    let mails = e.emails_to("rahim@example.com");
    assert_eq!(mails.len(), 1);
    assert!(
        mails[0].text.contains("not able to reply")
            && !mails[0].text.to_lowercase().contains("reject")
    );
    let (st, alerts) = e
        .call(Method::GET, "/api/admin/alerts", None, Some(&host))
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(alerts[0]["kind"], "REQUEST_EXPIRED");
    // approving now is refused: someone (the clock) already handled it
    assert_eq!(
        flow::approve(&pool, b.id).await.err().unwrap().code(),
        Some("ALREADY_HANDLED")
    );
    reminders::tick(&pool, &e.m).await;
    assert_eq!(e.emails_to("rahim@example.com").len(), 1);
}

#[sqlx::test]
async fn guests_are_reminded_before_the_payment_deadline_and_told_when_it_passes(pool: PgPool) {
    let e = env(&pool);
    let b = booking(&pool, "2030-02-01", "2030-02-03").await;
    flow::approve(&pool, b.id).await.ok().unwrap();
    // just approved: no reminder yet
    reminders::tick(&pool, &e.m).await;
    assert!(e.emails_to("rahim@example.com").is_empty());
    sqlx::query("UPDATE bookings SET approved_at = now() - interval '5 hours', payment_expires_at = now() + interval '1 hour' WHERE id = $1")
        .bind(b.id)
        .execute(&pool)
        .await
        .unwrap();
    reminders::tick(&pool, &e.m).await;
    reminders::tick(&pool, &e.m).await;
    let subjects: Vec<String> = e
        .emails_to("rahim@example.com")
        .into_iter()
        .map(|m| m.subject)
        .collect();
    assert_eq!(subjects.len(), 1);
    assert!(subjects[0].starts_with("Reminder: payment"));

    sqlx::query(
        "UPDATE bookings SET payment_expires_at = now() - interval '1 minute' WHERE id = $1",
    )
    .bind(b.id)
    .execute(&pool)
    .await
    .unwrap();
    reminders::tick(&pool, &e.m).await;
    reminders::tick(&pool, &e.m).await;
    let subjects: Vec<String> = e
        .emails_to("rahim@example.com")
        .into_iter()
        .map(|m| m.subject)
        .collect();
    assert_eq!(subjects.len(), 2);
    assert!(subjects[1].starts_with("Booking released"));
}

#[sqlx::test]
async fn an_airbnb_reservation_over_a_held_booking_raises_one_alert_that_can_be_resolved(
    pool: PgPool,
) {
    let e = env(&pool);
    let host = e.login("host@example.com").await;
    let b = booking(&pool, "2030-02-01", "2030-02-05").await;
    flow::approve(&pool, b.id).await.ok().unwrap();
    add_external_event(&pool, b.property_id, "2030-02-03", "2030-02-06").await;
    reminders::tick(&pool, &e.m).await;
    reminders::tick(&pool, &e.m).await;
    let (_, alerts) = e
        .call(Method::GET, "/api/admin/alerts", None, Some(&host))
        .await;
    let list = alerts.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["kind"], "AIRBNB_CLASH");
    assert_eq!(
        e.call(Method::GET, "/api/admin/counts", None, Some(&host))
            .await
            .1["openAlerts"],
        1
    );

    let id = list[0]["id"].as_str().unwrap();
    let (st, a) = e
        .call(
            Method::POST,
            &format!("/api/admin/alerts/{id}/resolve"),
            None,
            Some(&host),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(a["resolvedBy"], "host@example.com");
    let (st, a) = e
        .call(
            Method::POST,
            &format!("/api/admin/alerts/{id}/resolve"),
            None,
            Some(&host),
        )
        .await;
    assert_eq!(
        (st, a["code"].as_str()),
        (StatusCode::CONFLICT, Some("ALREADY_HANDLED"))
    );
    assert_eq!(
        e.call(Method::GET, "/api/admin/alerts", None, Some(&host))
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        e.call(Method::GET, "/api/admin/alerts?all=true", None, Some(&host))
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // resolved: the same clash is not raised again
    reminders::tick(&pool, &e.m).await;
    assert_eq!(
        e.call(Method::GET, "/api/admin/counts", None, Some(&host))
            .await
            .1["openAlerts"],
        0
    );
}
