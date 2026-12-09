//! End-to-end HTTP tests against the real router and a real database.

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::*;
use futures_util::future::BoxFuture;
use http_body_util::BodyExt;
use lakeviewstay_api::calendar::fetch::{FeedFetchError, FeedSource};
use lakeviewstay_api::config::Config;
use lakeviewstay_api::notify::Mailer;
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

fn app(pool: &PgPool) -> Router {
    let state = AppState {
        pool: pool.clone(),
        config: Arc::new(Config {
            client_ip_header: Some("x-forwarded-for".into()),
            ..Config::for_tests("unused")
        }),
        feeds: Arc::new(NoFeeds),
        mailer: Arc::new(Mailer::disabled()),
    };
    lakeviewstay_api::http::router(state)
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
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
    origin: Option<&str>,
) -> Resp {
    let mut b = Request::builder().method(method).uri(uri);
    if body.is_some() {
        b = b.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    if let Some(o) = origin {
        b = b.header(header::ORIGIN, o);
    }
    b = b.header("x-forwarded-for", "198.51.100.7");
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

const ORIGIN: Option<&str> = Some("http://localhost:3000");

async fn login(app: &Router, pool: &PgPool) -> String {
    lakeviewstay_api::auth::upsert_admin(pool, "owner@example.com", "a-long-test-password", None)
        .await
        .unwrap();
    let r = call(
        app,
        Method::POST,
        "/api/auth/login",
        Some(json!({"email": "Owner@Example.com", "password": "a-long-test-password"})),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(
        r.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let set = r
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax"));
    set.split(';').next().unwrap().to_string()
}

#[sqlx::test]
async fn health_and_openapi(pool: PgPool) {
    let app = app(&pool);
    let r = call(&app, Method::GET, "/healthz", None, None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["database"], true);
    // the spec lists admin routes: only for signed-in admins
    assert_eq!(
        call(&app, Method::GET, "/api/openapi.json", None, None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let cookie = login(&app, &pool).await;
    let r = call(
        &app,
        Method::GET,
        "/api/openapi.json",
        None,
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.json()["paths"]["/api/bookings"]["post"].is_object());
}

#[sqlx::test]
async fn admin_routes_require_session_and_reject_bad_credentials(pool: PgPool) {
    let app = app(&pool);
    for uri in [
        "/api/admin/dashboard",
        "/api/admin/bookings",
        "/api/auth/me",
    ] {
        assert_eq!(
            call(&app, Method::GET, uri, None, None, None).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
    }
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/admin/dashboard",
            None,
            Some("lakeviewstay_session=forged"),
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    lakeviewstay_api::auth::upsert_admin(&pool, "owner@example.com", "a-long-test-password", None)
        .await
        .unwrap();
    let r = call(
        &app,
        Method::POST,
        "/api/auth/login",
        Some(json!({"email": "owner@example.com", "password": "wrong-password"})),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json()["code"], "INVALID_CREDENTIALS");

    let cookie = login(&app, &pool).await;
    let r = call(
        &app,
        Method::GET,
        "/api/admin/dashboard",
        None,
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers.get(header::CACHE_CONTROL).unwrap(), "no-store");

    // logout revokes the session server-side
    call(
        &app,
        Method::POST,
        "/api/auth/logout",
        Some(json!({})),
        Some(&cookie),
        ORIGIN,
    )
    .await;
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/admin/dashboard",
            None,
            Some(&cookie),
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test]
async fn csrf_blocks_cross_site_writes(pool: PgPool) {
    let app = app(&pool);
    let cookie = login(&app, &pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let body = json!({"propertyId": p, "startDate": "2030-05-01", "endDate": "2030-05-03"});
    let r = call(
        &app,
        Method::POST,
        "/api/admin/blocks",
        Some(body.clone()),
        Some(&cookie),
        Some("https://evil.example"),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(
        &app,
        Method::POST,
        "/api/admin/blocks",
        Some(body),
        Some(&cookie),
        ORIGIN,
    )
    .await;
    assert_eq!(
        r.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
}

#[sqlx::test]
async fn guest_booking_flow_over_http(pool: PgPool) {
    let app = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    let today =
        lakeviewstay_api::dates::today_in(lakeviewstay_api::dates::DEFAULT_TZ, chrono::Utc::now());
    let ci = lakeviewstay_api::dates::add_days(today, 30).to_string();
    let co = lakeviewstay_api::dates::add_days(today, 33).to_string();
    let req = with_guest_details(
        json!({"propertyId": p, "checkIn": ci, "checkOut": co, "guests": 2, "guestName": "Rahim Uddin",
                     "guestEmail": "Rahim@Example.com", "guestPhone": "+880 1712 345678", "guestMessage": "Arriving late"}),
    );

    // validation errors are per-field
    let mut bad = req.clone();
    bad["guestEmail"] = json!("nope");
    bad["checkOut"] = json!(ci);
    let r = call(&app, Method::POST, "/api/bookings", Some(bad), None, ORIGIN).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.json()["errors"]["guestEmail"].is_string() && r.json()["errors"]["checkOut"].is_string()
    );

    let r = call(
        &app,
        Method::POST,
        "/api/bookings",
        Some(req.clone()),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(
        r.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let created = r.json();
    assert_eq!(created["status"], "PENDING_APPROVAL");
    assert_eq!(created["totalAmount"], 3 * 5000 + 1000);
    let reference = created["reference"].as_str().unwrap().to_string();

    // guest lookup needs reference + email
    let r = call(
        &app,
        Method::POST,
        "/api/bookings/lookup",
        Some(json!({"reference": reference.to_lowercase(), "email": "rahim@example.com"})),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["status"], "PENDING_APPROVAL");
    assert!(
        !r.text().contains("Dhanmondi")
            && !r.text().contains("Karim")
            && r.json().get("idPhoto").is_none(),
        "personal details must not be in the public lookup"
    );
    let r = call(
        &app,
        Method::POST,
        "/api/bookings/lookup",
        Some(json!({"reference": reference, "email": "other@example.com"})),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // admin confirms → dates disappear from public availability and appear in the export
    let cookie = login(&app, &pool).await;
    let id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM bookings WHERE reference = $1")
        .bind(&reference)
        .fetch_one(&pool)
        .await
        .unwrap();
    let r = call(
        &app,
        Method::POST,
        &format!("/api/admin/bookings/{id}/confirm"),
        Some(json!({"notify": false})),
        Some(&cookie),
        ORIGIN,
    )
    .await;
    assert_eq!(
        r.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&r.body)
    );

    let slug: String = sqlx::query_scalar("SELECT slug FROM properties WHERE id = $1")
        .bind(p)
        .fetch_one(&pool)
        .await
        .unwrap();
    let r = call(
        &app,
        Method::GET,
        &format!("/api/properties/{slug}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let detail = r.json();
    assert_eq!(detail["availability"]["unavailable"][0]["start"], ci);
    assert!(
        detail.get("addressLine").is_none(),
        "exact address must not be public"
    );

    // a second guest for overlapping dates gets 409 with fresh ranges
    let mut req2 = req.clone();
    req2["guestEmail"] = json!("someone@example.com");
    let r = call(
        &app,
        Method::POST,
        "/api/bookings",
        Some(req2),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.json()["code"], "DATES_UNAVAILABLE");
    assert!(r.json()["data"]["unavailable"].is_array());

    let token: String =
        sqlx::query_scalar("SELECT ical_export_token FROM properties WHERE id = $1")
            .bind(p)
            .fetch_one(&pool)
            .await
            .unwrap();
    let r = call(
        &app,
        Method::GET,
        &format!("/api/ical/{token}.ics"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/calendar")
    );
    let ics = String::from_utf8(r.body).unwrap();
    assert!(ics.contains(&format!("DTSTART;VALUE=DATE:{}", ci.replace('-', ""))));
    assert!(!ics.contains("Rahim"));
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/ical/not-a-token.ics",
            None,
            None,
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn booking_endpoint_is_rate_limited(pool: PgPool) {
    let app = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    let mut last = StatusCode::OK;
    for _ in 0..8 {
        // invalid body is fine — rate limit is checked first
        last = call(&app, Method::POST, "/api/bookings", Some(json!({"propertyId": p, "checkIn": "x", "checkOut": "y", "guests": 1, "guestName": "", "guestEmail": "", "guestPhone": ""})), None, ORIGIN).await.status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test]
async fn image_upload_validates_magic_bytes_and_serves(pool: PgPool) {
    let app = app(&pool);
    let cookie = login(&app, &pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let boundary = "XBOUNDARYX";
    let mk = |name: &str, bytes: &[u8]| {
        let mut b = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"{name}\"\r\nContent-Type: image/jpeg\r\n\r\n").into_bytes();
        b.extend_from_slice(bytes);
        b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        b
    };
    let send = |body: Vec<u8>| {
        let app = app.clone();
        let cookie = cookie.clone();
        async move {
            let req = Request::builder()
                .method(Method::POST)
                .uri(format!("/api/admin/properties/{p}/images"))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, ORIGIN.unwrap())
                .body(Body::from(body))
                .unwrap();
            let res = app.oneshot(req).await.unwrap();
            let s = res.status();
            (
                s,
                res.into_body().collect().await.unwrap().to_bytes().to_vec(),
            )
        }
    };
    // an SVG/HTML file renamed .jpg is rejected
    let (s, _) = send(mk("evil.jpg", b"<svg onload=alert(1)>")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // a real PNG header is accepted
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0\x90wS\xde";
    let (s, body) = send(mk("photo.png", png)).await;
    assert_eq!(s, StatusCode::CREATED, "{}", String::from_utf8_lossy(&body));
    let url = serde_json::from_slice::<Value>(&body).unwrap()[0]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(&app, Method::GET, &url, None, None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers.get(header::CONTENT_TYPE).unwrap(), "image/png");
    assert_eq!(r.body, png.to_vec());
}

#[sqlx::test]
async fn calendar_url_is_validated_and_masked(pool: PgPool) {
    let app = app(&pool);
    let cookie = login(&app, &pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let r = call(
        &app,
        Method::POST,
        &format!("/api/admin/properties/{p}/calendars"),
        Some(json!({"url": "http://169.254.169.254/latest"})),
        Some(&cookie),
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(
        &app,
        Method::POST,
        &format!("/api/admin/properties/{p}/calendars"),
        Some(json!({"url": "https://www.airbnb.com/calendar/ical/12345678.ics?s=topsecret"})),
        Some(&cookie),
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.json()["ok"], false); // offline test feed: error recorded, not crashed
    let r = call(
        &app,
        Method::GET,
        &format!("/api/admin/properties/{p}"),
        None,
        Some(&cookie),
        None,
    )
    .await;
    let body = String::from_utf8(r.body).unwrap();
    assert!(!body.contains("topsecret"), "private calendar URL leaked");
    assert!(body.contains("/api/ical/"));
}

// ------------------------------------------------------------------ roles & full admin surface

async fn login_as(app: &Router, email: &str, password: &str) -> Resp {
    call(
        app,
        Method::POST,
        "/api/auth/login",
        Some(json!({"email": email, "password": password})),
        None,
        ORIGIN,
    )
    .await
}
fn cookie_of(r: &Resp) -> String {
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

#[sqlx::test]
async fn staff_role_is_restricted_and_deactivation_revokes_access(pool: PgPool) {
    let app = app(&pool);
    let admin = login(&app, &pool).await;
    let p = make_property(&pool, PropOpts::default()).await;
    let r = call(&app, Method::POST, "/api/admin/users", Some(json!({"email": "staff@example.com", "role": "STAFF", "password": "staff-password-123"})), Some(&admin), ORIGIN).await;
    assert_eq!(
        r.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let staff_id = r.json()["id"].as_str().unwrap().to_string();
    let staff = cookie_of(&login_as(&app, "staff@example.com", "staff-password-123").await);

    // allowed
    for uri in [
        "/api/admin/bookings",
        "/api/admin/dashboard",
        "/api/admin/properties",
    ] {
        assert_eq!(
            call(&app, Method::GET, uri, None, Some(&staff), None)
                .await
                .status,
            StatusCode::OK,
            "{uri}"
        );
    }
    // ADMIN-only
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/admin/users",
            None,
            Some(&staff),
            None
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/admin/audit-logs",
            None,
            Some(&staff),
            None
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let settings = json!({"businessName": "X", "phone": "", "whatsapp": "", "email": "", "address": "", "facebookUrl": "", "instagramUrl": "", "notificationEmail": ""});
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/admin/settings",
            Some(settings),
            Some(&staff),
            ORIGIN
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::DELETE,
            &format!("/api/admin/properties/{p}"),
            None,
            Some(&staff),
            ORIGIN
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("/api/admin/properties/{p}/calendars"),
            Some(json!({"url": "https://www.airbnb.com/calendar/ical/1.ics"})),
            Some(&staff),
            ORIGIN
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );

    // admin cannot demote themselves; deactivating staff kills their session and blocks login
    let me: String =
        sqlx::query_scalar("SELECT id::text FROM users WHERE email = 'owner@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        call(
            &app,
            Method::PATCH,
            &format!("/api/admin/users/{me}"),
            Some(json!({"role": "STAFF"})),
            Some(&admin),
            ORIGIN
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(
            &app,
            Method::PATCH,
            &format!("/api/admin/users/{staff_id}"),
            Some(json!({"isActive": false})),
            Some(&admin),
            ORIGIN
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/admin/bookings",
            None,
            Some(&staff),
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        login_as(&app, "staff@example.com", "staff-password-123")
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

async fn insert_confirmed(
    pool: &PgPool,
    p: uuid::Uuid,
    ci: chrono::NaiveDate,
    co: chrono::NaiveDate,
    reference: &str,
) -> uuid::Uuid {
    let n = (co - ci).num_days();
    sqlx::query_scalar(
        "INSERT INTO bookings (reference, property_id, check_in, check_out, nights, guests, guest_name, guest_email, guest_phone,
                               nightly_rate, subtotal, cleaning_fee, total_amount, deposit_amount, status, confirmed_at)
         VALUES ($1,$2,$3,$4,$5,2,'Seeded Guest','seed@example.com','+8801700000000',5000,$6,1000,$7,$7,'CONFIRMED',now()) RETURNING id",
    )
    .bind(reference).bind(p).bind(ci).bind(co).bind(n as i32).bind(5000 * n).bind(5000 * n + 1000)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Calls every admin endpoint at least once (catches SQL/type mismatches that only show at
/// runtime) and checks the dashboard's revenue and occupancy against hand-computed values.
#[sqlx::test]
async fn every_admin_endpoint_works_and_dashboard_numbers_are_right(pool: PgPool) {
    use chrono::Datelike;
    use lakeviewstay_api::dates::{DEFAULT_TZ, add_days, today_in};
    let app = app(&pool);
    let c = login(&app, &pool).await;
    let p = make_property(&pool, PropOpts::default()).await;

    let today = today_in(DEFAULT_TZ, chrono::Utc::now());
    let m0 = chrono::NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let m1 = if today.month() == 12 {
        chrono::NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(today.year(), today.month() + 1, 1)
    }
    .unwrap();
    let days = (m1 - m0).num_days() as f64;
    // A: crosses into the month (3 nights inside, cleaning fee belongs to last month)
    let a = insert_confirmed(&pool, p, add_days(m0, -2), add_days(m0, 3), "LS-AAAAAAAA").await;
    // B: fully inside (2 nights + cleaning)
    insert_confirmed(&pool, p, add_days(m0, 10), add_days(m0, 12), "LS-BBBBBBBB").await;
    // old stay, completable
    let old = insert_confirmed(
        &pool,
        p,
        add_days(m0, -40),
        add_days(m0, -38),
        "LS-CCCCCCCC",
    )
    .await;
    // Airbnb: 2 nights inside (counts for occupancy, not revenue); manual block: neither
    add_external_event(
        &pool,
        p,
        &add_days(m0, 20).to_string(),
        &add_days(m0, 22).to_string(),
    )
    .await;
    sqlx::query("INSERT INTO blocked_dates (property_id, start_date, end_date) VALUES ($1,$2,$3)")
        .bind(p)
        .bind(add_days(m0, 24))
        .bind(add_days(m0, 26))
        .execute(&pool)
        .await
        .unwrap();

    let get = |uri: String| {
        let app = app.clone();
        let c = c.clone();
        async move {
            let r = call(&app, Method::GET, &uri, None, Some(&c), None).await;
            assert_eq!(
                r.status,
                StatusCode::OK,
                "GET {uri}: {}",
                String::from_utf8_lossy(&r.body)
            );
            r.json()
        }
    };
    let send = |m: Method, uri: String, body: Value, want: StatusCode| {
        let app = app.clone();
        let c = c.clone();
        async move {
            let r = call(&app, m.clone(), &uri, Some(body), Some(&c), ORIGIN).await;
            assert_eq!(
                r.status,
                want,
                "{m} {uri}: {}",
                String::from_utf8_lossy(&r.body)
            );
            r.json()
        }
    };

    let d = get("/api/admin/dashboard".into()).await;
    assert_eq!(d["monthlyRevenue"], 3 * 5000 + 2 * 5000 + 1000);
    let occ = d["occupancyRate"].as_f64().unwrap();
    assert!(
        (occ - 7.0 / days).abs() < 1e-9,
        "occupancy {occ} vs {}",
        7.0 / days
    );

    // bookings
    let list =
        get("/api/admin/bookings?q=LS-AAAA&status=CONFIRMED&when=all&page=1&perPage=10".into())
            .await;
    assert_eq!(list["total"], 1);
    assert_eq!(list["perPage"], 10);
    get("/api/admin/bookings?when=upcoming".into()).await;
    get("/api/admin/bookings?when=past".into()).await;
    let det = get(format!("/api/admin/bookings/{a}")).await;
    assert_eq!(det["booking"]["reference"], "LS-AAAAAAAA");
    send(
        Method::PATCH,
        format!("/api/admin/bookings/{a}"),
        json!({"internalNotes": "VIP", "guests": 3}),
        StatusCode::OK,
    )
    .await;
    send(
        Method::POST,
        format!("/api/admin/bookings/{a}/payments"),
        json!({"amount": 10000, "method": "BKASH"}),
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(
        get(format!("/api/admin/bookings/{a}")).await["booking"]["paymentStatus"],
        "PARTIALLY_PAID"
    );
    assert_eq!(
        send(
            Method::POST,
            format!("/api/admin/bookings/{old}/complete"),
            json!({}),
            StatusCode::OK
        )
        .await["status"],
        "COMPLETED"
    );
    let ci = add_days(today, 60).to_string();
    let co = add_days(today, 63).to_string();
    let nb = send(Method::POST, "/api/admin/bookings".into(),
        json!({"propertyId": p, "checkIn": ci, "checkOut": co, "guests": 2, "guestName": "Phone Guest", "guestEmail": "phone@example.com", "guestPhone": "+8801711111111"}),
        StatusCode::CREATED).await;
    assert_eq!(nb["status"], "CONFIRMED");
    let nb_id = nb["id"].as_str().unwrap();
    send(
        Method::POST,
        format!("/api/admin/bookings/{nb_id}/complete"),
        json!({}),
        StatusCode::CONFLICT,
    )
    .await; // not checked out yet
    assert_eq!(
        send(
            Method::POST,
            format!("/api/admin/bookings/{nb_id}/cancel"),
            json!({"notify": false, "reason": "Changed plans"}),
            StatusCode::OK
        )
        .await["status"],
        "CANCELLED"
    );

    // calendar & blocks
    let cal = get(format!(
        "/api/admin/calendar?propertyId={p}&from={m0}&to={m1}"
    ))
    .await;
    let kinds: Vec<&str> = cal
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    for k in ["direct", "external", "block"] {
        assert!(kinds.contains(&k), "{k} missing from {kinds:?}");
    }
    let blk = send(Method::POST, "/api/admin/blocks".into(), json!({"propertyId": p, "startDate": add_days(today, 90).to_string(), "endDate": add_days(today, 92).to_string(), "reason": "Maintenance"}), StatusCode::CREATED).await;
    send(
        Method::DELETE,
        format!("/api/admin/blocks/{}", blk["id"].as_str().unwrap()),
        json!({}),
        StatusCode::NO_CONTENT,
    )
    .await;

    // properties, amenities, photos, calendars
    let am = send(
        Method::POST,
        "/api/admin/amenities".into(),
        json!({"name": "Prayer mat", "icon": "Check", "category": "General"}),
        StatusCode::CREATED,
    )
    .await;
    assert!(
        get("/api/admin/amenities".into())
            .await
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["key"] == "prayer-mat")
    );
    let body = json!({"name": "New Flat", "slug": "new-flat", "status": "INACTIVE", "isPlaceholder": false, "isFeatured": false, "summary": "", "description": "",
        "addressLine": "Private", "approxLocation": "Uttara", "area": "Uttara", "city": "Dhaka", "latitude": 23.87, "longitude": 90.39, "bedrooms": 1, "beds": 1,
        "bathrooms": 1, "maxGuests": 2, "sizeSqft": 1200, "nightlyPrice": 3000, "cleaningFee": 0, "minNights": 1, "maxNights": 30, "checkInTime": "13:00", "checkOutTime": "11:00",
        "houseRules": ["No smoking", " "], "sortOrder": 5, "amenityIds": [am["id"]]});
    let np = send(
        Method::POST,
        "/api/admin/properties".into(),
        body.clone(),
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(np["houseRules"], json!(["No smoking"]));
    assert_eq!(np["sizeSqft"], 1200);
    let mut bad = body.clone();
    bad["slug"] = json!("bad-size");
    bad["sizeSqft"] = json!(5);
    send(
        Method::POST,
        "/api/admin/properties".into(),
        bad,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert_eq!(np["amenities"][0]["name"], "Prayer mat");
    let np_id = np["id"].as_str().unwrap().to_string();
    send(
        Method::POST,
        "/api/admin/properties".into(),
        body.clone(),
        StatusCode::CONFLICT,
    )
    .await; // duplicate slug
    let mut upd = body.clone();
    upd["name"] = json!("Renamed Flat");
    assert_eq!(
        send(
            Method::PUT,
            format!("/api/admin/properties/{np_id}"),
            upd,
            StatusCode::OK
        )
        .await["name"],
        "Renamed Flat"
    );
    let before = get(format!("/api/admin/properties/{np_id}")).await["icalExportUrl"].clone();
    let after = send(
        Method::POST,
        format!("/api/admin/properties/{np_id}/ical-token"),
        json!({}),
        StatusCode::OK,
    )
    .await["icalExportUrl"]
        .clone();
    assert_ne!(before, after);
    get("/api/admin/properties".into()).await;

    // photos: upload two, reorder, alt text, delete
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0\x90wS\xde";
    let mut mp = Vec::new();
    for n in ["a.png", "b.png"] {
        mp.extend_from_slice(format!("--BND\r\nContent-Disposition: form-data; name=\"files\"; filename=\"{n}\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
        mp.extend_from_slice(png);
        mp.extend_from_slice(b"\r\n");
    }
    mp.extend_from_slice(b"--BND--\r\n");
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/admin/properties/{np_id}/images"))
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=BND")
        .header(header::COOKIE, &c)
        .header(header::ORIGIN, ORIGIN.unwrap())
        .body(Body::from(mp))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let imgs: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let (i1, i2) = (
        imgs[0]["id"].as_str().unwrap().to_string(),
        imgs[1]["id"].as_str().unwrap().to_string(),
    );
    send(
        Method::PUT,
        format!("/api/admin/properties/{np_id}/images/order"),
        json!({"ids": [i2, i1]}),
        StatusCode::NO_CONTENT,
    )
    .await;
    send(
        Method::PATCH,
        format!("/api/admin/images/{i2}"),
        json!({"alt": "Living room"}),
        StatusCode::NO_CONTENT,
    )
    .await;
    let pr = get(format!("/api/admin/properties/{np_id}")).await;
    assert_eq!(pr["images"][0]["id"], i2.as_str());
    assert_eq!(pr["images"][0]["alt"], "Living room");
    send(
        Method::DELETE,
        format!("/api/admin/images/{i1}"),
        json!({}),
        StatusCode::NO_CONTENT,
    )
    .await;

    let added = send(
        Method::POST,
        format!("/api/admin/properties/{np_id}/calendars"),
        json!({"url": "https://www.airbnb.com/calendar/ical/9.ics?s=x"}),
        StatusCode::CREATED,
    )
    .await;
    let cal_id = added["calendarId"].as_str().unwrap().to_string();
    send(
        Method::PATCH,
        format!("/api/admin/calendars/{cal_id}"),
        json!({"isActive": false, "name": "Airbnb main"}),
        StatusCode::NO_CONTENT,
    )
    .await;
    send(
        Method::POST,
        format!("/api/admin/calendars/{cal_id}/sync"),
        json!({}),
        StatusCode::OK,
    )
    .await;
    assert!(
        !get(format!("/api/admin/calendars/{cal_id}/logs"))
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
    send(
        Method::POST,
        "/api/admin/calendars/sync".into(),
        json!({}),
        StatusCode::OK,
    )
    .await;
    send(
        Method::DELETE,
        format!("/api/admin/calendars/{cal_id}"),
        json!({}),
        StatusCode::NO_CONTENT,
    )
    .await;
    send(
        Method::DELETE,
        format!("/api/admin/properties/{np_id}"),
        json!({}),
        StatusCode::NO_CONTENT,
    )
    .await;
    send(
        Method::DELETE,
        format!("/api/admin/properties/{p}"),
        json!({}),
        StatusCode::CONFLICT,
    )
    .await; // has bookings

    // settings (public endpoint reflects them; notification email stays private)
    let s = json!({"businessName": "Lakeview Stay", "phone": "+880 1700-000000", "whatsapp": "+880 1700 000000", "email": "hello@example.com",
        "address": "Uttara, Dhaka", "facebookUrl": "https://facebook.com/x", "instagramUrl": "", "notificationEmail": "owner@example.com"});
    assert_eq!(
        send(Method::PUT, "/api/admin/settings".into(), s, StatusCode::OK).await["whatsapp"],
        "8801700000000"
    );
    send(Method::PUT, "/api/admin/settings".into(), json!({"businessName": "X", "phone": "", "whatsapp": "", "email": "", "address": "", "facebookUrl": "http://insecure", "instagramUrl": "", "notificationEmail": ""}), StatusCode::UNPROCESSABLE_ENTITY).await;
    get("/api/admin/settings".into()).await;
    let public = call(&app, Method::GET, "/api/settings", None, None, None)
        .await
        .json();
    assert_eq!(public["email"], "hello@example.com");
    assert!(public.get("notificationEmail").is_none());

    // reviews: unpublished hidden publicly until published
    send(Method::POST, "/api/admin/reviews".into(), json!({"propertyId": p, "guestName": "Karim", "rating": 5, "comment": "Very clean and quiet.", "isPublished": false}), StatusCode::CREATED).await;
    let rv = get("/api/admin/reviews".into()).await;
    let rid = rv[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        call(&app, Method::GET, "/api/reviews", None, None, None)
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        0
    );
    send(
        Method::PATCH,
        format!("/api/admin/reviews/{rid}"),
        json!({"isPublished": true}),
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_eq!(
        call(&app, Method::GET, "/api/reviews", None, None, None)
            .await
            .json()[0]["guestName"],
        "Karim"
    );
    send(
        Method::DELETE,
        format!("/api/admin/reviews/{rid}"),
        json!({}),
        StatusCode::NO_CONTENT,
    )
    .await;

    // users & audit
    get("/api/admin/users".into()).await;
    let audit = get("/api/admin/audit-logs?limit=50".into()).await;
    assert!(
        audit
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "payment.recorded")
    );
    assert!(
        audit
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["ip"] == "198.51.100.7")
    );
}

#[sqlx::test]
async fn booking_request_requires_guest_details_and_keeps_the_id_photo_private(pool: PgPool) {
    let app = app(&pool);
    let p = make_property(&pool, PropOpts::default()).await;
    let today =
        lakeviewstay_api::dates::today_in(lakeviewstay_api::dates::DEFAULT_TZ, chrono::Utc::now());
    let ci = lakeviewstay_api::dates::add_days(today, 40).to_string();
    let co = lakeviewstay_api::dates::add_days(today, 42).to_string();
    let base = json!({"propertyId": p, "checkIn": ci, "checkOut": co, "guests": 2, "guestName": "Nadia Islam",
                      "guestEmail": "nadia@example.com", "guestPhone": "+8801712345678"});

    // nothing extra → every new field is reported
    let r = call(
        &app,
        Method::POST,
        "/api/bookings",
        Some(base.clone()),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    for f in [
        "homeAddress",
        "emergencyName",
        "emergencyPhone",
        "idPhoto",
        "acceptTerms",
    ] {
        assert!(
            r.json()["errors"][f].is_string(),
            "{f} should be required: {}",
            r.text()
        );
    }
    // terms not ticked
    let mut b = with_guest_details(base.clone());
    b["acceptTerms"] = json!(false);
    assert!(
        call(&app, Method::POST, "/api/bookings", Some(b), None, ORIGIN)
            .await
            .json()["errors"]["acceptTerms"]
            .is_string()
    );
    // not an image (an SVG/HTML file renamed) is refused
    let mut b = with_guest_details(base.clone());
    b["idPhoto"] = json!(format!(
        "data:image/jpeg;base64,{}",
        base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            b"<svg onload=alert(1)>"
        )
    ));
    let r = call(&app, Method::POST, "/api/bookings", Some(b), None, ORIGIN).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.json()["errors"]["idPhoto"].is_string());
    // more adult names than guests
    let mut b = with_guest_details(base.clone());
    b["otherAdults"] = json!(["A Name", "B Name"]);
    assert!(
        call(&app, Method::POST, "/api/bookings", Some(b), None, ORIGIN)
            .await
            .json()["errors"]["otherAdults"]
            .is_string()
    );
    // too large: rejected before it reaches the database
    let mut b = with_guest_details(base.clone());
    b["idPhoto"] = json!("A".repeat(8 * 1024 * 1024));
    let r = call(&app, Method::POST, "/api/bookings", Some(b), None, ORIGIN).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.text());
    assert_eq!(r.json()["code"], "TOO_LARGE");
    let none: i64 = sqlx::query_scalar("SELECT count(*) FROM bookings")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(none, 0, "rejected requests leave nothing behind");

    // complete request
    let r = call(
        &app,
        Method::POST,
        "/api/bookings",
        Some(with_guest_details(base.clone())),
        None,
        ORIGIN,
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let reference = r.json()["reference"].as_str().unwrap().to_string();
    let id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM bookings WHERE reference = $1")
        .bind(&reference)
        .fetch_one(&pool)
        .await
        .unwrap();

    // a clashing request is refused and its photo is not stored
    let mut clash = with_guest_details(base.clone());
    clash["guestEmail"] = json!("other@example.com");
    let cookie = login(&app, &pool).await;
    call(
        &app,
        Method::POST,
        &format!("/api/admin/bookings/{id}/confirm"),
        Some(json!({"notify": false})),
        Some(&cookie),
        ORIGIN,
    )
    .await;
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/bookings",
            Some(clash),
            None,
            ORIGIN
        )
        .await
        .status,
        StatusCode::CONFLICT
    );
    let docs: i64 = sqlx::query_scalar("SELECT count(*) FROM booking_guest_details")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(docs, 1);

    // the owner sees the details
    let det = call(
        &app,
        Method::GET,
        &format!("/api/admin/bookings/{id}"),
        None,
        Some(&cookie),
        None,
    )
    .await
    .json();
    let g = &det["guestDetails"];
    assert_eq!(g["homeAddress"], "House 5, Road 3, Dhanmondi, Dhaka");
    assert_eq!(g["emergencyPhone"], "+8801811111111");
    assert_eq!(g["otherAdults"][0], "Salma Begum");
    assert_eq!(g["hasIdPhoto"], true);
    assert!(g["termsText"].as_str().unwrap().contains("damage"));
    assert!(g["termsAcceptedAt"].is_string());
    assert!(det["booking"].get("homeAddress").is_none());

    // the photo: owner only, never cached, every view audited
    let url = format!("/api/admin/bookings/{id}/id-photo");
    let r = call(&app, Method::GET, &url, None, Some(&cookie), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers.get(header::CONTENT_TYPE).unwrap(), "image/jpeg");
    assert!(
        r.headers
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    assert_eq!(&r.body[..3], &[0xFF, 0xD8, 0xFF]);
    let views: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_logs WHERE action = 'booking.id_photo_viewed'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(views, 1);
    assert_eq!(
        call(&app, Method::GET, &url, None, None, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let guest_cookie = "lakeviewstay_guest=not-an-admin";
    assert_eq!(
        call(&app, Method::GET, &url, None, Some(guest_cookie), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );

    // the ID photo is deleted after its keep period; the rest of the record stays
    sqlx::query("UPDATE bookings SET status = 'CANCELLED', cancelled_at = now() - interval '31 days' WHERE id = $1").bind(id).execute(&pool).await.unwrap();
    assert_eq!(
        lakeviewstay_api::booking::details::purge_old_id_photos(&pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        call(&app, Method::GET, &url, None, Some(&cookie), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let det = call(
        &app,
        Method::GET,
        &format!("/api/admin/bookings/{id}"),
        None,
        Some(&cookie),
        None,
    )
    .await
    .json();
    assert_eq!(det["guestDetails"]["hasIdPhoto"], false);
    assert!(det["guestDetails"]["idPhotoPurgedAt"].is_string());
    assert_eq!(det["guestDetails"]["emergencyName"], "Karim Uddin");
}
