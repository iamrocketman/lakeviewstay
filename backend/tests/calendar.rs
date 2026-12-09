mod common;

use std::sync::Mutex;

use common::*;
use futures_util::future::BoxFuture;
use lakeviewstay_api::booking::service::{Source, create_booking};
use lakeviewstay_api::calendar::fetch::{FeedFetchError, FeedSource};
use lakeviewstay_api::calendar::parse::parse_ics;
use lakeviewstay_api::calendar::sync::{build_property_export, sync_calendar};
use lakeviewstay_api::dates::DEFAULT_TZ;
use sqlx::PgPool;
use uuid::Uuid;

const AIRBNB: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Airbnb Inc//Hosting Calendar 0.8.8//EN\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nDTEND;VALUE=DATE:20300203\r\nDTSTART;VALUE=DATE:20300201\r\nUID:res-1@airbnb.com\r\nSUMMARY:Reserved\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTEND;VALUE=DATE:20300215\r\nDTSTART;VALUE=DATE:20300210\r\nUID:blk-1@airbnb.com\r\nSUMMARY:Airbnb (Not available)\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// Feed source returning a configurable response.
struct Fake(Mutex<Result<String, String>>);
impl Fake {
    fn ok(s: &str) -> Self {
        Fake(Mutex::new(Ok(s.into())))
    }
    fn set(&self, r: Result<&str, &str>) {
        *self.0.lock().unwrap() = r.map(String::from).map_err(String::from);
    }
}
impl FeedSource for Fake {
    fn fetch<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Result<String, FeedFetchError>> {
        let r = self.0.lock().unwrap().clone();
        Box::pin(async move { r.map_err(FeedFetchError) })
    }
}

async fn add_calendar(pool: &PgPool, p: Uuid) -> Uuid {
    sqlx::query_scalar("INSERT INTO external_calendars (property_id, url) VALUES ($1, 'https://www.airbnb.com/calendar/ical/1.ics?s=x') RETURNING id")
        .bind(p)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn imports_updates_deletes_and_blocks_requests(pool: PgPool) {
    let p = make_property(&pool, PropOpts::default()).await;
    let cal = add_calendar(&pool, p).await;
    let feed = Fake::ok(AIRBNB);

    let r1 = sync_calendar(&pool, &feed, cal, "test", now()).await;
    assert!(r1.ok, "{:?}", r1.message);
    assert_eq!((r1.added, r1.updated, r1.removed), (2, 0, 0));

    let e = create_booking(
        &pool,
        &stay(p, "2030-02-02", "2030-02-04"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap_err();
    assert_eq!(e.code(), Some("DATES_UNAVAILABLE"));
    // Airbnb checkout day is bookable
    create_booking(
        &pool,
        &stay(p, "2030-02-03", "2030-02-05"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap();

    // one event moved, the reservation cancelled on Airbnb (removed from feed)
    let changed = AIRBNB
        .replace("DTEND;VALUE=DATE:20300215", "DTEND;VALUE=DATE:20300216")
        .replace("BEGIN:VEVENT\r\nDTEND;VALUE=DATE:20300203\r\nDTSTART;VALUE=DATE:20300201\r\nUID:res-1@airbnb.com\r\nSUMMARY:Reserved\r\nEND:VEVENT\r\n", "");
    feed.set(Ok(&changed));
    let r2 = sync_calendar(&pool, &feed, cal, "test", now()).await;
    assert_eq!((r2.added, r2.updated, r2.removed), (0, 1, 1));
    let ends: Vec<chrono::NaiveDate> =
        sqlx::query_scalar("SELECT end_date FROM external_calendar_events WHERE calendar_id = $1")
            .bind(cal)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(ends, vec![d("2030-02-16")]);

    // idempotent
    let r3 = sync_calendar(&pool, &feed, cal, "test", now()).await;
    assert_eq!((r3.added, r3.updated, r3.removed), (0, 0, 0));
    // the previously-blocked Airbnb dates are now requestable
    create_booking(
        &pool,
        &stay(p, "2030-02-01", "2030-02-03"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap();
}

#[sqlx::test]
async fn failed_feed_keeps_blocks_and_records_error(pool: PgPool) {
    let p = make_property(&pool, PropOpts::default()).await;
    let cal = add_calendar(&pool, p).await;
    let feed = Fake::ok(AIRBNB);
    assert!(sync_calendar(&pool, &feed, cal, "test", now()).await.ok);
    for bad in [
        Err("Calendar feed returned HTTP 404"),
        Ok("<html>error</html>"),
    ] {
        feed.set(bad);
        assert!(!sync_calendar(&pool, &feed, cal, "test", now()).await.ok);
    }
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM external_calendar_events WHERE calendar_id = $1")
            .bind(cal)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(n, 2);
    let (err, success): (Option<String>, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as("SELECT last_error, last_success_at FROM external_calendars WHERE id = $1")
            .bind(cal)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(err.is_some() && success.is_some());
    let failed_logs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM calendar_sync_logs WHERE calendar_id = $1 AND NOT ok",
    )
    .bind(cal)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(failed_logs, 2);
}

#[sqlx::test]
async fn flags_imported_reservations_overlapping_direct_bookings(pool: PgPool) {
    let p = make_property(&pool, PropOpts::default()).await;
    create_booking(
        &pool,
        &stay(p, "2030-02-02", "2030-02-04"),
        Source::Admin,
        true,
        now(),
    )
    .await
    .unwrap();
    let cal = add_calendar(&pool, p).await;
    let r = sync_calendar(&pool, &Fake::ok(AIRBNB), cal, "test", now()).await;
    assert_eq!(r.conflicts, 1);
}

#[sqlx::test]
async fn export_contains_confirmed_and_blocks_only(pool: PgPool) {
    let p = make_property(&pool, PropOpts::default()).await;
    let soon: chrono::DateTime<chrono::Utc> = chrono::Utc::now();
    let today = lakeviewstay_api::dates::today_in(DEFAULT_TZ, soon);
    let a = lakeviewstay_api::dates::add_days(today, 10);
    let mut conf = stay(p, "2000-01-01", "2000-01-02");
    conf.check_in = a;
    conf.check_out = lakeviewstay_api::dates::add_days(a, 3);
    create_booking(&pool, &conf, Source::Admin, true, soon)
        .await
        .unwrap();
    let mut pend = conf.clone();
    pend.check_in = lakeviewstay_api::dates::add_days(a, 20);
    pend.check_out = lakeviewstay_api::dates::add_days(a, 22);
    create_booking(&pool, &pend, Source::Website, false, soon)
        .await
        .unwrap();
    let bs = lakeviewstay_api::dates::add_days(a, 40);
    sqlx::query(
        "INSERT INTO blocked_dates (property_id, start_date, end_date) VALUES ($1, $2, $3)",
    )
    .bind(p)
    .bind(bs)
    .bind(lakeviewstay_api::dates::add_days(bs, 2))
    .execute(&pool)
    .await
    .unwrap();
    let cal = add_calendar(&pool, p).await;
    // imported events (2030) must not be re-exported
    sync_calendar(&pool, &Fake::ok(AIRBNB), cal, "test", soon).await;

    let token: String =
        sqlx::query_scalar("SELECT ical_export_token FROM properties WHERE id = $1")
            .bind(p)
            .fetch_one(&pool)
            .await
            .unwrap();
    let ics = build_property_export(&pool, &token).await.unwrap().unwrap();
    let evs = parse_ics(&ics, DEFAULT_TZ).unwrap().events;
    let ranges: Vec<_> = evs.iter().map(|e| (e.start, e.end)).collect();
    assert_eq!(
        ranges,
        vec![
            (conf.check_in, conf.check_out),
            (bs, lakeviewstay_api::dates::add_days(bs, 2))
        ]
    );
    assert!(!ics.contains("g@example.com") && !ics.contains("Test Guest"));
    assert!(
        build_property_export(&pool, "wrong")
            .await
            .unwrap()
            .is_none()
    );
}
