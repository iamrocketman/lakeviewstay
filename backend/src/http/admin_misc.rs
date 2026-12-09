//! Admin: dashboard, settings, reviews, audit log, users.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::admin_bookings::BookingListItem;
use super::util::{self, ApiJson, Errors};
use crate::auth::{AdminUser, hash_password};
use crate::dates::{DEFAULT_TZ, add_days, today_in};
use crate::error::{AppError, AppResult};
use crate::security::audit;
use crate::state::AppState;

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub today: NaiveDate,
    pub total_properties: i64,
    pub active_properties: i64,
    pub total_bookings: i64,
    pub pending_requests: i64,
    pub confirmed_upcoming: i64,
    pub upcoming_check_ins: Vec<BookingListItem>,
    pub upcoming_check_outs: Vec<BookingListItem>,
    pub recent_requests: Vec<BookingListItem>,
    /// Revenue (BDT) for the current month: nights falling in this month × nightly rate,
    /// plus cleaning fees of stays checking in this month. Confirmed + completed only.
    pub monthly_revenue: i64,
    /// Share (0–1) of property-nights this month occupied by confirmed direct bookings or imported reservations/blocks.
    pub occupancy_rate: f64,
    pub calendars_with_errors: i64,
    pub stale_calendars: i64,
    pub last_calendar_sync: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/admin/dashboard", tag = "admin", responses((status = 200, body = Dashboard)))]
pub async fn dashboard(State(s): State<AppState>, _u: AdminUser) -> AppResult<Json<Dashboard>> {
    let p = &s.pool;
    let today = today_in(DEFAULT_TZ, Utc::now());
    let week = add_days(today, 7);
    let month_start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let next_month = if today.month() == 12 {
        NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(today.year(), today.month() + 1, 1)
    }
    .unwrap();

    let (total_properties, active_properties): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE status = 'ACTIVE') FROM properties",
    )
    .fetch_one(p)
    .await?;
    let (total_bookings, pending_requests, confirmed_upcoming): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status NOT IN ('CANCELLED','REJECTED')), count(*) FILTER (WHERE status = 'PENDING_APPROVAL'),
                count(*) FILTER (WHERE status = 'CONFIRMED' AND check_out >= $1) FROM bookings",
    )
    .bind(today)
    .fetch_one(p)
    .await?;

    let upcoming_check_ins: Vec<BookingListItem> = sqlx::query_as(
        "SELECT b.id, b.reference, b.property_id, p.name AS property_name, b.check_in, b.check_out, b.nights, b.guests, b.guest_name, b.guest_email, b.guest_phone, b.total_amount, b.status, b.payment_status, b.source, b.created_at
           FROM bookings b JOIN properties p ON p.id = b.property_id
          WHERE b.status = 'CONFIRMED' AND b.check_in >= $1 AND b.check_in < $2 ORDER BY b.check_in LIMIT 20",
    )
    .bind(today)
    .bind(week)
    .fetch_all(p)
    .await?;
    let upcoming_check_outs: Vec<BookingListItem> = sqlx::query_as(
        "SELECT b.id, b.reference, b.property_id, p.name AS property_name, b.check_in, b.check_out, b.nights, b.guests, b.guest_name, b.guest_email, b.guest_phone, b.total_amount, b.status, b.payment_status, b.source, b.created_at
           FROM bookings b JOIN properties p ON p.id = b.property_id
          WHERE b.status IN ('CONFIRMED','COMPLETED') AND b.check_out >= $1 AND b.check_out < $2 ORDER BY b.check_out LIMIT 20",
    )
    .bind(today)
    .bind(week)
    .fetch_all(p)
    .await?;
    let recent_requests: Vec<BookingListItem> = sqlx::query_as(
        "SELECT b.id, b.reference, b.property_id, p.name AS property_name, b.check_in, b.check_out, b.nights, b.guests, b.guest_name, b.guest_email, b.guest_phone, b.total_amount, b.status, b.payment_status, b.source, b.created_at
           FROM bookings b JOIN properties p ON p.id = b.property_id
          WHERE b.status = 'PENDING_APPROVAL' ORDER BY b.created_at DESC LIMIT 10",
    )
    .fetch_all(p)
    .await?;

    let monthly_revenue: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(
                  nightly_rate * GREATEST(0, (LEAST(check_out, $2) - GREATEST(check_in, $1)))
                  + CASE WHEN check_in >= $1 AND check_in < $2 THEN cleaning_fee ELSE 0 END
                ), 0)::bigint
           FROM bookings WHERE status IN ('CONFIRMED','COMPLETED') AND check_in < $2 AND check_out > $1",
    )
    .bind(month_start)
    .bind(next_month)
    .fetch_one(p)
    .await?;

    // Distinct occupied property-nights this month (direct confirmed ∪ imported events; blocks excluded).
    let occupied: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT (x.property_id, d.day)) FROM (
             SELECT property_id, check_in AS s, check_out AS e FROM bookings WHERE status IN ('CONFIRMED','COMPLETED') AND check_in < $2 AND check_out > $1
             UNION ALL
             SELECT ev.property_id, ev.start_date, ev.end_date FROM external_calendar_events ev JOIN external_calendars c ON c.id = ev.calendar_id
              WHERE c.is_active AND ev.start_date < $2 AND ev.end_date > $1
           ) x
           JOIN properties p ON p.id = x.property_id AND p.status = 'ACTIVE'
           CROSS JOIN LATERAL generate_series(GREATEST(x.s, $1), LEAST(x.e, $2) - 1, interval '1 day') AS d(day)",
    )
    .bind(month_start)
    .bind(next_month)
    .fetch_one(p)
    .await?;
    let capacity = active_properties * (next_month - month_start).num_days();
    let occupancy_rate = if capacity > 0 {
        occupied as f64 / capacity as f64
    } else {
        0.0
    };

    let (calendars_with_errors, stale_calendars, last_calendar_sync): (i64, i64, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE last_error IS NOT NULL), count(*) FILTER (WHERE last_success_at IS NULL OR last_success_at < now() - interval '6 hours'),
                max(last_success_at) FROM external_calendars WHERE is_active",
    )
    .fetch_one(p)
    .await?;

    Ok(Json(Dashboard {
        today,
        total_properties,
        active_properties,
        total_bookings,
        pending_requests,
        confirmed_upcoming,
        upcoming_check_ins,
        upcoming_check_outs,
        recent_requests,
        monthly_revenue,
        occupancy_rate,
        calendars_with_errors,
        stale_calendars,
        last_calendar_sync,
    }))
}

// ------------------------------------------------------------------ settings

#[derive(Serialize, Deserialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDto {
    pub business_name: String,
    pub phone: String,
    pub whatsapp: String,
    pub email: String,
    pub address: String,
    pub facebook_url: String,
    pub instagram_url: String,
    pub notification_email: String,
    /// bKash number guests send money to (shown on the payment page)
    #[serde(default)]
    pub bkash_number: String,
    #[serde(default)]
    pub nagad_number: String,
    /// Extra payment note for guests, e.g. "Use Send Money and put your reference as the note"
    #[serde(default)]
    pub payment_instructions: String,
    /// Read only: the uploaded bKash QR as a `data:` URL (change it with PUT /api/admin/settings/bkash-qr)
    #[serde(default)]
    pub bkash_qr: Option<String>,
}

macro_rules! qr_sql {
    () => {
        "CASE WHEN bkash_qr IS NOT NULL THEN 'data:' || bkash_qr_type || ';base64,' || translate(encode(bkash_qr, 'base64'), E'\\n', '') END AS bkash_qr"
    };
}

#[utoipa::path(get, path = "/api/admin/settings", tag = "admin", responses((status = 200, body = SettingsDto)))]
pub async fn get_settings(
    State(s): State<AppState>,
    _u: AdminUser,
) -> AppResult<Json<SettingsDto>> {
    Ok(Json(
        sqlx::query_as(concat!("SELECT business_name, phone, whatsapp, email, address, facebook_url, instagram_url, notification_email, bkash_number, nagad_number, payment_instructions, ", qr_sql!(), " FROM site_settings WHERE id = 1"))
            .fetch_one(&s.pool)
            .await?,
    ))
}

fn https_or_empty(e: &mut Errors, field: &str, v: &str) -> String {
    let v = util::clean(v);
    if !v.is_empty()
        && (!v.starts_with("https://") || url::Url::parse(&v).is_err() || v.len() > 300)
    {
        e.add(field, "Enter a full https:// link");
    }
    v
}

#[utoipa::path(put, path = "/api/admin/settings", tag = "admin", request_body = SettingsDto, responses((status = 200, body = SettingsDto)))]
pub async fn put_settings(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<SettingsDto>,
) -> AppResult<Json<SettingsDto>> {
    u.require_admin()?;
    let mut e = Errors::default();
    let business_name = util::text(&mut e, "businessName", &b.business_name, 1, 100);
    let phone = util::text(&mut e, "phone", &b.phone, 0, 40);
    let whatsapp: String = b.whatsapp.chars().filter(|c| c.is_ascii_digit()).collect();
    if whatsapp.len() > 20 {
        e.add("whatsapp", "Too long");
    }
    let email = if b.email.trim().is_empty() {
        String::new()
    } else {
        util::email(&mut e, "email", &b.email)
    };
    let notification_email = if b.notification_email.trim().is_empty() {
        String::new()
    } else {
        util::email(&mut e, "notificationEmail", &b.notification_email)
    };
    let address = util::text(&mut e, "address", &b.address, 0, 300);
    let facebook_url = https_or_empty(&mut e, "facebookUrl", &b.facebook_url);
    let instagram_url = https_or_empty(&mut e, "instagramUrl", &b.instagram_url);
    let wallet = |e: &mut Errors, field: &str, v: &str| -> String {
        if v.trim().is_empty() {
            String::new()
        } else {
            util::phone(e, field, v)
        }
    };
    let bkash_number = wallet(&mut e, "bkashNumber", &b.bkash_number);
    let nagad_number = wallet(&mut e, "nagadNumber", &b.nagad_number);
    let payment_instructions = util::text(
        &mut e,
        "paymentInstructions",
        &b.payment_instructions,
        0,
        500,
    );
    e.finish()?;
    let r: SettingsDto = sqlx::query_as(concat!(
        "UPDATE site_settings SET business_name=$1, phone=$2, whatsapp=$3, email=$4, address=$5, facebook_url=$6, instagram_url=$7, notification_email=$8,
                bkash_number=$9, nagad_number=$10, payment_instructions=$11 WHERE id = 1
         RETURNING business_name, phone, whatsapp, email, address, facebook_url, instagram_url, notification_email, bkash_number, nagad_number, payment_instructions, ",
        qr_sql!()
    ))
    .bind(business_name).bind(phone).bind(whatsapp).bind(email).bind(address).bind(facebook_url).bind(instagram_url).bind(notification_email)
    .bind(bkash_number).bind(nagad_number).bind(payment_instructions)
    .fetch_one(&s.pool)
    .await?;
    audit(
        &s.pool,
        Some(u.id),
        "settings.updated",
        "SiteSettings",
        Some("1".into()),
        None,
        None,
    )
    .await;
    Ok(Json(r))
}

// ------------------------------------------------------------------ reviews

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminReview {
    pub id: Uuid,
    pub property_id: Option<Uuid>,
    pub property_name: Option<String>,
    pub guest_name: String,
    pub guest_origin: Option<String>,
    pub rating: i32,
    pub comment: String,
    pub is_published: bool,
    pub created_at: DateTime<Utc>,
}

#[utoipa::path(get, path = "/api/admin/reviews", tag = "admin", responses((status = 200, body = Vec<AdminReview>)))]
pub async fn list_reviews(
    State(s): State<AppState>,
    _u: AdminUser,
) -> AppResult<Json<Vec<AdminReview>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT r.id, r.property_id, p.name AS property_name, r.guest_name, r.guest_origin, r.rating, r.comment, r.is_published, r.created_at
               FROM reviews r LEFT JOIN properties p ON p.id = r.property_id ORDER BY r.created_at DESC",
        )
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewBody {
    pub property_id: Option<Uuid>,
    pub guest_name: String,
    pub guest_origin: Option<String>,
    pub rating: i32,
    pub comment: String,
    pub is_published: bool,
}

/// Add a genuine guest review (e.g. copied with permission). Only published reviews are shown.
#[utoipa::path(post, path = "/api/admin/reviews", tag = "admin", request_body = ReviewBody, responses((status = 201)))]
pub async fn create_review(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<ReviewBody>,
) -> AppResult<StatusCode> {
    let mut e = Errors::default();
    let name = util::text(&mut e, "guestName", &b.guest_name, 2, 80);
    let origin = util::opt_text(&mut e, "guestOrigin", &b.guest_origin, 80);
    let comment = util::text(&mut e, "comment", &b.comment, 5, 2000);
    util::int_range(&mut e, "rating", b.rating as i64, 1, 5);
    e.finish()?;
    sqlx::query("INSERT INTO reviews (property_id, guest_name, guest_origin, rating, comment, is_published) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(b.property_id).bind(name).bind(origin).bind(b.rating).bind(comment).bind(b.is_published)
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        "review.created",
        "Review",
        None,
        None,
        None,
    )
    .await;
    Ok(StatusCode::CREATED)
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPatch {
    pub is_published: bool,
}

#[utoipa::path(patch, path = "/api/admin/reviews/{id}", tag = "admin", params(("id" = Uuid, Path)), request_body = ReviewPatch, responses((status = 204)))]
pub async fn update_review(
    State(s): State<AppState>,
    _u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<ReviewPatch>,
) -> AppResult<StatusCode> {
    sqlx::query("UPDATE reviews SET is_published = $2 WHERE id = $1")
        .bind(id)
        .bind(b.is_published)
        .execute(&s.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/api/admin/reviews/{id}", tag = "admin", params(("id" = Uuid, Path)), responses((status = 204)))]
pub async fn delete_review(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    sqlx::query("DELETE FROM reviews WHERE id = $1")
        .bind(id)
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        "review.deleted",
        "Review",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ audit log

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditDto {
    pub id: Uuid,
    pub user_email: Option<String>,
    pub action: String,
    pub entity_type: String,
    pub entity_id: Option<String>,
    pub details: Option<serde_json::Value>,
    pub ip: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    pub entity_id: Option<String>,
    pub limit: Option<i64>,
}

#[utoipa::path(get, path = "/api/admin/audit-logs", tag = "admin", params(AuditQuery), responses((status = 200, body = Vec<AuditDto>)))]
pub async fn audit_logs(
    State(s): State<AppState>,
    u: AdminUser,
    Query(q): Query<AuditQuery>,
) -> AppResult<Json<Vec<AuditDto>>> {
    u.require_admin()?;
    Ok(Json(
        sqlx::query_as(
            "SELECT a.id, u.email AS user_email, a.action, a.entity_type, a.entity_id, a.details, a.ip, a.created_at
               FROM audit_logs a LEFT JOIN users u ON u.id = a.user_id
              WHERE ($1::text IS NULL OR a.entity_id = $1) ORDER BY a.created_at DESC LIMIT $2",
        )
        .bind(q.entity_id)
        .bind(q.limit.unwrap_or(100).clamp(1, 500))
        .fetch_all(&s.pool)
        .await?,
    ))
}

// ------------------------------------------------------------------ users

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    pub id: Uuid,
    pub email: String,
    pub name: Option<String>,
    pub role: String,
    pub is_active: bool,
    pub last_login_at: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/admin/users", tag = "admin", responses((status = 200, body = Vec<UserDto>)))]
pub async fn list_users(State(s): State<AppState>, u: AdminUser) -> AppResult<Json<Vec<UserDto>>> {
    u.require_admin()?;
    Ok(Json(
        sqlx::query_as(
            "SELECT id, email, name, role, is_active, last_login_at FROM users ORDER BY created_at",
        )
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct UserBody {
    pub email: String,
    pub name: Option<String>,
    /// ADMIN or STAFF
    pub role: String,
    pub password: String,
}

#[utoipa::path(post, path = "/api/admin/users", tag = "admin", request_body = UserBody, responses((status = 201, body = UserDto)))]
pub async fn create_user(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<UserBody>,
) -> AppResult<(StatusCode, Json<UserDto>)> {
    u.require_admin()?;
    let mut e = Errors::default();
    let email = util::email(&mut e, "email", &b.email);
    let name = util::opt_text(&mut e, "name", &b.name, 80);
    if !["ADMIN", "STAFF"].contains(&b.role.as_str()) {
        e.add("role", "Invalid role");
    }
    if b.password.chars().count() < 12 || b.password.len() > 200 {
        e.add("password", "At least 12 characters");
    }
    e.finish()?;
    let hash = hash_password(b.password).await?;
    let user: UserDto = sqlx::query_as(
        "INSERT INTO users (email, name, role, password_hash) VALUES ($1,$2,$3,$4) RETURNING id, email, name, role, is_active, last_login_at",
    )
    .bind(email)
    .bind(name)
    .bind(&b.role)
    .bind(hash)
    .fetch_one(&s.pool)
    .await?;
    audit(
        &s.pool,
        Some(u.id),
        "user.created",
        "User",
        Some(user.id.to_string()),
        Some(serde_json::json!({"role": b.role})),
        None,
    )
    .await;
    Ok((StatusCode::CREATED, Json(user)))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserPatch {
    pub is_active: Option<bool>,
    pub role: Option<String>,
}

#[utoipa::path(patch, path = "/api/admin/users/{id}", tag = "admin", params(("id" = Uuid, Path)), request_body = UserPatch, responses((status = 204)))]
pub async fn update_user(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<UserPatch>,
) -> AppResult<StatusCode> {
    u.require_admin()?;
    if id == u.id && (b.is_active == Some(false) || b.role.as_deref().is_some_and(|r| r != "ADMIN"))
    {
        return Err(AppError::bad_request(
            "You cannot deactivate or demote yourself",
        ));
    }
    if b.role
        .as_deref()
        .is_some_and(|r| !["ADMIN", "STAFF"].contains(&r))
    {
        return Err(AppError::bad_request("Invalid role"));
    }
    let mut tx = s.pool.begin().await?;
    sqlx::query("UPDATE users SET is_active = COALESCE($2, is_active), role = COALESCE($3, role) WHERE id = $1").bind(id).bind(b.is_active).bind(&b.role).execute(&mut *tx).await?;
    if b.is_active == Some(false) {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        // A removed co-host must stop getting guest details on their phone.
        sqlx::query("DELETE FROM push_subscriptions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit(
        &s.pool,
        Some(u.id),
        "user.updated",
        "User",
        Some(id.to_string()),
        Some(serde_json::json!({"isActive": b.is_active, "role": b.role})),
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct QrBody {
    /// The QR image: base64 or a `data:image/...;base64,` URL (JPEG, PNG or WebP, max 2 MB).
    /// Empty or missing removes it.
    pub image: Option<String>,
}

/// Upload (or remove) the bKash QR shown to guests on the payment page.
#[utoipa::path(put, path = "/api/admin/settings/bkash-qr", tag = "admin", request_body = QrBody,
    responses((status = 200, body = SettingsDto), (status = 422, body = crate::error::ErrorBody)))]
pub async fn put_bkash_qr(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<QrBody>,
) -> AppResult<Json<SettingsDto>> {
    u.require_admin()?;
    let raw = b.image.as_deref().map(str::trim).unwrap_or("");
    let (bytes, ct) = if raw.is_empty() {
        (None, None)
    } else {
        match decode_qr(raw) {
            Ok((bytes, ct)) => (Some(bytes), Some(ct)),
            Err(msg) => {
                let mut e = Errors::default();
                e.add("image", msg);
                return Err(e.finish().unwrap_err());
            }
        }
    };
    sqlx::query("UPDATE site_settings SET bkash_qr = $1, bkash_qr_type = $2, bkash_qr_updated_at = now() WHERE id = 1")
        .bind(bytes)
        .bind(ct)
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        if ct.is_some() {
            "settings.bkash_qr_uploaded"
        } else {
            "settings.bkash_qr_removed"
        },
        "SiteSettings",
        Some("1".into()),
        None,
        None,
    )
    .await;
    get_settings(State(s), u).await
}

fn decode_qr(raw: &str) -> Result<(Vec<u8>, &'static str), &'static str> {
    use base64::Engine;
    const MAX: usize = 2 * 1024 * 1024;
    let b64 = match raw.find(";base64,") {
        Some(i) if raw.starts_with("data:") => &raw[i + 8..],
        _ => raw,
    }
    .trim();
    if b64.len() > MAX / 3 * 4 + 8 {
        return Err("The image is larger than 2 MB");
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| "The image could not be read. Please choose it again.")?;
    if bytes.len() > MAX {
        return Err("The image is larger than 2 MB");
    }
    let ct = crate::images::sniff(&bytes).ok_or("Use a JPEG, PNG or WebP image")?;
    Ok((bytes, ct))
}
