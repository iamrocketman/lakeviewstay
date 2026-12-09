//! Guest accounts end to end: sign-up, verification, sign-in, reset, own bookings, cancel,
//! and the isolation rules (other people's bookings, admin routes, unverified addresses).

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::*;
use futures_util::future::BoxFuture;
use http_body_util::BodyExt;
use lakeviewstay_api::calendar::fetch::{FeedFetchError, FeedSource};
use lakeviewstay_api::config::Config;
use lakeviewstay_api::notify::{Mailer, SentEmail};
use lakeviewstay_api::state::AppState;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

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
    fn cookie(&self) -> String {
        let set = self
            .headers
            .get(header::SET_COOKIE)
            .expect("Set-Cookie")
            .to_str()
            .unwrap();
        assert!(
            set.contains("HttpOnly") && set.contains("SameSite=Lax"),
            "{set}"
        );
        set.split(';').next().unwrap().to_string()
    }
}

const ORIGIN: &str = "http://localhost:3000";

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> Resp {
    call_from(app, method, uri, body, cookie, Some(ORIGIN)).await
}

async fn call_from(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
    origin: Option<&str>,
) -> Resp {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-forwarded-for", "198.51.100.9");
    if body.is_some() {
        b = b.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    if let Some(o) = origin {
        b = b.header(header::ORIGIN, o);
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

/// Wait for the (spawned) email to `to` whose subject contains `subject`.
async fn wait_for_email(outbox: &Outbox, to: &str, subject: &str) -> SentEmail {
    for _ in 0..100 {
        let found = outbox
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.to == to && m.subject.contains(subject))
            .cloned();
        if let Some(m) = found {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no email to {to} containing {subject:?}");
}

/// The token from the `token=` link in that email.
async fn token_from_email(outbox: &Outbox, to: &str, subject: &str) -> String {
    let m = wait_for_email(outbox, to, subject).await;
    let i = m.text.find("token=").expect("link with token") + 6;
    m.text[i..].split_whitespace().next().unwrap().to_string()
}

async fn signup_and_verify(app: &Router, outbox: &Outbox, email: &str) -> String {
    let r = call(
        app,
        Method::POST,
        "/api/account/signup",
        Some(json!({"name": "Guest Person", "email": email, "password": "a-good-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.text());
    let token = token_from_email(outbox, &email.to_lowercase(), "Confirm").await;
    let r = call(
        app,
        Method::POST,
        "/api/account/verify",
        Some(json!({ "token": token, "password": "a-good-password" })),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    r.cookie()
}

async fn insert_booking(
    pool: &PgPool,
    p: uuid::Uuid,
    reference: &str,
    email: &str,
    status: &str,
    ci: &str,
    co: &str,
) {
    sqlx::query(
        "INSERT INTO bookings (reference, property_id, check_in, check_out, nights, guests, guest_name, guest_email, guest_phone,
                               nightly_rate, subtotal, cleaning_fee, total_amount, deposit_amount, status, confirmed_at)
         VALUES ($1,$2,$3::date,$4::date,$4::date - $3::date,2,'Seeded','' || $5,'+8801700000000',5000,5000,1000,6000,6000,$6,
                 CASE WHEN $6 = 'CONFIRMED' THEN now() END)",
    )
    .bind(reference)
    .bind(p)
    .bind(ci)
    .bind(co)
    .bind(email)
    .bind(status)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn signup_verify_login_and_logout(pool: PgPool) {
    let (app, outbox) = app(&pool);

    // validation
    let r = call(
        &app,
        Method::POST,
        "/api/account/signup",
        Some(json!({"name": "A", "email": "nope", "password": "short"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errs = &r.json()["errors"];
    assert!(
        errs["name"].is_string() && errs["email"].is_string() && errs["password"].is_string(),
        "{errs}"
    );

    let r = call(&app, Method::POST, "/api/account/signup", Some(json!({"name": "Rahim Uddin", "email": "Rahim@Example.com", "phone": "+880 1712-345678", "password": "a-good-password"})), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);

    // cannot sign in before confirming the email
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "rahim@example.com", "password": "a-good-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json()["code"], "EMAIL_NOT_VERIFIED");
    // wrong password says nothing about verification
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "rahim@example.com", "password": "wrong-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // resend replaces the link: the first one stops working
    let first = token_from_email(&outbox, "rahim@example.com", "Confirm").await;
    outbox.lock().unwrap().clear();
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/resend",
            Some(json!({"email": "rahim@example.com"})),
            None
        )
        .await
        .status,
        StatusCode::ACCEPTED
    );
    let second = token_from_email(&outbox, "rahim@example.com", "Confirm").await;
    assert_ne!(first, second);
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/verify",
            Some(json!({"token": first, "password": "a-good-password"})),
            None
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );

    // the link alone isn't enough: the password must match, and a wrong one doesn't use it up
    let r = call(
        &app,
        Method::POST,
        "/api/account/verify",
        Some(json!({"token": second, "password": "not-the-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert!(r.headers.get(header::SET_COOKIE).is_none());
    let r = call(
        &app,
        Method::POST,
        "/api/account/verify",
        Some(json!({"token": second, "password": "a-good-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["email"], "rahim@example.com");
    assert_eq!(r.json()["phone"], "+8801712345678");
    // single use
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/verify",
            Some(json!({"token": second, "password": "a-good-password"})),
            None
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );

    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "RAHIM@example.com", "password": "a-good-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let cookie = r.cookie();
    assert!(cookie.starts_with("lakeviewstay_guest="));
    let me = call(&app, Method::GET, "/api/account/me", None, Some(&cookie)).await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.headers.get(header::CACHE_CONTROL).unwrap(), "no-store");

    let r = call(
        &app,
        Method::PATCH,
        "/api/account/me",
        Some(json!({"name": "Rahim U.", "phone": ""})),
        Some(&cookie),
    )
    .await;
    assert_eq!(r.json()["name"], "Rahim U.");

    // signing up again with a verified address sends a reminder, not a new account
    outbox.lock().unwrap().clear();
    assert_eq!(
        call(&app, Method::POST, "/api/account/signup", Some(json!({"name": "Someone", "email": "rahim@example.com", "password": "another-password"})), None).await.status,
        StatusCode::ACCEPTED
    );
    let reminder = wait_for_email(&outbox, "rahim@example.com", "Your Lakeview Stay account").await;
    assert!(!reminder.text.contains("token="));
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "rahim@example.com", "password": "a-good-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "old password still works");

    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/logout",
            None,
            Some(&cookie)
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::GET, "/api/account/me", None, Some(&cookie))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test]
async fn guest_session_is_not_an_admin_session_and_cross_site_is_blocked(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let cookie = signup_and_verify(&app, &outbox, "guest@example.com").await;
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/admin/dashboard",
            None,
            Some(&cookie)
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    // even if the guest token is presented under the admin cookie name
    let as_admin = cookie.replace("lakeviewstay_guest=", "lakeviewstay_session=");
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/admin/dashboard",
            None,
            Some(&as_admin)
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    let r = call_from(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "guest@example.com", "password": "a-good-password"})),
        None,
        Some("https://evil.example"),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn unverified_signup_with_someone_elses_email_sees_nothing(pool: PgPool) {
    let (app, _outbox) = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    insert_booking(
        &pool,
        p,
        "LS-VICTIM01",
        "victim@example.com",
        "CONFIRMED",
        "2031-03-01",
        "2031-03-04",
    )
    .await;
    // attacker registers the victim's address but can't open the victim's inbox
    let r = call(&app, Method::POST, "/api/account/signup", Some(json!({"name": "Attacker", "email": "victim@example.com", "password": "attacker-password"})), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "victim@example.com", "password": "attacker-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(r.headers.get(header::SET_COOKIE).is_none());
    assert_eq!(
        call(&app, Method::GET, "/api/account/bookings", None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

/// An attacker registers the victim's email with the attacker's password. The victim gets the
/// confirmation email and clicks it: that must not hand the account (and the victim's
/// bookings) to the attacker's password.
#[sqlx::test]
async fn pre_registered_email_cannot_be_taken_over_when_the_owner_clicks_the_link(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    insert_booking(
        &pool,
        p,
        "LS-VICTIM02",
        "victim@example.com",
        "CONFIRMED",
        "2031-03-01",
        "2031-03-04",
    )
    .await;
    let r = call(&app, Method::POST, "/api/account/signup", Some(json!({"name": "Attacker", "email": "victim@example.com", "password": "attacker-password"})), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);

    // the victim opens the link from their inbox but doesn't know the attacker's password
    let token = token_from_email(&outbox, "victim@example.com", "Confirm").await;
    for pw in ["victim-guesses-this", ""] {
        let r = call(
            &app,
            Method::POST,
            "/api/account/verify",
            Some(json!({"token": token, "password": pw})),
            None,
        )
        .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    let verified: bool = sqlx::query_scalar(
        "SELECT email_verified_at IS NOT NULL FROM guests WHERE email = 'victim@example.com'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!verified);
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "victim@example.com", "password": "attacker-password"})),
        None,
    )
    .await;
    assert_eq!(
        r.status,
        StatusCode::FORBIDDEN,
        "still unverified, so the attacker can't sign in"
    );

    // the victim takes the address back with "forgot password"
    call(
        &app,
        Method::POST,
        "/api/account/forgot",
        Some(json!({"email": "victim@example.com"})),
        None,
    )
    .await;
    let reset = token_from_email(&outbox, "victim@example.com", "Reset").await;
    let r = call(
        &app,
        Method::POST,
        "/api/account/reset",
        Some(json!({"token": reset, "password": "the-victims-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let victim = r.cookie();
    let list = call(
        &app,
        Method::GET,
        "/api/account/bookings",
        None,
        Some(&victim),
    )
    .await
    .json();
    assert_eq!(list[0]["reference"], "LS-VICTIM02");
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "victim@example.com", "password": "attacker-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // and the old confirmation link is useless to anyone now
    let r = call(
        &app,
        Method::POST,
        "/api/account/verify",
        Some(json!({"token": token, "password": "attacker-password"})),
        None,
    )
    .await;
    assert_ne!(r.status, StatusCode::OK);
}

#[sqlx::test]
async fn own_bookings_details_and_cancel_rules(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    sqlx::query("UPDATE properties SET address_line = 'House 1, Road 1A', approx_location = 'Sector 10, Uttara', latitude = 23.8, longitude = 90.3, house_rules = '{No smoking}' WHERE id = $1")
        .bind(p)
        .execute(&pool)
        .await
        .unwrap();
    insert_booking(
        &pool,
        p,
        "LS-AAAAPEND",
        "anna@example.com",
        "PENDING_APPROVAL",
        "2031-05-01",
        "2031-05-03",
    )
    .await;
    insert_booking(
        &pool,
        p,
        "LS-AAAACONF",
        "anna@example.com",
        "CONFIRMED",
        "2031-06-01",
        "2031-06-03",
    )
    .await;
    insert_booking(
        &pool,
        p,
        "LS-BBBBPEND",
        "bob@example.com",
        "PENDING_APPROVAL",
        "2031-07-01",
        "2031-07-03",
    )
    .await;

    // Anna's earlier bookings (made while signed out) appear once she verifies the address.
    let anna = signup_and_verify(&app, &outbox, "anna@example.com").await;
    let bob = signup_and_verify(&app, &outbox, "bob@example.com").await;
    let list = call(
        &app,
        Method::GET,
        "/api/account/bookings",
        None,
        Some(&anna),
    )
    .await
    .json();
    let refs: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["reference"].as_str().unwrap())
        .collect();
    assert_eq!(refs, vec!["LS-AAAAPEND", "LS-AAAACONF"]);

    // exact address only once confirmed; never internal notes
    let pend = call(
        &app,
        Method::GET,
        "/api/account/bookings/ls-aaaapend",
        None,
        Some(&anna),
    )
    .await
    .json();
    assert_eq!(pend["location"], "Sector 10, Uttara");
    assert!(pend["address"].is_null() && pend["latitude"].is_null());
    assert_eq!(pend["addressAfterConfirmation"], true);
    assert_eq!(pend["houseRules"], json!(["No smoking"]));
    assert!(pend.get("internalNotes").is_none());
    let conf = call(
        &app,
        Method::GET,
        "/api/account/bookings/LS-AAAACONF",
        None,
        Some(&anna),
    )
    .await
    .json();
    assert_eq!(conf["address"], "House 1, Road 1A");
    assert_eq!(conf["latitude"], 23.8);

    // Bob can't see or cancel Anna's bookings, and vice versa
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/account/bookings/LS-AAAAPEND",
            None,
            Some(&bob)
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/bookings/LS-AAAAPEND/cancel",
            None,
            Some(&bob)
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/bookings/LS-BBBBPEND/cancel",
            None,
            Some(&anna)
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    let status: String =
        sqlx::query_scalar("SELECT status FROM bookings WHERE reference = 'LS-AAAAPEND'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "PENDING_APPROVAL");

    // once approved, the owner can open the payment page from their account (no link secret);
    // another signed-in guest cannot
    sqlx::query("UPDATE bookings SET status = 'AWAITING_PAYMENT', payment_expires_at = now() + interval '6 hours' WHERE reference = 'LS-AAAAPEND'")
        .execute(&pool)
        .await
        .unwrap();
    let r = call(&app, Method::GET, "/api/pay/LS-AAAAPEND", None, Some(&anna)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["status"], "AWAITING_PAYMENT");
    assert_eq!(
        call(&app, Method::GET, "/api/pay/LS-AAAAPEND", None, Some(&bob))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, Method::GET, "/api/pay/LS-AAAAPEND", None, None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // confirmed bookings can't be cancelled online; pending ones can, once
    let r = call(
        &app,
        Method::POST,
        "/api/account/bookings/LS-AAAACONF/cancel",
        None,
        Some(&anna),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.json()["code"], "NOT_CANCELLABLE");
    let r = call(
        &app,
        Method::POST,
        "/api/account/bookings/LS-AAAAPEND/cancel",
        None,
        Some(&anna),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["status"], "CANCELLED");
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/bookings/LS-AAAAPEND/cancel",
            None,
            Some(&anna)
        )
        .await
        .status,
        StatusCode::CONFLICT
    );
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_logs WHERE action = 'booking.cancelled_by_guest'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(logged, 1);
}

#[sqlx::test]
async fn signed_in_booking_request_is_linked_to_the_account(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    let cookie = signup_and_verify(&app, &outbox, "linked@example.com").await;
    let today =
        lakeviewstay_api::dates::today_in(lakeviewstay_api::dates::DEFAULT_TZ, chrono::Utc::now());
    let ci = lakeviewstay_api::dates::add_days(today, 20).to_string();
    let co = lakeviewstay_api::dates::add_days(today, 22).to_string();
    let body = with_guest_details(
        json!({"propertyId": p, "checkIn": ci, "checkOut": co, "guests": 2, "guestName": "Linked Guest",
                      "guestEmail": "typo@exmaple.com", "guestPhone": "+8801712345678"}),
    );
    let r = call(
        &app,
        Method::POST,
        "/api/bookings",
        Some(body),
        Some(&cookie),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let reference = r.json()["reference"].as_str().unwrap().to_string();
    // stored under the account's verified email and id, so it's in the account
    let (email, linked): (String, bool) = sqlx::query_as(
        "SELECT guest_email, guest_id IS NOT NULL FROM bookings WHERE reference = $1",
    )
    .bind(&reference)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((email.as_str(), linked), ("linked@example.com", true));
    let list = call(
        &app,
        Method::GET,
        "/api/account/bookings",
        None,
        Some(&cookie),
    )
    .await
    .json();
    assert_eq!(list[0]["reference"], reference.as_str());
    // ID photo and emergency details stay admin-only, even for the guest's own account
    let det = call(
        &app,
        Method::GET,
        &format!("/api/account/bookings/{reference}"),
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(det.status, StatusCode::OK);
    assert!(!det.text().contains("Karim") && !det.text().contains("base64"));
}

#[sqlx::test]
async fn password_reset_signs_out_everywhere(pool: PgPool) {
    let (app, outbox) = app(&pool);
    let old = signup_and_verify(&app, &outbox, "reset@example.com").await;

    // unknown addresses get the same answer
    let unknown = call(
        &app,
        Method::POST,
        "/api/account/forgot",
        Some(json!({"email": "nobody@example.com"})),
        None,
    )
    .await;
    let known = call(
        &app,
        Method::POST,
        "/api/account/forgot",
        Some(json!({"email": "reset@example.com"})),
        None,
    )
    .await;
    assert_eq!(
        (unknown.status, unknown.json()),
        (known.status, known.json())
    );

    let token = token_from_email(&outbox, "reset@example.com", "Reset").await;
    let r = call(
        &app,
        Method::POST,
        "/api/account/reset",
        Some(json!({"token": token, "password": "short"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(
        &app,
        Method::POST,
        "/api/account/reset",
        Some(json!({"token": token, "password": "a-brand-new-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let fresh = r.cookie();

    assert_eq!(
        call(&app, Method::GET, "/api/account/me", None, Some(&old))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, Method::GET, "/api/account/me", None, Some(&fresh))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/account/reset",
            Some(json!({"token": token, "password": "another-new-password"})),
            None
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "reset@example.com", "password": "a-good-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = call(
        &app,
        Method::POST,
        "/api/account/login",
        Some(json!({"email": "reset@example.com", "password": "a-brand-new-password"})),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
}
