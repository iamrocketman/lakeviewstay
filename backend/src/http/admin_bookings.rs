//! Admin: bookings, payments, calendar view, manual blocks.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::util::{self, ApiJson, Errors};
use crate::auth::AdminUser;
use crate::booking::availability::lock_property_calendar;
use crate::booking::service::{self, Booking, NewBooking, Source};
use crate::error::{AppError, AppResult};
use crate::security::audit;
use crate::state::AppState;

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookingListItem {
    pub id: Uuid,
    pub reference: String,
    pub property_id: Uuid,
    pub property_name: String,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub nights: i32,
    pub guests: i32,
    pub guest_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub total_amount: i64,
    pub status: String,
    pub payment_status: String,
    pub source: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Page<T: ToSchema> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

#[derive(Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct BookingQuery {
    /// Search reference, guest name, email or phone
    pub q: Option<String>,
    pub status: Option<String>,
    pub property_id: Option<Uuid>,
    /// upcoming | past | all (default all)
    pub when: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[utoipa::path(get, path = "/api/admin/bookings", tag = "admin", operation_id = "admin_booking_list", params(BookingQuery), responses((status = 200, body = Page<BookingListItem>)))]
pub async fn list(
    State(s): State<AppState>,
    _u: AdminUser,
    Query(q): Query<BookingQuery>,
) -> AppResult<Json<Page<BookingListItem>>> {
    let per_page = q.per_page.unwrap_or(25).clamp(5, 100);
    let page = q.page.unwrap_or(1).max(1);
    let search =
        q.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                format!(
                    "%{}%",
                    s.replace('\\', "\\\\")
                        .replace('%', "\\%")
                        .replace('_', "\\_")
                )
            });
    let status = q
        .status
        .as_deref()
        .filter(|s| crate::booking::flow::ALL_STATUSES.contains(s));
    let when = q.when.as_deref().unwrap_or("all");
    let today = crate::dates::today_in(crate::dates::DEFAULT_TZ, Utc::now());
    let items: Vec<BookingListItem> = sqlx::query_as(
        "SELECT b.id, b.reference, b.property_id, p.name AS property_name, b.check_in, b.check_out, b.nights, b.guests, b.guest_name, b.guest_email,
                b.guest_phone, b.total_amount, b.status, b.payment_status, b.source, b.created_at
           FROM bookings b JOIN properties p ON p.id = b.property_id
          WHERE ($1::text IS NULL OR b.reference ILIKE $1 OR b.guest_name ILIKE $1 OR b.guest_email ILIKE $1 OR b.guest_phone ILIKE $1)
            AND ($2::text IS NULL OR b.status = $2)
            AND ($3::uuid IS NULL OR b.property_id = $3)
            AND ($4 = 'all' OR ($4 = 'upcoming' AND b.check_out >= $5) OR ($4 = 'past' AND b.check_out < $5))
          ORDER BY CASE b.status WHEN 'PENDING_APPROVAL' THEN 0 WHEN 'PAYMENT_SUBMITTED' THEN 1 WHEN 'AWAITING_PAYMENT' THEN 2 ELSE 3 END,
                   b.check_in DESC, b.created_at DESC
          LIMIT $6 OFFSET $7",
    )
    .bind(&search)
    .bind(status)
    .bind(q.property_id)
    .bind(when)
    .bind(today)
    .bind(per_page)
    .bind((page - 1) * per_page)
    .fetch_all(&s.pool)
    .await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bookings b
          WHERE ($1::text IS NULL OR b.reference ILIKE $1 OR b.guest_name ILIKE $1 OR b.guest_email ILIKE $1 OR b.guest_phone ILIKE $1)
            AND ($2::text IS NULL OR b.status = $2)
            AND ($3::uuid IS NULL OR b.property_id = $3)
            AND ($4 = 'all' OR ($4 = 'upcoming' AND b.check_out >= $5) OR ($4 = 'past' AND b.check_out < $5))",
    )
    .bind(&search)
    .bind(status)
    .bind(q.property_id)
    .bind(when)
    .bind(today)
    .fetch_one(&s.pool)
    .await?;
    Ok(Json(Page {
        items,
        total,
        page,
        per_page,
    }))
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaymentDto {
    pub id: Uuid,
    pub amount: i64,
    pub currency: String,
    pub method: String,
    pub status: String,
    pub provider: Option<String>,
    pub provider_ref: Option<String>,
    pub paid_at: Option<DateTime<Utc>>,
    pub notes: Option<String>,
    pub created_at: DateTime<Utc>,
    /// DEPOSIT | BALANCE | OTHER
    pub kind: String,
    /// bKash/Nagad transaction id given by the guest
    pub trx_id: Option<String>,
    pub sender_number: Option<String>,
    /// SUBMITTED (by guest, not yet checked) | VERIFIED | REJECTED
    pub review: String,
    pub verified_at: Option<DateTime<Utc>>,
}

#[macro_export]
macro_rules! payment_cols {
    () => {
        "id, amount, currency, method, status, provider, provider_ref, paid_at, notes, created_at, kind, trx_id, sender_number, review, verified_at"
    };
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookingAuditEntry {
    pub action: String,
    /// Who did it: an admin's email, or empty for the guest / the system
    pub actor: Option<String>,
    pub details: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookingDetail {
    pub booking: Booking,
    pub property_name: String,
    pub property_slug: String,
    pub payments: Vec<PaymentDto>,
    pub amount_paid: i64,
    /// Other bookings/blocks/external events overlapping this one (for PENDING review)
    pub conflicts: Vec<crate::booking::availability::Conflict>,
    /// Other PENDING requests for overlapping dates
    pub overlapping_pending: Vec<String>,
    /// What the guest gave with a website request (absent for manual bookings and older requests)
    pub guest_details: Option<GuestDetailsDto>,
    /// Every recorded change to this booking, newest first
    pub audit_log: Vec<BookingAuditEntry>,
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GuestDetailsDto {
    pub home_address: String,
    pub emergency_name: String,
    pub emergency_phone: String,
    pub other_adults: Vec<String>,
    pub terms_text: String,
    pub terms_accepted_at: DateTime<Utc>,
    /// The photo itself is at `GET /api/admin/bookings/{id}/id-photo`
    pub has_id_photo: bool,
    pub id_photo_purged_at: Option<DateTime<Utc>>,
}

async fn load(s: &AppState, id: Uuid) -> AppResult<Booking> {
    sqlx::query_as(concat!(
        "SELECT ",
        crate::booking_cols!(),
        " FROM bookings WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(|| AppError::not_found("Booking"))
}

#[utoipa::path(get, path = "/api/admin/bookings/{id}", tag = "admin", operation_id = "admin_booking_detail", params(("id" = Uuid, Path)), responses((status = 200, body = BookingDetail)))]
pub async fn detail(
    State(s): State<AppState>,
    _u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<BookingDetail>> {
    let b = load(&s, id).await?;
    let (property_name, property_slug): (String, String) =
        sqlx::query_as("SELECT name, slug FROM properties WHERE id = $1")
            .bind(b.property_id)
            .fetch_one(&s.pool)
            .await?;
    let payments: Vec<PaymentDto> = sqlx::query_as(concat!(
        "SELECT ",
        crate::payment_cols!(),
        " FROM payments WHERE booking_id = $1 ORDER BY created_at"
    ))
    .bind(id)
    .fetch_all(&s.pool)
    .await?;
    // Only money the host has verified counts as received.
    let amount_paid = payments
        .iter()
        .filter(|p| p.review == "VERIFIED")
        .map(|p| p.amount)
        .sum();
    let audit_log: Vec<BookingAuditEntry> = sqlx::query_as(
        "SELECT a.action, u.email AS actor, a.details, a.created_at
           FROM audit_logs a LEFT JOIN users u ON u.id = a.user_id
          WHERE a.entity_type = 'Booking' AND a.entity_id = $1 ORDER BY a.created_at DESC LIMIT 100",
    )
    .bind(id.to_string())
    .fetch_all(&s.pool)
    .await?;
    let mut conn = s.pool.acquire().await?;
    let conflicts = if ["CANCELLED", "REJECTED", "COMPLETED"].contains(&b.status.as_str()) {
        vec![]
    } else {
        crate::booking::availability::find_conflicts(
            &mut conn,
            b.property_id,
            b.check_in,
            b.check_out,
            Some(b.id),
        )
        .await?
    };
    let overlapping_pending: Vec<String> = sqlx::query_scalar(
        "SELECT reference FROM bookings WHERE property_id = $1 AND id <> $2 AND status = 'PENDING_APPROVAL' AND check_in < $4 AND check_out > $3",
    )
    .bind(b.property_id)
    .bind(b.id)
    .bind(b.check_in)
    .bind(b.check_out)
    .fetch_all(&s.pool)
    .await?;
    let guest_details: Option<GuestDetailsDto> = sqlx::query_as(
        "SELECT home_address, emergency_name, emergency_phone, other_adults, terms_text, terms_accepted_at,
                id_photo IS NOT NULL AS has_id_photo, id_photo_purged_at
           FROM booking_guest_details WHERE booking_id = $1",
    )
    .bind(b.id)
    .fetch_optional(&s.pool)
    .await?;
    Ok(Json(BookingDetail {
        booking: b,
        property_name,
        property_slug,
        payments,
        amount_paid,
        conflicts,
        overlapping_pending,
        guest_details,
        audit_log,
    }))
}

/// The guest's ID photo. Private: never cached, and every view is written to the audit log.
#[utoipa::path(get, path = "/api/admin/bookings/{id}/id-photo", tag = "admin", params(("id" = Uuid, Path)),
    responses((status = 200, content_type = "image/jpeg", body = Vec<u8>), (status = 404, body = crate::error::ErrorBody)))]
pub async fn id_photo(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    headers: axum::http::HeaderMap,
) -> AppResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let row: Option<(Vec<u8>, String)> =
        sqlx::query_as("SELECT id_photo, id_photo_type FROM booking_guest_details WHERE booking_id = $1 AND id_photo IS NOT NULL")
            .bind(id)
            .fetch_optional(&s.pool)
            .await?;
    let (bytes, ct) = row.ok_or_else(|| AppError::not_found("ID photo"))?;
    let ip = super::util::ip(&headers, &s);
    crate::security::audit(
        &s.pool,
        Some(u.id),
        "booking.id_photo_viewed",
        "Booking",
        Some(id.to_string()),
        None,
        ip.as_deref(),
    )
    .await;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, ct),
            (
                axum::http::header::CACHE_CONTROL,
                "private, no-store".to_string(),
            ),
            (
                axum::http::header::X_CONTENT_TYPE_OPTIONS,
                "nosniff".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "inline; filename=\"guest-id\"".to_string(),
            ),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminBookingBody {
    pub property_id: Uuid,
    pub check_in: String,
    pub check_out: String,
    pub guests: i32,
    pub guest_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub internal_notes: Option<String>,
}

/// Create a CONFIRMED booking (e.g. taken by phone). Same locking & checks as guest requests.
#[utoipa::path(post, path = "/api/admin/bookings", tag = "admin", operation_id = "admin_booking_create", request_body = AdminBookingBody, responses((status = 201, body = Booking), (status = 409, body = crate::error::ErrorBody)))]
pub async fn create(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(body): ApiJson<AdminBookingBody>,
) -> AppResult<(StatusCode, Json<Booking>)> {
    let mut e = Errors::default();
    let a = util::date(&mut e, "checkIn", &body.check_in);
    let b = util::date(&mut e, "checkOut", &body.check_out);
    util::int_range(&mut e, "guests", body.guests as i64, 1, 50);
    let input = NewBooking {
        property_id: body.property_id,
        check_in: a.unwrap_or_default(),
        check_out: b.unwrap_or_default(),
        guests: body.guests,
        guest_name: util::text(&mut e, "guestName", &body.guest_name, 2, 120),
        guest_email: util::email(&mut e, "guestEmail", &body.guest_email),
        guest_phone: util::phone(&mut e, "guestPhone", &body.guest_phone),
        guest_message: None,
        internal_notes: util::opt_text(&mut e, "internalNotes", &body.internal_notes, 4000),
        guest_id: None,
        details: None,
    };
    e.finish()?;
    let booking = service::create_booking(&s.pool, &input, Source::Admin, true, Utc::now()).await?;
    audit(
        &s.pool,
        Some(u.id),
        "booking.created_by_admin",
        "Booking",
        Some(booking.id.to_string()),
        Some(serde_json::json!({"reference": booking.reference})),
        None,
    )
    .await;
    Ok((StatusCode::CREATED, Json(booking)))
}

#[derive(Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct NotifyFlag {
    /// Send the guest an email (default true)
    pub notify: Option<bool>,
    pub reason: Option<String>,
}

#[utoipa::path(post, path = "/api/admin/bookings/{id}/confirm", tag = "admin", params(("id" = Uuid, Path)), request_body = NotifyFlag,
    responses((status = 200, body = Booking), (status = 409, description = "Conflict: dates no longer available or wrong state", body = crate::error::ErrorBody)))]
pub async fn confirm(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(flag): ApiJson<NotifyFlag>,
) -> AppResult<Json<Booking>> {
    // Refresh external calendars first (best effort) so a just-made Airbnb booking is seen.
    let pid: Option<Uuid> = sqlx::query_scalar("SELECT property_id FROM bookings WHERE id = $1")
        .bind(id)
        .fetch_optional(&s.pool)
        .await?;
    if let Some(pid) = pid {
        crate::calendar::sync::refresh_stale(
            &s.pool,
            s.feeds.as_ref(),
            pid,
            std::time::Duration::from_secs(5 * 60),
            std::time::Duration::from_secs(8),
        )
        .await;
    }
    let b = crate::booking::flow::confirm_without_payment(&s.pool, id).await?;
    audit(
        &s.pool,
        Some(u.id),
        "booking.confirmed_without_payment",
        "Booking",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    if flag.notify.unwrap_or(true) {
        let (pool, m, b2) = (s.pool.clone(), s.mailer.clone(), b.clone());
        tokio::spawn(async move { crate::notify::booking_confirmed(&m, &pool, &b2).await });
    }
    Ok(Json(b))
}

#[utoipa::path(post, path = "/api/admin/bookings/{id}/cancel", tag = "admin", params(("id" = Uuid, Path)), request_body = NotifyFlag, responses((status = 200, body = Booking)))]
pub async fn cancel(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(flag): ApiJson<NotifyFlag>,
) -> AppResult<Json<Booking>> {
    let f = flag;
    let reason = f
        .reason
        .map(|r| util::clean(&r).chars().take(500).collect());
    let b = crate::booking::flow::cancel(&s.pool, id, reason).await?;
    audit(
        &s.pool,
        Some(u.id),
        "booking.cancelled",
        "Booking",
        Some(id.to_string()),
        Some(serde_json::json!({"reason": b.cancel_reason})),
        None,
    )
    .await;
    if f.notify.unwrap_or(true) {
        let (pool, m, b2) = (s.pool.clone(), s.mailer.clone(), b.clone());
        tokio::spawn(async move { crate::notify::booking_cancelled(&m, &pool, &b2).await });
    }
    Ok(Json(b))
}

#[utoipa::path(post, path = "/api/admin/bookings/{id}/complete", tag = "admin", params(("id" = Uuid, Path)), responses((status = 200, body = Booking)))]
pub async fn complete(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Booking>> {
    let b = service::complete_booking(&s.pool, id, Utc::now()).await?;
    audit(
        &s.pool,
        Some(u.id),
        "booking.completed",
        "Booking",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(Json(b))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookingPatch {
    pub guest_name: Option<String>,
    pub guest_email: Option<String>,
    pub guest_phone: Option<String>,
    pub guests: Option<i32>,
    pub internal_notes: Option<String>,
    /// UNPAID | PARTIALLY_PAID | PAID | REFUNDED
    pub payment_status: Option<String>,
}

/// Update guest details, notes or payment status (dates are changed by cancel + rebook).
#[utoipa::path(patch, path = "/api/admin/bookings/{id}", tag = "admin", operation_id = "admin_booking_update", params(("id" = Uuid, Path)), request_body = BookingPatch, responses((status = 200, body = Booking)))]
pub async fn update(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(p): ApiJson<BookingPatch>,
) -> AppResult<Json<Booking>> {
    let cur = load(&s, id).await?;
    let mut e = Errors::default();
    let name = p
        .guest_name
        .as_deref()
        .map(|v| util::text(&mut e, "guestName", v, 2, 120));
    let email = p
        .guest_email
        .as_deref()
        .map(|v| util::email(&mut e, "guestEmail", v));
    let phone = p
        .guest_phone
        .as_deref()
        .map(|v| util::phone(&mut e, "guestPhone", v));
    let notes = p
        .internal_notes
        .as_deref()
        .map(|v| util::text(&mut e, "internalNotes", v, 0, 4000));
    if let Some(g) = p.guests {
        let max: i32 = sqlx::query_scalar("SELECT max_guests FROM properties WHERE id = $1")
            .bind(cur.property_id)
            .fetch_one(&s.pool)
            .await?;
        util::int_range(&mut e, "guests", g as i64, 1, max as i64);
    }
    if let Some(ps) = p.payment_status.as_deref()
        && !["UNPAID", "PARTIALLY_PAID", "PAID", "REFUNDED"].contains(&ps)
    {
        e.add("paymentStatus", "Invalid payment status");
    }
    e.finish()?;
    let b: Booking = sqlx::query_as(concat!(
        "UPDATE bookings SET guest_name = COALESCE($2, guest_name), guest_email = COALESCE($3, guest_email), guest_phone = COALESCE($4, guest_phone),
             guests = COALESCE($5, guests), internal_notes = COALESCE($6, internal_notes), payment_status = COALESCE($7, payment_status)
          WHERE id = $1 RETURNING ",
        crate::booking_cols!()
    ))
    .bind(id)
    .bind(name)
    .bind(email)
    .bind(phone)
    .bind(p.guests)
    .bind(notes)
    .bind(p.payment_status)
    .fetch_one(&s.pool)
    .await?;
    audit(
        &s.pool,
        Some(u.id),
        "booking.updated",
        "Booking",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(Json(b))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaymentBody {
    pub amount: i64,
    /// CASH | BANK_TRANSFER | BKASH | NAGAD | CARD | OTHER
    pub method: String,
    pub notes: Option<String>,
    pub paid_at: Option<DateTime<Utc>>,
}

/// Record a manual payment; the booking's payment status is recalculated.
#[utoipa::path(post, path = "/api/admin/bookings/{id}/payments", tag = "admin", params(("id" = Uuid, Path)), request_body = PaymentBody, responses((status = 201, body = PaymentDto)))]
pub async fn add_payment(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(p): ApiJson<PaymentBody>,
) -> AppResult<(StatusCode, Json<PaymentDto>)> {
    let b = load(&s, id).await?;
    let mut e = Errors::default();
    if p.amount == 0 || p.amount.abs() > 100_000_000 {
        e.add("amount", "Enter a non-zero amount");
    }
    if !["CASH", "BANK_TRANSFER", "BKASH", "NAGAD", "CARD", "OTHER"].contains(&p.method.as_str()) {
        e.add("method", "Invalid method");
    }
    let notes = util::opt_text(&mut e, "notes", &p.notes, 1000);
    e.finish()?;
    let mut tx = s.pool.begin().await?;
    let pay: PaymentDto = sqlx::query_as(concat!(
        "INSERT INTO payments (booking_id, amount, method, status, paid_at, notes, kind, review, verified_at, verified_by)
         VALUES ($1, $2, $3, $4, COALESCE($5, now()), $6, 'OTHER', 'VERIFIED', now(), $7) RETURNING ",
        crate::payment_cols!()
    ))
    .bind(id)
    .bind(p.amount)
    .bind(&p.method)
    .bind(if p.amount < 0 { "REFUNDED" } else { "PAID" })
    .bind(p.paid_at)
    .bind(notes)
    .bind(u.id)
    .fetch_one(&mut *tx)
    .await?;
    let _ = &b;
    crate::booking::flow::recompute_payment_status(&mut tx, id).await?;
    tx.commit().await?;
    audit(
        &s.pool,
        Some(u.id),
        "payment.recorded",
        "Booking",
        Some(id.to_string()),
        Some(serde_json::json!({"amount": p.amount, "method": p.method})),
        None,
    )
    .await;
    Ok((StatusCode::CREATED, Json(pay)))
}

// ------------------------------------------------------------------ calendar view

#[derive(Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct CalendarQuery {
    pub property_id: Uuid,
    pub from: NaiveDate,
    /// exclusive
    pub to: NaiveDate,
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEntry {
    /// direct | pending | external | block
    pub kind: String,
    pub id: Uuid,
    pub start: NaiveDate,
    /// exclusive
    pub end: NaiveDate,
    pub label: String,
    pub reference: Option<String>,
}

/// All events for the admin calendar, typed by source.
#[utoipa::path(get, path = "/api/admin/calendar", tag = "admin", params(CalendarQuery), responses((status = 200, body = Vec<CalendarEntry>)))]
pub async fn calendar(
    State(s): State<AppState>,
    _u: AdminUser,
    Query(q): Query<CalendarQuery>,
) -> AppResult<Json<Vec<CalendarEntry>>> {
    if q.to <= q.from || (q.to - q.from).num_days() > 400 {
        return Err(AppError::bad_request("Invalid range (max 400 days)"));
    }
    Ok(Json(
        sqlx::query_as(
            "SELECT CASE WHEN status = 'PENDING_APPROVAL' THEN 'pending' ELSE 'direct' END AS kind, id, check_in AS start, check_out AS \"end\",
                    guest_name || ' (' || guests || ')' AS label, reference
               FROM bookings WHERE property_id = $1 AND status IN ('PENDING_APPROVAL','AWAITING_PAYMENT','PAYMENT_SUBMITTED','CONFIRMED','COMPLETED')
                AND NOT (status = 'AWAITING_PAYMENT' AND payment_expires_at < now()) AND check_in < $3 AND check_out > $2
             UNION ALL
             SELECT 'external', e.id, e.start_date, e.end_date, c.name || ': ' || COALESCE(NULLIF(e.summary, ''), 'Blocked'), NULL
               FROM external_calendar_events e JOIN external_calendars c ON c.id = e.calendar_id
              WHERE e.property_id = $1 AND c.is_active AND e.start_date < $3 AND e.end_date > $2
             UNION ALL
             SELECT 'block', id, start_date, end_date, COALESCE(NULLIF(reason, ''), 'Blocked'), NULL
               FROM blocked_dates WHERE property_id = $1 AND start_date < $3 AND end_date > $2
             ORDER BY 3",
        )
        .bind(q.property_id)
        .bind(q.from)
        .bind(q.to)
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlockBody {
    pub property_id: Uuid,
    pub start_date: String,
    /// exclusive
    pub end_date: String,
    pub reason: Option<String>,
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlockDto {
    pub id: Uuid,
    pub property_id: Uuid,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub reason: Option<String>,
}

/// Manually block dates. Blocks that overlap confirmed bookings are allowed (harmless) but
/// reported; they are exported to Airbnb.
#[utoipa::path(post, path = "/api/admin/blocks", tag = "admin", request_body = BlockBody, responses((status = 201, body = BlockDto)))]
pub async fn create_block(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<BlockBody>,
) -> AppResult<(StatusCode, Json<BlockDto>)> {
    let mut e = Errors::default();
    let a = util::date(&mut e, "startDate", &b.start_date);
    let z = util::date(&mut e, "endDate", &b.end_date);
    if let (Some(a), Some(z)) = (a, z) {
        if z <= a {
            e.add("endDate", "End must be after start");
        } else if (z - a).num_days() > 730 {
            e.add("endDate", "Range too long");
        }
    }
    let reason = util::opt_text(&mut e, "reason", &b.reason, 200);
    e.finish()?;
    let mut tx = s.pool.begin().await?;
    lock_property_calendar(&mut tx, b.property_id).await?;
    let block: BlockDto = sqlx::query_as(
        "INSERT INTO blocked_dates (property_id, start_date, end_date, reason, created_by_id) VALUES ($1,$2,$3,$4,$5)
         RETURNING id, property_id, start_date, end_date, reason",
    )
    .bind(b.property_id)
    .bind(a)
    .bind(z)
    .bind(reason)
    .bind(u.id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    audit(
        &s.pool,
        Some(u.id),
        "block.created",
        "Property",
        Some(b.property_id.to_string()),
        Some(serde_json::json!({"start": a, "end": z})),
        None,
    )
    .await;
    Ok((StatusCode::CREATED, Json(block)))
}

#[utoipa::path(delete, path = "/api/admin/blocks/{id}", tag = "admin", params(("id" = Uuid, Path)), responses((status = 204)))]
pub async fn delete_block(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let r = sqlx::query("DELETE FROM blocked_dates WHERE id = $1")
        .bind(id)
        .execute(&s.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::not_found("Block"));
    }
    audit(
        &s.pool,
        Some(u.id),
        "block.deleted",
        "BlockedDate",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
