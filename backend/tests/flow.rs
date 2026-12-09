//! Approval and payment flow over HTTP: approve / reject, the guest payment page,
//! verification, balances, expiry, idempotency and who may do what.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::*;
use futures_util::future::BoxFuture;
use http_body_util::BodyExt;
use lakeviewstay_api::booking::service::{Source, create_booking};
use lakeviewstay_api::calendar::fetch::{FeedFetchError, FeedSource};
use lakeviewstay_api::config::Config;
use lakeviewstay_api::notify::{Mailer, SentEmail};
use lakeviewstay_api::state::AppState;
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

type Outbox = Arc<Mutex<Vec<SentEmail>>>;

fn app(pool: &PgPool) -> (Router, Outbox) {
    let (mailer, outbox) = Mailer::capturing("http://localhost:3000");
    let state = AppState {
        pool: pool.clone(),
        config: Arc::new(Config {
            client_ip_header: Some("x-forwarded-for".into()),
            ..Config::for_tests("unused")
        }),
        feeds: Arc::new(NoFeeds),
        mailer: Arc::new(mailer),
    };
    (lakeviewstay_api::http::router(state), outbox)
}

struct Resp {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}
impl Resp {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

static IP: AtomicU32 = AtomicU32::new(1);

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> Resp {
    let n = IP.fetch_add(1, Ordering::Relaxed);
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(
            "x-forwarded-for",
            format!("10.{}.{}.{}", (n >> 16) & 255, (n >> 8) & 255, n & 255),
        )
        .header(header::ORIGIN, "http://localhost:3000");
    if body.is_some() {
        b = b.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    let req = b
        .body(
            body.map(|v| Body::from(v.to_string()))
                .unwrap_or_else(Body::empty),
        )
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Resp {
        status,
        headers,
        body,
    }
}

async fn admin_login(app: &Router, pool: &PgPool, email: &str, role: &str) -> String {
    lakeviewstay_api::auth::upsert_admin(pool, email, "a-long-test-password", None)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET role = $2 WHERE email = $1")
        .bind(email)
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
    let r = call(
        app,
        Method::POST,
        "/api/auth/login",
        Some(json!({"email": email, "password": "a-long-test-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    r.headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

async fn set_wallets(pool: &PgPool) {
    sqlx::query(
        "UPDATE site_settings SET bkash_number = '+8801711000000', nagad_number = '' WHERE id = 1",
    )
    .execute(pool)
    .await
    .unwrap();
}

async fn request(pool: &PgPool, p: Uuid, ci: &str, co: &str, email: &str) -> Uuid {
    let mut s = stay(p, ci, co);
    s.guest_email = email.into();
    create_booking(pool, &s, Source::Website, false, now())
        .await
        .unwrap()
        .id
}

/// Waits for the newest email to `to` whose subject contains `subject`; returns the `t=` secret.
async fn pay_token(outbox: &Outbox, to: &str, subject: &str, skip: usize) -> String {
    for _ in 0..100 {
        let found: Vec<String> = outbox
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.to == to && m.subject.contains(subject))
            .map(|m| m.text.clone())
            .collect();
        if let Some(text) = found.get(skip) {
            let i = text.find("?t=").expect("pay link") + 3;
            return text[i..].split_whitespace().next().unwrap().to_string();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no '{subject}' email to {to}");
}

/// The payment page's API call: the secret travels in a header, never the URL.
async fn view_pay(app: &Router, reference: &str, token: Option<&str>) -> Resp {
    let mut b = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/pay/{reference}"))
        .header("x-forwarded-for", "10.200.0.1");
    if let Some(t) = token {
        b = b.header("x-pay-token", t);
    }
    let res = app
        .clone()
        .oneshot(b.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Resp {
        status,
        headers,
        body,
    }
}

/// A date `n` days from today (Dhaka), for endpoints that check the real booking window.
fn day(n: i64) -> String {
    let today =
        lakeviewstay_api::dates::today_in(lakeviewstay_api::dates::DEFAULT_TZ, chrono::Utc::now());
    lakeviewstay_api::dates::add_days(today, n).to_string()
}

async fn reference(pool: &PgPool, id: Uuid) -> String {
    sqlx::query_scalar("SELECT reference FROM bookings WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn post(app: &Router, cookie: &str, id: Uuid, action: &str) -> Resp {
    call(
        app,
        Method::POST,
        &format!("/api/admin/bookings/{id}/{action}"),
        Some(json!({})),
        Some(cookie),
    )
    .await
}

#[sqlx::test]
async fn full_flow_with_deposit_balance_and_idempotent_actions(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    let p = make_property(&pool, PropOpts::default()).await;
    // 7 nights at 5000 + 1000 cleaning = 36000; deposit 20% = 7200
    let id = request(&pool, p, "2031-03-01", "2031-03-08", "guest@example.com").await;
    let r#ref = reference(&pool, id).await;

    // no wallet numbers yet: approval refuses, so the guest never gets a link with nowhere to pay
    let r = post(&app, &host, id, "approve").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json()["code"], "PAYMENT_NUMBERS_MISSING");
    set_wallets(&pool).await;

    // verifying before approval is refused
    assert_eq!(
        post(&app, &host, id, "verify-payment").await.json()["code"],
        "ALREADY_HANDLED"
    );

    let r = post(&app, &host, id, "approve").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["status"], "AWAITING_PAYMENT");
    assert_eq!(r.json()["depositAmount"], 7200);
    assert_eq!(r.json()["balanceAmount"], 28800);
    // a second approve (double click / second device) changes nothing
    let r = post(&app, &host, id, "approve").await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.json()["code"], "ALREADY_HANDLED");
    assert_eq!(r.json()["data"]["status"], "AWAITING_PAYMENT");
    assert_eq!(
        post(&app, &host, id, "reject").await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        post(&app, &host, id, "verify-payment").await.status,
        StatusCode::CONFLICT
    );

    // the payment page needs the emailed secret
    let token = pay_token(&outbox, "guest@example.com", "Payment needed", 0).await;
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("/api/pay/{}", r#ref),
            None,
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        view_pay(&app, &r#ref, Some("wrong")).await.status,
        StatusCode::NOT_FOUND
    );
    let r = view_pay(&app, &r#ref, Some(&token)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["depositAmount"], 7200);
    assert_eq!(r.json()["bkashNumber"], "+8801711000000");

    // bad input is per-field; a client-sent amount is ignored
    let r = call(
        &app,
        Method::POST,
        &format!("/api/pay/{}", r#ref),
        Some(json!({"t": token, "method": "PAYPAL", "senderNumber": "12", "trxId": "x!"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let e = &r.json()["errors"];
    assert!(
        e["method"].is_string() && e["senderNumber"].is_string() && e["trxId"].is_string(),
        "{e}"
    );
    let r = call(&app, Method::POST, &format!("/api/pay/{}", r#ref),
        Some(json!({"t": token, "method": "bkash", "senderNumber": "01811 222333", "trxId": "9ab3 cd45ef", "amount": 1})), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["status"], "PAYMENT_SUBMITTED");
    assert_eq!(r.json()["submittedTrxId"], "9AB3CD45EF");
    let (amount, review): (i64, String) =
        sqlx::query_as("SELECT amount, review FROM payments WHERE booking_id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((amount, review.as_str()), (7200, "SUBMITTED"));
    // submitting twice is refused
    let r = call(&app, Method::POST, &format!("/api/pay/{}", r#ref),
        Some(json!({"t": token, "method": "BKASH", "senderNumber": "01811222333", "trxId": "OTHER12345"})), None).await;
    assert_eq!(r.json()["code"], "ALREADY_HANDLED");

    // an unverified payment does not count as paid
    let d = call(
        &app,
        Method::GET,
        &format!("/api/admin/bookings/{id}"),
        None,
        Some(&host),
    )
    .await
    .json();
    assert_eq!(d["amountPaid"], 0);
    assert_eq!(d["booking"]["paymentStatus"], "UNPAID");
    let q = call(
        &app,
        Method::GET,
        "/api/admin/payments-to-verify",
        None,
        Some(&host),
    )
    .await
    .json();
    assert_eq!(q[0]["payment"]["trxId"], "9AB3CD45EF");
    assert_eq!(
        call(&app, Method::GET, "/api/admin/counts", None, Some(&host))
            .await
            .json()["paymentsToVerify"],
        1
    );

    // host can't find it: back to awaiting payment with a fresh link; the old link stops working
    let r = post(&app, &host, id, "reject-payment").await;
    assert_eq!(r.json()["status"], "AWAITING_PAYMENT", "{}", r.text());
    let token2 = pay_token(&outbox, "guest@example.com", "Payment not verified", 0).await;
    assert_ne!(token, token2);
    assert_eq!(
        view_pay(&app, &r#ref, Some(&token)).await.status,
        StatusCode::NOT_FOUND
    );
    // the rejected TrxID can't be reused
    let r = call(&app, Method::POST, &format!("/api/pay/{}", r#ref),
        Some(json!({"t": token2, "method": "BKASH", "senderNumber": "01811222333", "trxId": "9AB3CD45EF"})), None).await;
    assert_eq!(r.json()["code"], "DUPLICATE_TRX_ID");
    let r = call(&app, Method::POST, &format!("/api/pay/{}", r#ref),
        Some(json!({"t": token2, "method": "NAGAD", "senderNumber": "01811222333", "trxId": "NEWTRX7788"})), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());

    let r = post(&app, &host, id, "verify-payment").await;
    assert_eq!(r.json()["status"], "CONFIRMED", "{}", r.text());
    assert_eq!(
        post(&app, &host, id, "verify-payment").await.json()["code"],
        "ALREADY_HANDLED"
    );
    let d = call(
        &app,
        Method::GET,
        &format!("/api/admin/bookings/{id}"),
        None,
        Some(&host),
    )
    .await
    .json();
    assert_eq!(d["amountPaid"], 7200);
    assert_eq!(d["booking"]["paymentStatus"], "PARTIALLY_PAID");

    // balance at check-in: the server works out the amount
    let r = call(
        &app,
        Method::POST,
        &format!("/api/admin/bookings/{id}/balance-received"),
        Some(json!({"method": "CASH", "amount": 5})),
        Some(&host),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let d = call(
        &app,
        Method::GET,
        &format!("/api/admin/bookings/{id}"),
        None,
        Some(&host),
    )
    .await
    .json();
    assert_eq!(d["amountPaid"], 36000);
    assert_eq!(d["booking"]["paymentStatus"], "PAID");
    assert_eq!(
        post(&app, &host, id, "balance-received").await.status,
        StatusCode::CONFLICT
    );

    // every step is in the booking's history
    let actions: Vec<String> = d["auditLog"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap().to_string())
        .collect();
    for a in [
        "booking.approved",
        "payment.submitted",
        "payment.rejected",
        "payment.verified",
        "payment.balance_received",
    ] {
        assert!(
            actions.contains(&a.to_string()),
            "{a} missing from {actions:?}"
        );
    }
}

#[sqlx::test]
async fn short_stays_pay_in_full_and_rejection_emails_the_guest(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    set_wallets(&pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let a = request(&pool, p, "2031-04-01", "2031-04-03", "a@example.com").await;
    let r = post(&app, &host, a, "approve").await.json();
    assert_eq!(
        (r["depositAmount"].as_i64(), r["balanceAmount"].as_i64()),
        (Some(11000), Some(0))
    );

    let b = request(&pool, p, "2031-05-01", "2031-05-03", "b@example.com").await;
    let r = call(
        &app,
        Method::POST,
        &format!("/api/admin/bookings/{b}/reject"),
        Some(json!({"reason": "Maintenance"})),
        Some(&host),
    )
    .await;
    assert_eq!(r.json()["status"], "REJECTED");
    assert_eq!(
        post(&app, &host, b, "approve").await.json()["code"],
        "ALREADY_HANDLED"
    );
    for _ in 0..100 {
        if outbox.lock().unwrap().iter().any(|m| {
            m.to == "b@example.com"
                && m.subject.contains("not accepted")
                && m.text.contains("Maintenance")
        }) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no rejection email");
}

#[sqlx::test]
async fn approving_holds_the_dates_so_an_overlapping_request_cannot_be_approved(pool: PgPool) {
    let (app, _o) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    set_wallets(&pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let first = request(&pool, p, "2031-06-01", "2031-06-04", "a@example.com").await;
    let second = request(&pool, p, "2031-06-03", "2031-06-06", "b@example.com").await;
    // inbox shows both as free while nothing is held
    let inbox = call(&app, Method::GET, "/api/admin/inbox", None, Some(&host))
        .await
        .json();
    assert_eq!(inbox["pending"].as_array().unwrap().len(), 2);
    assert!(
        inbox["pending"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["availability"] == "free")
    );

    assert_eq!(
        post(&app, &host, first, "approve").await.status,
        StatusCode::OK
    );
    let inbox = call(&app, Method::GET, "/api/admin/inbox", None, Some(&host))
        .await
        .json();
    assert_eq!(inbox["pending"][0]["availability"], "clash");
    assert_eq!(inbox["awaitingPayment"].as_array().unwrap().len(), 1);
    let r = post(&app, &host, second, "approve").await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.json()["code"], "DATES_UNAVAILABLE");
}

#[sqlx::test]
async fn an_airbnb_booking_blocks_approval(pool: PgPool) {
    let (app, _o) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    set_wallets(&pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let id = request(&pool, p, "2031-07-01", "2031-07-04", "a@example.com").await;
    add_external_event(&pool, p, "2031-07-03", "2031-07-05").await;
    let r = post(&app, &host, id, "approve").await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.json()["code"], "DATES_UNAVAILABLE");
    let status: String = sqlx::query_scalar("SELECT status FROM bookings WHERE id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "PENDING_APPROVAL");
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_logs WHERE action = 'booking.approve_blocked_by_clash'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(logged, 1);
}

#[sqlx::test]
async fn an_unpaid_hold_expires_and_frees_the_dates(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    set_wallets(&pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let id = request(&pool, p, "2031-02-01", "2031-02-04", "a@example.com").await;
    assert_eq!(
        post(&app, &host, id, "approve").await.status,
        StatusCode::OK
    );
    let token = pay_token(&outbox, "a@example.com", "Payment needed", 0).await;
    let r#ref = reference(&pool, id).await;

    // while held, the dates are not bookable
    let mut s = stay(p, "2031-02-02", "2031-02-05");
    assert!(
        create_booking(&pool, &s, Source::Website, false, now())
            .await
            .is_err()
    );

    sqlx::query(
        "UPDATE bookings SET payment_expires_at = now() - interval '1 minute' WHERE id = $1",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    let r = call(&app, Method::POST, &format!("/api/pay/{}", r#ref),
        Some(json!({"t": token, "method": "BKASH", "senderNumber": "01811222333", "trxId": "LATE123456"})), None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.json()["code"], "PAYMENT_WINDOW_CLOSED");
    let paid: i64 = sqlx::query_scalar("SELECT count(*) FROM payments WHERE booking_id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(paid, 0);

    // a new request for those dates now goes through and releases the old hold
    s.guest_email = "b@example.com".into();
    create_booking(&pool, &s, Source::Website, false, now())
        .await
        .unwrap();
    let (status, due): (String, bool) =
        sqlx::query_as("SELECT status, expiry_notice_due FROM bookings WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((status.as_str(), due), ("CANCELLED", true));
}

#[sqlx::test]
async fn a_trx_id_can_only_be_used_once_across_bookings(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    set_wallets(&pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let a = request(&pool, p, "2031-01-01", "2031-01-03", "a@example.com").await;
    let b = request(&pool, p, "2031-01-10", "2031-01-12", "b@example.com").await;
    post(&app, &host, a, "approve").await;
    post(&app, &host, b, "approve").await;
    let ta = pay_token(&outbox, "a@example.com", "Payment needed", 0).await;
    let tb = pay_token(&outbox, "b@example.com", "Payment needed", 0).await;
    let body = |t: &str| {
        Some(
            json!({"t": t, "method": "BKASH", "senderNumber": "01811222333", "trxId": "SAME000001"}),
        )
    };
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("/api/pay/{}", reference(&pool, a).await),
            body(&ta),
            None
        )
        .await
        .status,
        StatusCode::OK
    );
    let r = call(
        &app,
        Method::POST,
        &format!("/api/pay/{}", reference(&pool, b).await),
        body(&tb),
        None,
    )
    .await;
    assert_eq!(r.json()["code"], "DUPLICATE_TRX_ID");
    // a's token does not open b's page
    assert_eq!(
        view_pay(&app, &reference(&pool, b).await, Some(&ta))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn only_signed_in_staff_can_act_and_only_hosts_change_payment_numbers(pool: PgPool) {
    let (app, _o) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    let staff = admin_login(&app, &pool, "cohost@example.com", "STAFF").await;
    set_wallets(&pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let id = request(&pool, p, "2031-01-21", "2031-01-23", "a@example.com").await;

    for uri in [
        "/api/admin/inbox",
        "/api/admin/counts",
        "/api/admin/payments-to-verify",
        "/api/admin/checkins",
    ] {
        assert_eq!(
            call(&app, Method::GET, uri, None, None).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
        assert_eq!(
            call(&app, Method::GET, uri, None, Some("lakeviewstay_guest=abc"))
                .await
                .status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
        assert_eq!(
            call(&app, Method::GET, uri, None, Some(&staff))
                .await
                .status,
            StatusCode::OK,
            "{uri}"
        );
    }
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("/api/admin/bookings/{id}/approve"),
            Some(json!({})),
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    // co-hosts handle bookings
    assert_eq!(
        post(&app, &staff, id, "approve").await.status,
        StatusCode::OK
    );

    let mut settings = call(&app, Method::GET, "/api/admin/settings", None, Some(&host))
        .await
        .json();
    settings["bkashNumber"] = json!("01999999999");
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/admin/settings",
            Some(settings.clone()),
            Some(&staff)
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let r = call(
        &app,
        Method::PUT,
        "/api/admin/settings",
        Some(settings.clone()),
        Some(&host),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["bkashNumber"], "01999999999");
    settings["nagadNumber"] = json!("not a number");
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/admin/settings",
            Some(settings),
            Some(&host)
        )
        .await
        .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[sqlx::test]
async fn held_dates_show_as_taken_to_guests_and_airbnb_until_the_hold_expires(pool: PgPool) {
    let (app, _o) = app(&pool);
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    set_wallets(&pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let (slug, ical): (String, String) =
        sqlx::query_as("SELECT slug, ical_export_token FROM properties WHERE id = $1")
            .bind(p)
            .fetch_one(&pool)
            .await
            .unwrap();
    let mut st = stay(p, &day(40), &day(43));
    st.guest_email = "a@example.com".into();
    let id = create_booking(&pool, &st, Source::Website, false, chrono::Utc::now())
        .await
        .unwrap()
        .id;
    let quote = format!(
        "/api/properties/{slug}/quote?checkIn={}&checkOut={}",
        day(41),
        day(42)
    );
    let export = format!("/api/ical/{ical}.ics");
    let first = day(40);
    let blocked = |r: Resp| r.text().contains(&first);
    let ics = first.replace('-', "");

    // a request alone holds nothing
    assert_eq!(
        call(&app, Method::GET, &quote, None, None).await.json()["available"],
        true
    );
    assert!(!blocked(
        call(
            &app,
            Method::GET,
            &format!("/api/properties/{slug}/availability"),
            None,
            None
        )
        .await
    ));
    assert!(
        !call(&app, Method::GET, &export, None, None)
            .await
            .text()
            .contains(&ics)
    );

    // approved and waiting for payment: taken for guests and in the Airbnb export
    assert_eq!(
        post(&app, &host, id, "approve").await.status,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, Method::GET, &quote, None, None).await.json()["available"],
        false
    );
    assert!(blocked(
        call(
            &app,
            Method::GET,
            &format!("/api/properties/{slug}/availability"),
            None,
            None
        )
        .await
    ));
    assert!(
        call(&app, Method::GET, &export, None, None)
            .await
            .text()
            .contains(&ics)
    );

    // window passed: free again everywhere, even before any cleanup job runs
    sqlx::query(
        "UPDATE bookings SET payment_expires_at = now() - interval '1 minute' WHERE id = $1",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        call(&app, Method::GET, &quote, None, None).await.json()["available"],
        true
    );
    assert!(!blocked(
        call(
            &app,
            Method::GET,
            &format!("/api/properties/{slug}/availability"),
            None,
            None
        )
        .await
    ));
    assert!(
        !call(&app, Method::GET, &export, None, None)
            .await
            .text()
            .contains(&ics)
    );
}

#[sqlx::test]
async fn quote_shows_the_deposit_split(pool: PgPool) {
    let (app, _o) = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    let slug: String = sqlx::query_scalar("SELECT slug FROM properties WHERE id = $1")
        .bind(p)
        .fetch_one(&pool)
        .await
        .unwrap();
    let q = call(
        &app,
        Method::GET,
        &format!(
            "/api/properties/{slug}/quote?checkIn={}&checkOut={}",
            day(30),
            day(37)
        ),
        None,
        None,
    )
    .await
    .json();
    assert_eq!(
        (q["depositAmount"].as_i64(), q["balanceAmount"].as_i64()),
        (Some(7200), Some(28800)),
        "{q}"
    );
    let q = call(
        &app,
        Method::GET,
        &format!(
            "/api/properties/{slug}/quote?checkIn={}&checkOut={}",
            day(30),
            day(32)
        ),
        None,
        None,
    )
    .await
    .json();
    assert_eq!(
        (q["depositAmount"].as_i64(), q["balanceAmount"].as_i64()),
        (Some(11000), Some(0))
    );
}

fn token_of(link: &Value) -> String {
    let l = link.as_str().expect("payLink");
    l[l.find("?t=").unwrap() + 3..].to_string()
}

async fn coupon(app: &Router, cookie: &str, body: Value) -> Resp {
    call(
        app,
        Method::POST,
        "/api/admin/coupons",
        Some(body),
        Some(cookie),
    )
    .await
}

async fn apply(app: &Router, r: &str, t: &str, code: Option<&str>) -> Resp {
    call(
        app,
        Method::POST,
        &format!("/api/pay/{r}/coupon"),
        Some(json!({"t": t, "code": code})),
        None,
    )
    .await
}

#[sqlx::test]
async fn a_coupon_lowers_what_the_guest_pays_and_is_locked_once_they_report_payment(pool: PgPool) {
    let (app, _) = app(&pool);
    set_wallets(&pool).await;
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    let staff = admin_login(&app, &pool, "staff@example.com", "STAFF").await;
    assert_eq!(
        coupon(
            &app,
            &staff,
            json!({"code": "SAVE10", "kind": "PERCENT", "value": 10})
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        coupon(
            &app,
            &host,
            json!({"code": "SAVE10", "kind": "PERCENT", "value": 120})
        )
        .await
        .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let c = coupon(
        &app,
        &host,
        json!({"code": "save10", "kind": "percent", "value": 10}),
    )
    .await;
    assert_eq!(c.status, StatusCode::OK, "{}", c.text());
    assert_eq!(c.json()["code"], "SAVE10");
    assert_eq!(
        coupon(
            &app,
            &host,
            json!({"code": "SAVE10", "kind": "AMOUNT", "value": 5})
        )
        .await
        .json()["code"],
        "CODE_TAKEN"
    );

    let p = make_property(&pool, PropOpts::default()).await;
    let id = request(&pool, p, "2030-08-01", "2030-08-04", "guest@example.com").await;
    let r = reference(&pool, id).await;
    // approving hands the host the guest's link, so it can go by WhatsApp too
    let a = post(&app, &host, id, "approve").await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text());
    assert_eq!(a.json()["status"], "AWAITING_PAYMENT");
    let t = token_of(&a.json()["payLink"]);
    let before = view_pay(&app, &r, Some(&t)).await.json();
    let total = before["totalAmount"].as_i64().unwrap();
    assert_eq!(before["originalAmount"].as_i64(), Some(total));

    let bad = apply(&app, &r, &t, Some("NOPE1")).await;
    assert_eq!(
        (bad.status, bad.json()["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("COUPON_INVALID"))
    );
    let ok = apply(&app, &r, &t, Some(" save 10 ")).await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text());
    let j = ok.json();
    let disc = total / 10;
    assert_eq!(
        (
            j["discountAmount"].as_i64(),
            j["totalAmount"].as_i64(),
            j["depositAmount"].as_i64()
        ),
        (Some(disc), Some(total - disc), Some(total - disc))
    );
    assert_eq!(j["originalAmount"].as_i64(), Some(total));
    assert_eq!(j["couponCode"], "SAVE10");
    // removing it restores the price; applying again works
    assert_eq!(
        apply(&app, &r, &t, None).await.json()["totalAmount"].as_i64(),
        Some(total)
    );
    apply(&app, &r, &t, Some("SAVE10")).await;

    let paid = call(
        &app,
        Method::POST,
        &format!("/api/pay/{r}"),
        Some(
            json!({"t": t, "method": "BKASH", "senderNumber": "01811222333", "trxId": "CPN12345"}),
        ),
        None,
    )
    .await;
    assert_eq!(paid.status, StatusCode::OK, "{}", paid.text());
    let amount: i64 = sqlx::query_scalar("SELECT amount FROM payments WHERE booking_id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(amount, total - disc);
    // reported: the price can no longer change
    assert_eq!(
        apply(&app, &r, &t, None).await.json()["code"],
        "ALREADY_HANDLED"
    );
    let list = call(&app, Method::GET, "/api/admin/coupons", None, Some(&staff))
        .await
        .json();
    assert_eq!(list[0]["uses"], 1);
    // verified: the booking is confirmed for the discounted amount, fully paid
    let v = post(&app, &host, id, "verify-payment").await.json();
    assert_eq!(
        (
            v["status"].as_str(),
            v["paymentStatus"].as_str(),
            v["couponCode"].as_str()
        ),
        (Some("CONFIRMED"), Some("PAID"), Some("SAVE10"))
    );
}

#[sqlx::test]
async fn coupon_limits_expiry_and_long_stay_deposits(pool: PgPool) {
    let (app, _) = app(&pool);
    set_wallets(&pool).await;
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    let past = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
    coupon(
        &app,
        &host,
        json!({"code": "OLD", "kind": "AMOUNT", "value": 100, "expiresAt": past}),
    )
    .await;
    let off = coupon(
        &app,
        &host,
        json!({"code": "PAUSED", "kind": "AMOUNT", "value": 100, "active": false}),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK);
    coupon(
        &app,
        &host,
        json!({"code": "ONCE", "kind": "AMOUNT", "value": 1000, "maxUses": 1}),
    )
    .await;
    coupon(
        &app,
        &host,
        json!({"code": "FREE", "kind": "PERCENT", "value": 100}),
    )
    .await;

    let p = make_property(&pool, PropOpts::default()).await;
    let a = request(&pool, p, "2030-08-01", "2030-08-03", "a@example.com").await;
    let b = request(&pool, p, "2030-09-01", "2030-09-09", "b@example.com").await; // 8 nights: 20% deposit
    let ta = token_of(&post(&app, &host, a, "approve").await.json()["payLink"]);
    let tb = token_of(&post(&app, &host, b, "approve").await.json()["payLink"]);
    let (ra, rb) = (reference(&pool, a).await, reference(&pool, b).await);

    assert!(
        apply(&app, &ra, &ta, Some("OLD")).await.json()["message"]
            .as_str()
            .unwrap()
            .contains("expired")
    );
    assert!(
        apply(&app, &ra, &ta, Some("PAUSED")).await.json()["message"]
            .as_str()
            .unwrap()
            .contains("not valid")
    );
    assert_eq!(
        apply(&app, &ra, &ta, Some("ONCE")).await.status,
        StatusCode::OK
    );
    assert!(
        apply(&app, &rb, &tb, Some("ONCE")).await.json()["message"]
            .as_str()
            .unwrap()
            .contains("used up")
    );
    // a released booking gives its use back
    sqlx::query("UPDATE bookings SET status = 'CANCELLED' WHERE id = $1")
        .bind(a)
        .execute(&pool)
        .await
        .unwrap();
    let j = apply(&app, &rb, &tb, Some("ONCE")).await.json();
    let total = j["totalAmount"].as_i64().unwrap();
    assert_eq!(j["discountAmount"], 1000);
    assert_eq!(j["depositAmount"].as_i64(), Some((total * 20 + 99) / 100));
    assert_eq!(
        j["depositAmount"].as_i64().unwrap() + j["balanceAmount"].as_i64().unwrap(),
        total
    );
    // switching codes recalculates from the original price; 100% still leaves ৳1 to pay
    let j = apply(&app, &rb, &tb, Some("FREE")).await.json();
    assert_eq!(
        (j["totalAmount"].as_i64(), j["discountAmount"].as_i64()),
        (Some(1), Some(total + 1000 - 1))
    );
}

#[sqlx::test]
async fn hosts_can_issue_a_new_payment_link_and_upload_a_bkash_qr(pool: PgPool) {
    let (app, _) = app(&pool);
    set_wallets(&pool).await;
    let host = admin_login(&app, &pool, "host@example.com", "ADMIN").await;
    let staff = admin_login(&app, &pool, "staff@example.com", "STAFF").await;
    let p = make_property(&pool, PropOpts::default()).await;
    let id = request(&pool, p, "2030-08-01", "2030-08-03", "g@example.com").await;
    let r = reference(&pool, id).await;
    assert_eq!(
        post(&app, &staff, id, "pay-link").await.json()["code"],
        "ALREADY_HANDLED"
    );
    let old = token_of(&post(&app, &host, id, "approve").await.json()["payLink"]);
    let new = token_of(&post(&app, &staff, id, "pay-link").await.json()["payLink"]);
    assert_eq!(
        view_pay(&app, &r, Some(&old)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(view_pay(&app, &r, Some(&new)).await.status, StatusCode::OK);

    use base64::Engine;
    let jpeg = format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD
            .encode([0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F'])
    );
    let put = |c: String, img: Value| {
        let app = app.clone();
        async move {
            call(
                &app,
                Method::PUT,
                "/api/admin/settings/bkash-qr",
                Some(json!({"image": img})),
                Some(&c),
            )
            .await
        }
    };
    assert_eq!(
        put(staff.clone(), json!(jpeg)).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        put(host.clone(), json!("data:image/png;base64,aGVsbG8="))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let s = put(host.clone(), json!(jpeg)).await;
    assert_eq!(s.status, StatusCode::OK, "{}", s.text());
    assert_eq!(s.json()["bkashQr"], json!(jpeg));
    assert_eq!(
        view_pay(&app, &r, Some(&new)).await.json()["bkashQr"],
        json!(jpeg)
    );
    assert!(put(host.clone(), Value::Null).await.json()["bkashQr"].is_null());
}
