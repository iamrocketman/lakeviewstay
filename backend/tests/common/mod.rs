#![allow(dead_code)]
use chrono::{DateTime, NaiveDate, Utc};
use lakeviewstay_api::booking::service::NewBooking;
use sqlx::PgPool;
use uuid::Uuid;

pub fn d(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

/// Fixed "now": today in Dhaka = 2030-01-10
pub fn now() -> DateTime<Utc> {
    "2030-01-10T06:00:00Z".parse().unwrap()
}

pub struct PropOpts {
    pub min_nights: i32,
    pub max_guests: i32,
    pub nightly_price: i64,
    pub cleaning_fee: i64,
}

impl Default for PropOpts {
    fn default() -> Self {
        PropOpts {
            min_nights: 1,
            max_guests: 4,
            nightly_price: 5000,
            cleaning_fee: 1000,
        }
    }
}

pub async fn make_property(pool: &PgPool, o: PropOpts) -> Uuid {
    let tag = Uuid::new_v4().simple().to_string();
    sqlx::query_scalar(
        "INSERT INTO properties (slug, name, nightly_price, cleaning_fee, min_nights, max_guests, ical_export_token)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(format!("test-{}", &tag[..8]))
    .bind(format!("Test {}", &tag[..8]))
    .bind(o.nightly_price)
    .bind(o.cleaning_fee)
    .bind(o.min_nights)
    .bind(o.max_guests)
    .bind(format!("tok{tag}"))
    .fetch_one(pool)
    .await
    .unwrap()
}

pub fn stay(property_id: Uuid, check_in: &str, check_out: &str) -> NewBooking {
    NewBooking {
        property_id,
        check_in: d(check_in),
        check_out: d(check_out),
        guests: 2,
        guest_name: "Test Guest".into(),
        guest_email: "g@example.com".into(),
        guest_phone: "+8801700000000".into(),
        guest_message: None,
        internal_notes: None,
        guest_id: None,
        details: None,
    }
}

pub async fn add_external_event(pool: &PgPool, property_id: Uuid, start: &str, end: &str) -> Uuid {
    let cal: Uuid = sqlx::query_scalar(
        "INSERT INTO external_calendars (property_id, url) VALUES ($1, $2) RETURNING id",
    )
    .bind(property_id)
    .bind(format!("https://example.com/{}.ics", Uuid::new_v4()))
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO external_calendar_events (calendar_id, property_id, uid, summary, start_date, end_date) VALUES ($1,$2,'abc','Reserved',$3,$4)")
        .bind(cal)
        .bind(property_id)
        .bind(d(start))
        .bind(d(end))
        .execute(pool)
        .await
        .unwrap();
    cal
}

/// A tiny JPEG (magic bytes are all the server checks) for booking-request tests.
pub const TEST_ID_PHOTO: &str = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQ==";

/// Add the personal details a website booking request needs.
pub fn with_guest_details(mut body: serde_json::Value) -> serde_json::Value {
    let o = body.as_object_mut().unwrap();
    o.insert(
        "homeAddress".into(),
        "House 5, Road 3, Dhanmondi, Dhaka".into(),
    );
    o.insert("emergencyName".into(), "Karim Uddin".into());
    o.insert("emergencyPhone".into(), "+8801811111111".into());
    o.insert("otherAdults".into(), serde_json::json!(["Salma Begum"]));
    o.insert("idPhoto".into(), TEST_ID_PHOTO.into());
    o.insert("acceptTerms".into(), true.into());
    body
}
