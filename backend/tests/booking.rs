//! Booking integrity against a REAL PostgreSQL with many concurrent connections.
//! Run with DATABASE_URL pointing at a server where the user may create databases;
//! `#[sqlx::test]` creates a fresh database per test and applies ./migrations.

mod common;

use common::*;
use futures_util::future::join_all;
use lakeviewstay_api::booking::flow;
use lakeviewstay_api::booking::service::{Source, create_booking};
use lakeviewstay_api::error::AppError;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

fn code(e: &AppError) -> &'static str {
    e.code().unwrap_or("OTHER")
}

/// A pool with ≥ as many connections as concurrent attempts, so the race is real
/// (otherwise attempts would just queue at the pool and prove nothing).
async fn wide_pool(pool: &PgPool, n: u32) -> PgPool {
    PgPoolOptions::new()
        .max_connections(n)
        .min_connections(n)
        .connect_with(pool.connect_options().as_ref().clone())
        .await
        .unwrap()
}

#[sqlx::test]
async fn exactly_one_of_20_concurrent_overlapping_confirmed_bookings_wins(pool: PgPool) {
    let wide = wide_pool(&pool, 20).await;
    let p = make_property(&wide, PropOpts::default()).await;
    let starts = ["2030-02-01", "2030-02-02", "2030-02-03"];
    let attempts = (0..20).map(|i| {
        let wide = wide.clone();
        let input = stay(p, starts[i % 3], "2030-02-04"); // all share the night of Feb 3
        tokio::spawn(async move { create_booking(&wide, &input, Source::Admin, true, now()).await })
    });
    let results: Vec<_> = join_all(attempts)
        .await
        .into_iter()
        .map(|r| r.unwrap())
        .collect();
    let ok = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(ok, 1, "exactly one booking must win");
    for r in results.iter().filter_map(|r| r.as_ref().err()) {
        assert_eq!(code(r), "DATES_UNAVAILABLE");
    }
    let confirmed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bookings WHERE property_id = $1 AND status = 'CONFIRMED'",
    )
    .bind(p)
    .fetch_one(&wide)
    .await
    .unwrap();
    assert_eq!(confirmed, 1);
}

#[sqlx::test]
async fn many_pending_requests_but_only_one_approval(pool: PgPool) {
    let wide = wide_pool(&pool, 10).await;
    let p = make_property(&wide, PropOpts::default()).await;
    let mut ids = vec![];
    for _ in 0..8 {
        let b = create_booking(
            &wide,
            &stay(p, "2030-03-10", "2030-03-12"),
            Source::Website,
            false,
            now(),
        )
        .await
        .unwrap();
        assert_eq!(b.status, "PENDING_APPROVAL");
        ids.push(b.id);
    }
    let results = join_all(ids.iter().map(|id| {
        let wide = wide.clone();
        let id = *id;
        tokio::spawn(async move { flow::approve(&wide, id).await })
    }))
    .await;
    assert_eq!(
        results
            .iter()
            .filter(|r| r.as_ref().unwrap().is_ok())
            .count(),
        1
    );

    // overlapping new request refused…
    let e = create_booking(
        &wide,
        &stay(p, "2030-03-11", "2030-03-13"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap_err();
    assert_eq!(code(&e), "DATES_UNAVAILABLE");
    // …back-to-back starting on checkout day is fine
    let b = create_booking(
        &wide,
        &stay(p, "2030-03-12", "2030-03-14"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap();
    assert_eq!(b.status, "PENDING_APPROVAL");
}

#[sqlx::test]
async fn cancelling_frees_dates(pool: PgPool) {
    let p = make_property(&pool, PropOpts::default()).await;
    let b = create_booking(
        &pool,
        &stay(p, "2030-04-01", "2030-04-03"),
        Source::Admin,
        true,
        now(),
    )
    .await
    .unwrap();
    flow::cancel(&pool, b.id, Some("test".into()))
        .await
        .unwrap();
    let again = create_booking(
        &pool,
        &stay(p, "2030-04-01", "2030-04-03"),
        Source::Admin,
        true,
        now(),
    )
    .await
    .unwrap();
    assert_eq!(again.status, "CONFIRMED");
    // cancelled bookings can't be cancelled twice
    assert_eq!(
        code(&flow::cancel(&pool, b.id, None).await.unwrap_err()),
        "ALREADY_HANDLED"
    );
}

#[sqlx::test]
async fn blocks_and_external_events_prevent_requests_and_confirmation(pool: PgPool) {
    let p = make_property(&pool, PropOpts::default()).await;
    sqlx::query("INSERT INTO blocked_dates (property_id, start_date, end_date) VALUES ($1, '2030-05-05', '2030-05-07')")
        .bind(p)
        .execute(&pool)
        .await
        .unwrap();
    let e = create_booking(
        &pool,
        &stay(p, "2030-05-06", "2030-05-08"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap_err();
    assert_eq!(code(&e), "DATES_UNAVAILABLE");

    // request made before an Airbnb reservation is imported, then confirmation attempted
    let req = create_booking(
        &pool,
        &stay(p, "2030-05-20", "2030-05-23"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap();
    let cal = add_external_event(&pool, p, "2030-05-22", "2030-05-25").await;
    assert_eq!(
        code(&flow::approve(&pool, req.id).await.err().unwrap()),
        "DATES_UNAVAILABLE"
    );

    // deactivated calendars no longer block
    sqlx::query("UPDATE external_calendars SET is_active = false WHERE id = $1")
        .bind(cal)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        flow::approve(&pool, req.id)
            .await
            .ok()
            .unwrap()
            .booking
            .status,
        "AWAITING_PAYMENT"
    );
}

#[sqlx::test]
async fn server_side_rules(pool: PgPool) {
    let p = make_property(
        &pool,
        PropOpts {
            min_nights: 3,
            max_guests: 2,
            ..Default::default()
        },
    )
    .await;
    let e = create_booking(
        &pool,
        &stay(p, "2030-06-01", "2030-06-03"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap_err();
    assert_eq!(code(&e), "RULE_VIOLATION");
    let mut many = stay(p, "2030-06-01", "2030-06-05");
    many.guests = 3;
    assert_eq!(
        code(
            &create_booking(&pool, &many, Source::Website, false, now())
                .await
                .unwrap_err()
        ),
        "RULE_VIOLATION"
    );
    let past = stay(p, "2030-01-09", "2030-01-13");
    assert_eq!(
        code(
            &create_booking(&pool, &past, Source::Website, false, now())
                .await
                .unwrap_err()
        ),
        "RULE_VIOLATION"
    );

    let ok = create_booking(
        &pool,
        &stay(p, "2030-06-01", "2030-06-04"),
        Source::Website,
        false,
        now(),
    )
    .await
    .unwrap();
    assert_eq!(ok.nights, 3);
    assert_eq!(ok.total_amount, 3 * 5000 + 1000);
    assert!(ok.reference.starts_with("LS-") && ok.reference.len() == 11);

    // unpriced (placeholder) property: website requests refused, admin may still book
    let unpriced = make_property(
        &pool,
        PropOpts {
            nightly_price: 0,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        code(
            &create_booking(
                &pool,
                &stay(unpriced, "2030-07-01", "2030-07-03"),
                Source::Website,
                false,
                now()
            )
            .await
            .unwrap_err()
        ),
        "RULE_VIOLATION"
    );
}

#[sqlx::test]
async fn exclusion_constraint_rejects_overlap_even_without_app_checks(pool: PgPool) {
    let p = make_property(&pool, PropOpts::default()).await;
    let ins = |r: &'static str, a: &'static str, b: &'static str, status: &'static str| {
        sqlx::query(
            "INSERT INTO bookings (reference, property_id, check_in, check_out, nights, guests, guest_name, guest_email, guest_phone, nightly_rate, subtotal, total_amount, deposit_amount, status)
             VALUES ($1,$2,$3::date,$4::date,2,1,'x','x@x.com','+8801700000000',1,2,2,2,$5)",
        )
        .bind(r)
        .bind(p)
        .bind(a)
        .bind(b)
        .bind(status)
    };
    ins("LS-RAW00001", "2030-07-01", "2030-07-03", "CONFIRMED")
        .execute(&pool)
        .await
        .unwrap();
    let err = ins("LS-RAW00002", "2030-07-02", "2030-07-04", "CONFIRMED")
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        lakeviewstay_api::error::sqlstate(&err).as_deref(),
        Some("23P01")
    );
    // pending may overlap (pending does not hold dates)
    ins(
        "LS-RAW00003",
        "2030-07-02",
        "2030-07-04",
        "PENDING_APPROVAL",
    )
    .execute(&pool)
    .await
    .unwrap();
    // and confirming that pending one via raw UPDATE is also rejected by the DB
    let err =
        sqlx::query("UPDATE bookings SET status = 'CONFIRMED' WHERE reference = 'LS-RAW00003'")
            .execute(&pool)
            .await
            .unwrap_err();
    assert_eq!(
        lakeviewstay_api::error::sqlstate(&err).as_deref(),
        Some("23P01")
    );
}
