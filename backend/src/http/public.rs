//! Public (unauthenticated) endpoints.

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::dto::*;
use super::util::{self, ApiJson, Errors};
use crate::booking::availability::{DateRange, unavailable_ranges};
use crate::booking::rules::{PriceQuote, StayRules, check_stay_rules, quote};
use crate::booking::service::{NewBooking, Source, create_booking};
use crate::calendar::sync::{build_property_export, refresh_stale};
use crate::dates::{add_days, parse_tz, today_in};
use crate::error::{AppError, AppResult};
use crate::security::enforce;
use crate::state::AppState;

#[derive(Serialize, ToSchema)]
pub struct Health {
    pub status: &'static str,
    pub database: bool,
}

#[utoipa::path(get, path = "/healthz", tag = "system", responses((status = 200, body = Health), (status = 503, body = Health)))]
pub async fn health(State(s): State<AppState>) -> (StatusCode, Json<Health>) {
    let ok = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&s.pool)
        .await
        .is_ok();
    (
        if ok {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        },
        Json(Health {
            status: if ok { "ok" } else { "degraded" },
            database: ok,
        }),
    )
}

#[utoipa::path(get, path = "/api/settings", tag = "public", responses((status = 200, body = PublicSettings)))]
pub async fn settings(State(s): State<AppState>) -> AppResult<Json<PublicSettings>> {
    Ok(Json(
        sqlx::query_as("SELECT business_name, phone, whatsapp, email, address, facebook_url, instagram_url FROM site_settings WHERE id = 1")
            .fetch_one(&s.pool)
            .await?,
    ))
}

#[derive(Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    pub check_in: Option<String>,
    pub check_out: Option<String>,
    pub guests: Option<i32>,
    pub bedrooms: Option<i32>,
    /// Comma-separated amenity keys; all must be present
    pub amenities: Option<String>,
    /// recommended | price-asc | price-desc | guests
    pub sort: Option<String>,
    pub available_only: Option<bool>,
    pub featured: Option<bool>,
    pub limit: Option<i64>,
}

#[utoipa::path(get, path = "/api/properties", tag = "public", params(ListQuery), responses((status = 200, body = Vec<PublicProperty>)))]
pub async fn list_properties(
    State(s): State<AppState>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<PublicProperty>>> {
    let amenity_keys: Vec<String> = q
        .amenities
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty() && a.len() <= 40)
        .take(10)
        .collect();
    let sort = q.sort.as_deref().unwrap_or("recommended");
    let limit = q.limit.unwrap_or(60).clamp(1, 100);
    let rows: Vec<PropertyRow> = sqlx::query_as(concat!(
        "SELECT ",
        crate::property_cols!(),
        " FROM properties p
          WHERE status = 'ACTIVE'
            AND ($1::int IS NULL OR max_guests >= $1)
            AND ($2::int IS NULL OR bedrooms >= $2)
            AND ($3::bool IS NULL OR NOT $3 OR is_featured)
            AND (cardinality($4::text[]) = 0 OR (
                 SELECT count(*) FROM property_amenities pa JOIN amenities a ON a.id = pa.amenity_id
                  WHERE pa.property_id = p.id AND a.key = ANY($4)) = cardinality($4::text[]))
          ORDER BY CASE WHEN $5 = 'price-asc' THEN nightly_price END ASC,
                   CASE WHEN $5 = 'price-desc' THEN nightly_price END DESC,
                   CASE WHEN $5 = 'guests' THEN max_guests END DESC,
                   is_featured DESC, sort_order, created_at
          LIMIT $6"
    ))
    .bind(q.guests.filter(|g| *g > 0))
    .bind(q.bedrooms.filter(|b| *b > 0))
    .bind(q.featured)
    .bind(&amenity_keys)
    .bind(sort)
    .bind(limit)
    .fetch_all(&s.pool)
    .await?;

    let dates = match (
        q.check_in.as_deref().map(|d| d.parse::<NaiveDate>()),
        q.check_out.as_deref().map(|d| d.parse::<NaiveDate>()),
    ) {
        (Some(Ok(a)), Some(Ok(b))) if b > a => Some((a, b)),
        _ => None,
    };
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let (mut images, mut amenities) = load_media(&s.pool, &ids).await?;
    let mut out = Vec::with_capacity(rows.len());
    let mut conn = s.pool.acquire().await?;
    for r in rows {
        let id = r.id;
        let mut p = PublicProperty::from_row(
            r,
            images.remove(&id).unwrap_or_default(),
            amenities.remove(&id).unwrap_or_default(),
        );
        if let Some((a, b)) = dates {
            p.available_for_dates = Some(unavailable_ranges(&mut conn, id, a, b).await?.is_empty());
        }
        if q.available_only == Some(true) && p.available_for_dates == Some(false) {
            continue;
        }
        out.push(p);
    }
    Ok(Json(out))
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PropertyDetail {
    #[serde(flatten)]
    pub property: PublicProperty,
    pub reviews: Vec<ReviewDto>,
    pub availability: AvailabilityDto,
}

async fn active_property(s: &AppState, slug: &str) -> AppResult<PropertyRow> {
    sqlx::query_as(concat!(
        "SELECT ",
        crate::property_cols!(),
        " FROM properties WHERE slug = $1 AND status = 'ACTIVE'"
    ))
    .bind(slug)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(|| AppError::not_found("Property"))
}

async fn availability_for(
    s: &AppState,
    id: Uuid,
    tz: &str,
    days: i64,
) -> AppResult<AvailabilityDto> {
    let today = today_in(parse_tz(tz), Utc::now());
    let mut conn = s.pool.acquire().await?;
    Ok(AvailabilityDto {
        today,
        unavailable: unavailable_ranges(&mut conn, id, today, add_days(today, days)).await?,
    })
}

#[utoipa::path(get, path = "/api/properties/{slug}", tag = "public", params(("slug" = String, Path)), responses((status = 200, body = PropertyDetail), (status = 404, body = crate::error::ErrorBody)))]
pub async fn get_property(
    State(s): State<AppState>,
    Path(slug): Path<String>,
) -> AppResult<Json<PropertyDetail>> {
    let row = active_property(&s, &slug).await?;
    let (id, tz) = (row.id, row.timezone.clone());
    let (mut images, mut amenities) = load_media(&s.pool, &[id]).await?;
    let reviews: Vec<ReviewDto> = sqlx::query_as(
        "SELECT r.id, r.guest_name, r.guest_origin, r.rating, r.comment, p.name AS property_name, r.created_at
           FROM reviews r LEFT JOIN properties p ON p.id = r.property_id
          WHERE r.is_published AND r.property_id = $1 ORDER BY r.created_at DESC LIMIT 12",
    )
    .bind(id)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(PropertyDetail {
        property: PublicProperty::from_row(
            row,
            images.remove(&id).unwrap_or_default(),
            amenities.remove(&id).unwrap_or_default(),
        ),
        reviews,
        availability: availability_for(&s, id, &tz, 400).await?,
    }))
}

#[utoipa::path(get, path = "/api/properties/{slug}/availability", tag = "public", params(("slug" = String, Path)), responses((status = 200, body = AvailabilityDto)))]
pub async fn get_availability(
    State(s): State<AppState>,
    Path(slug): Path<String>,
) -> AppResult<Json<AvailabilityDto>> {
    let row = active_property(&s, &slug).await?;
    Ok(Json(
        availability_for(&s, row.id, &row.timezone, 400).await?,
    ))
}

#[derive(Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct QuoteQuery {
    pub check_in: String,
    pub check_out: String,
    pub guests: Option<i32>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QuoteDto {
    pub available: bool,
    pub quote: PriceQuote,
    /// Paid after the host approves (20% for stays of 7+ nights, otherwise the full total)
    pub deposit_amount: i64,
    /// Paid at check-in
    pub balance_amount: i64,
}

/// Authoritative price + availability for a stay (no booking is created).
#[utoipa::path(get, path = "/api/properties/{slug}/quote", tag = "public", params(("slug" = String, Path), QuoteQuery), responses((status = 200, body = QuoteDto), (status = 422, body = crate::error::ErrorBody)))]
pub async fn get_quote(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<QuoteQuery>,
) -> AppResult<Json<QuoteDto>> {
    let row = active_property(&s, &slug).await?;
    let mut e = Errors::default();
    let a = util::date(&mut e, "checkIn", &q.check_in);
    let b = util::date(&mut e, "checkOut", &q.check_out);
    e.finish()?;
    let (a, b) = (a.unwrap(), b.unwrap());
    let today = today_in(parse_tz(&row.timezone), Utc::now());
    let rules = StayRules {
        min_nights: row.min_nights,
        max_nights: row.max_nights,
        max_guests: row.max_guests,
    };
    if let Some(v) = check_stay_rules(rules, a, b, q.guests.unwrap_or(1), today, false) {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "RULE_VIOLATION",
            v.message,
        )
        .with_field(v.field));
    }
    let quote = quote(row.nightly_price, row.cleaning_fee, a, b)
        .ok_or_else(|| AppError::bad_request("Invalid dates"))?;
    let mut conn = s.pool.acquire().await?;
    let available = unavailable_ranges(&mut conn, row.id, a, b)
        .await?
        .is_empty();
    let (deposit_amount, balance_amount) =
        crate::booking::service::split_deposit(quote.total, quote.nights as i32);
    Ok(Json(QuoteDto {
        available,
        quote,
        deposit_amount,
        balance_amount,
    }))
}

#[utoipa::path(get, path = "/api/amenities", tag = "public", responses((status = 200, body = Vec<AmenityDto>)))]
pub async fn amenities(State(s): State<AppState>) -> AppResult<Json<Vec<AmenityDto>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT a.id, a.key, a.name, a.icon, a.category FROM amenities a
              WHERE EXISTS (SELECT 1 FROM property_amenities pa JOIN properties p ON p.id = pa.property_id WHERE pa.amenity_id = a.id AND p.status = 'ACTIVE')
              ORDER BY a.sort_order, a.name",
        )
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[utoipa::path(get, path = "/api/reviews", tag = "public", responses((status = 200, body = Vec<ReviewDto>)))]
pub async fn reviews(State(s): State<AppState>) -> AppResult<Json<Vec<ReviewDto>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT r.id, r.guest_name, r.guest_origin, r.rating, r.comment, p.name AS property_name, r.created_at
               FROM reviews r LEFT JOIN properties p ON p.id = r.property_id WHERE r.is_published ORDER BY r.created_at DESC LIMIT 12",
        )
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookingRequestBody {
    pub property_id: Uuid,
    /// YYYY-MM-DD
    pub check_in: String,
    /// YYYY-MM-DD (checkout day, exclusive)
    pub check_out: String,
    pub guests: i32,
    pub guest_name: String,
    pub guest_email: String,
    pub guest_phone: String,
    pub guest_message: Option<String>,
    /// Permanent home address
    #[serde(default)]
    pub home_address: String,
    #[serde(default)]
    pub emergency_name: String,
    #[serde(default)]
    pub emergency_phone: String,
    /// Names of the other adults staying (children can be left out)
    #[serde(default)]
    pub other_adults: Vec<String>,
    /// Photo of NID / passport / driving licence: base64 or a `data:image/...;base64,` URL (max 5 MB)
    #[serde(default)]
    pub id_photo: String,
    /// Must be true: house rules + liability for damage (see `GET /api/booking-terms`)
    #[serde(default)]
    pub accept_terms: bool,
    /// Honeypot — must be empty
    pub website: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookingCreated {
    pub reference: String,
    pub status: String,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub nights: i32,
    pub guests: i32,
    pub total_amount: i64,
    pub currency: String,
    /// Paid after approval
    pub deposit_amount: i64,
    /// Paid at check-in
    pub balance_amount: i64,
}

/// Submit a booking request (PENDING until an administrator confirms).
#[utoipa::path(post, path = "/api/bookings", tag = "public", request_body = BookingRequestBody,
    responses((status = 201, body = BookingCreated), (status = 409, description = "Dates unavailable; `data.unavailable` holds fresh ranges", body = crate::error::ErrorBody),
              (status = 422, body = crate::error::ErrorBody), (status = 429, body = crate::error::ErrorBody)))]
pub async fn request_booking(
    State(s): State<AppState>,
    account: Option<crate::guest::GuestUser>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<BookingRequestBody>,
) -> AppResult<Response> {
    let ip = util::ip(&headers, &s);
    if let Some(ip) = &ip {
        enforce(
            &s.pool,
            &format!("booking:ip:{ip}"),
            6,
            600,
            "Too many requests from your network. Please wait a few minutes and try again.",
        )
        .await?;
    }

    let mut e = Errors::default();
    let check_in = util::date(&mut e, "checkIn", &body.check_in);
    let check_out = util::date(&mut e, "checkOut", &body.check_out);
    if let (Some(a), Some(b)) = (check_in, check_out)
        && b <= a
    {
        e.add("checkOut", "Check-out must be after check-in");
    }
    util::int_range(&mut e, "guests", body.guests as i64, 1, 50);
    let guest_name = util::text(&mut e, "guestName", &body.guest_name, 2, 120);
    // Signed-in guests book under their verified account email, so it shows in their account.
    let guest_email = match &account {
        Some(g) => g.email.clone(),
        None => util::email(&mut e, "guestEmail", &body.guest_email),
    };
    let guest_phone = util::phone(&mut e, "guestPhone", &body.guest_phone);
    let guest_message = util::opt_text(&mut e, "guestMessage", &body.guest_message, 2000);
    let home_address = util::text(&mut e, "homeAddress", &body.home_address, 8, 300);
    let emergency_name = util::text(&mut e, "emergencyName", &body.emergency_name, 2, 120);
    let emergency_phone = util::phone(&mut e, "emergencyPhone", &body.emergency_phone);
    if body.other_adults.len() > 49 {
        e.add("otherAdults", "Too many names");
    }
    let mut other_adults = vec![];
    for (i, n) in body.other_adults.iter().take(49).enumerate() {
        let n = util::clean(n);
        if n.is_empty() {
            continue;
        }
        if n.chars().count() < 2 || n.chars().count() > 120 {
            e.add(
                &format!("otherAdults.{i}"),
                "Enter a full name (2–120 characters)",
            );
        }
        other_adults.push(n);
    }
    if other_adults.len() as i32 > body.guests - 1 {
        e.add("otherAdults", "More names than guests");
    }
    if !body.accept_terms {
        e.add(
            "acceptTerms",
            "Please read and accept the house rules and damage policy",
        );
    }
    if body.website.as_deref().is_some_and(|w| !w.is_empty()) {
        return Err(AppError::bad_request("Invalid submission"));
    }
    // Decode the photo only once everything cheap has passed.
    let id_photo = if e.is_empty() {
        match crate::booking::details::decode_id_photo(&body.id_photo) {
            Ok(p) => Some(p),
            Err(msg) => {
                e.add("idPhoto", msg);
                None
            }
        }
    } else {
        if body.id_photo.trim().is_empty() {
            e.add(
                "idPhoto",
                "Please add a photo of your NID, passport or driving licence",
            );
        }
        None
    };
    e.finish()?;
    enforce(
        &s.pool,
        &format!("booking:email:{guest_email}"),
        5,
        3600,
        "You've sent several requests recently. We'll be in touch — or contact us directly.",
    )
    .await?;

    // Pull the latest Airbnb calendar if our copy is stale (bounded wait, best effort).
    refresh_stale(
        &s.pool,
        s.feeds.as_ref(),
        body.property_id,
        Duration::from_secs(30 * 60),
        Duration::from_secs(6),
    )
    .await;

    let input = NewBooking {
        property_id: body.property_id,
        check_in: check_in.unwrap(),
        check_out: check_out.unwrap(),
        guests: body.guests,
        guest_name,
        guest_email,
        guest_phone,
        guest_message,
        internal_notes: None,
        guest_id: account.as_ref().map(|g| g.id),
        details: id_photo.map(|(bytes, ct)| crate::booking::details::GuestDetails {
            home_address,
            emergency_name,
            emergency_phone,
            other_adults,
            id_photo: bytes,
            id_photo_type: ct,
        }),
    };
    let booking = match create_booking(&s.pool, &input, Source::Website, false, Utc::now()).await {
        Ok(b) => b,
        Err(err) if err.code() == Some("DATES_UNAVAILABLE") => {
            // Give the client fresh availability so the calendar can update.
            let tz: String = sqlx::query_scalar("SELECT timezone FROM properties WHERE id = $1")
                .bind(input.property_id)
                .fetch_one(&s.pool)
                .await?;
            let today = today_in(parse_tz(&tz), Utc::now());
            let mut conn = s.pool.acquire().await?;
            let fresh: Vec<DateRange> =
                unavailable_ranges(&mut conn, input.property_id, today, add_days(today, 400))
                    .await?;
            return Err(AppError::new(StatusCode::CONFLICT, "DATES_UNAVAILABLE", "Sorry, some of those dates are no longer available. Please choose different dates.")
                .with_field("checkIn")
                .with_data(serde_json::json!({ "unavailable": fresh })));
        }
        Err(e) => return Err(e),
    };

    crate::security::audit(
        &s.pool,
        None,
        "booking.requested",
        "Booking",
        Some(booking.id.to_string()),
        Some(serde_json::json!({"reference": booking.reference})),
        ip.as_deref(),
    )
    .await;
    let (pool, mailer, b2) = (s.pool.clone(), s.mailer.clone(), booking.clone());
    tokio::spawn(async move { crate::notify::booking_requested(&mailer, &pool, &b2).await });

    Ok((
        StatusCode::CREATED,
        Json(BookingCreated {
            reference: booking.reference,
            status: booking.status,
            check_in: booking.check_in,
            check_out: booking.check_out,
            nights: booking.nights,
            guests: booking.guests,
            total_amount: booking.total_amount,
            currency: booking.currency,
            deposit_amount: booking.deposit_amount,
            balance_amount: booking.balance_amount,
        }),
    )
        .into_response())
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookingTerms {
    /// The statement guests tick (saved word-for-word with each request)
    pub text: String,
    pub keep_id_days_after_stay: i32,
    pub keep_id_days_if_cancelled: i32,
}

/// The agreement shown on the booking form, and how long ID photos are kept.
#[utoipa::path(get, path = "/api/booking-terms", tag = "public", responses((status = 200, body = BookingTerms)))]
pub async fn booking_terms() -> Json<BookingTerms> {
    use crate::booking::details::*;
    Json(BookingTerms {
        text: TERMS_TEXT.into(),
        keep_id_days_after_stay: KEEP_ID_DAYS_AFTER_STAY,
        keep_id_days_if_cancelled: KEEP_ID_DAYS_IF_CANCELLED,
    })
}

#[derive(Deserialize, ToSchema)]
pub struct LookupBody {
    pub reference: String,
    pub email: String,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct BookingStatusDto {
    pub reference: String,
    pub status: String,
    pub payment_status: String,
    pub property_name: String,
    pub property_slug: String,
    pub check_in: NaiveDate,
    pub check_out: NaiveDate,
    pub nights: i32,
    pub guests: i32,
    pub total_amount: i64,
    pub currency: String,
}

/// Guest status lookup: requires reference AND email (prevents enumeration).
#[utoipa::path(post, path = "/api/bookings/lookup", tag = "public", request_body = LookupBody, responses((status = 200, body = BookingStatusDto), (status = 404, body = crate::error::ErrorBody)))]
pub async fn lookup_booking(
    State(s): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<LookupBody>,
) -> AppResult<Json<BookingStatusDto>> {
    let ip = util::ip(&headers, &s);
    if let Some(ip) = &ip {
        enforce(
            &s.pool,
            &format!("lookup:ip:{ip}"),
            20,
            600,
            "Too many attempts. Please wait a few minutes.",
        )
        .await?;
    }
    let reference = body.reference.trim().to_uppercase();
    let email = body.email.trim().to_lowercase();
    if reference.is_empty() || email.is_empty() || reference.len() > 20 || email.len() > 200 {
        return Err(AppError::bad_request(
            "Enter your booking reference and email.",
        ));
    }
    sqlx::query_as(
        "SELECT b.reference, b.status, b.payment_status, p.name AS property_name, p.slug AS property_slug, b.check_in, b.check_out, b.nights, b.guests, b.total_amount, b.currency
           FROM bookings b JOIN properties p ON p.id = b.property_id WHERE b.reference = $1 AND b.guest_email = $2",
    )
    .bind(reference)
    .bind(email)
    .fetch_optional(&s.pool)
    .await?
    .map(Json)
    .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "NOT_FOUND", "We couldn't find a booking with that reference and email."))
}

/// iCal export for one property (import this URL into Airbnb). Token is secret.
#[utoipa::path(get, path = "/api/ical/{token}", tag = "calendar", params(("token" = String, Path, description = "Export token, optionally ending in .ics")), responses((status = 200, content_type = "text/calendar", body = String), (status = 404)))]
pub async fn ical_export(
    State(s): State<AppState>,
    Path(token): Path<String>,
) -> AppResult<Response> {
    let token = token.strip_suffix(".ics").unwrap_or(&token);
    if token.len() > 100 {
        return Err(AppError::not_found("Calendar"));
    }
    let ics = build_property_export(&s.pool, token)
        .await?
        .ok_or_else(|| AppError::not_found("Calendar"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_DISPOSITION,
                "inline; filename=\"lakeviewstay.ics\"",
            ),
        ],
        ics,
    )
        .into_response())
}

/// Property photo bytes (immutable; a new upload gets a new id).
#[utoipa::path(get, path = "/api/images/{id}", tag = "public", params(("id" = Uuid, Path)), responses((status = 200, content_type = "image/*", body = Vec<u8>), (status = 404)))]
pub async fn image(State(s): State<AppState>, Path(id): Path<Uuid>) -> AppResult<Response> {
    let row: Option<(String, Vec<u8>)> =
        sqlx::query_as("SELECT content_type, data FROM image_blobs WHERE image_id = $1")
            .bind(id)
            .fetch_optional(&s.pool)
            .await?;
    let (ct, data) = row.ok_or_else(|| AppError::not_found("Image"))?;
    Ok((
        [
            (header::CONTENT_TYPE, ct),
            (
                header::CACHE_CONTROL,
                "public, max-age=31536000, immutable".to_string(),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        data,
    )
        .into_response())
}
