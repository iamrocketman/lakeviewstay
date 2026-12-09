//! Admin: properties, photos, amenities, external calendars.

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use super::dto::{AmenityDto, ImageDto, PropertyRow, image_url, load_media};
use super::util::{self, ApiJson, Errors};
use crate::auth::{AdminUser, new_token};
use crate::calendar::fetch::{mask_url, validate_url};
use crate::calendar::sync::{SyncResult, sync_all, sync_calendar};
use crate::error::{AppError, AppResult};
use crate::images::{MAX_IMAGE_BYTES, sniff};
use crate::security::audit;
use crate::state::AppState;

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminProperty {
    #[serde(flatten)]
    pub property: PropertyRow,
    pub images: Vec<ImageDto>,
    pub amenities: Vec<AmenityDto>,
    pub calendars: Vec<CalendarDto>,
    /// Public URL to paste into Airbnb → Availability → Import calendar
    pub ical_export_url: String,
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDto {
    pub id: Uuid,
    pub provider: String,
    pub name: String,
    /// Masked: the full private URL is never returned
    #[sqlx(rename = "url")]
    pub url_masked: String,
    pub is_active: bool,
    pub last_sync_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub last_event_count: i32,
}

async fn calendars_for(s: &AppState, pid: Uuid) -> AppResult<Vec<CalendarDto>> {
    let mut c: Vec<CalendarDto> = sqlx::query_as(
        "SELECT id, provider, name, url, is_active, last_sync_at, last_success_at, last_error, last_event_count FROM external_calendars WHERE property_id = $1 ORDER BY created_at",
    )
    .bind(pid)
    .fetch_all(&s.pool)
    .await?;
    for cal in &mut c {
        cal.url_masked = mask_url(&cal.url_masked);
    }
    Ok(c)
}

fn export_url(s: &AppState, token: &str) -> String {
    format!(
        "{}/api/ical/{token}.ics",
        s.config.public_api_url.trim_end_matches('/')
    )
}

async fn load_admin_property(s: &AppState, id: Uuid) -> AppResult<AdminProperty> {
    let p: PropertyRow = sqlx::query_as(concat!(
        "SELECT ",
        crate::property_cols!(),
        " FROM properties WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(|| AppError::not_found("Property"))?;
    let token: String =
        sqlx::query_scalar("SELECT ical_export_token FROM properties WHERE id = $1")
            .bind(id)
            .fetch_one(&s.pool)
            .await?;
    let (mut im, mut am) = load_media(&s.pool, &[id]).await?;
    Ok(AdminProperty {
        property: p,
        images: im.remove(&id).unwrap_or_default(),
        amenities: am.remove(&id).unwrap_or_default(),
        calendars: calendars_for(s, id).await?,
        ical_export_url: export_url(s, &token),
    })
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminPropertyListItem {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub status: String,
    pub is_placeholder: bool,
    pub nightly_price: i64,
    pub max_guests: i32,
    pub image_count: i64,
    pub calendar_count: i64,
    pub calendars_with_errors: i64,
    pub last_calendar_success: Option<DateTime<Utc>>,
    pub upcoming_bookings: i64,
}

#[utoipa::path(get, path = "/api/admin/properties", tag = "admin", operation_id = "admin_property_list", responses((status = 200, body = Vec<AdminPropertyListItem>)))]
pub async fn list(
    State(s): State<AppState>,
    _u: AdminUser,
) -> AppResult<Json<Vec<AdminPropertyListItem>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT p.id, p.slug, p.name, p.status, p.is_placeholder, p.nightly_price, p.max_guests,
                    (SELECT count(*) FROM property_images i WHERE i.property_id = p.id) AS image_count,
                    (SELECT count(*) FROM external_calendars c WHERE c.property_id = p.id AND c.is_active) AS calendar_count,
                    (SELECT count(*) FROM external_calendars c WHERE c.property_id = p.id AND c.is_active AND c.last_error IS NOT NULL) AS calendars_with_errors,
                    (SELECT min(c.last_success_at) FROM external_calendars c WHERE c.property_id = p.id AND c.is_active) AS last_calendar_success,
                    (SELECT count(*) FROM bookings b WHERE b.property_id = p.id AND b.status IN ('PENDING_APPROVAL','AWAITING_PAYMENT','PAYMENT_SUBMITTED','CONFIRMED') AND b.check_out >= CURRENT_DATE) AS upcoming_bookings
               FROM properties p ORDER BY p.sort_order, p.created_at",
        )
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[utoipa::path(get, path = "/api/admin/properties/{id}", tag = "admin", operation_id = "admin_property_get", params(("id" = Uuid, Path)), responses((status = 200, body = AdminProperty)))]
pub async fn get(
    State(s): State<AppState>,
    _u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<AdminProperty>> {
    Ok(Json(load_admin_property(&s, id).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PropertyBody {
    pub name: String,
    pub slug: String,
    pub status: String,
    pub is_placeholder: bool,
    pub is_featured: bool,
    pub summary: String,
    pub description: String,
    pub address_line: String,
    pub approx_location: String,
    pub area: String,
    pub city: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub bedrooms: i32,
    pub beds: i32,
    pub bathrooms: i32,
    pub max_guests: i32,
    /// Floor area in square feet (optional)
    #[serde(default)]
    pub size_sqft: Option<i32>,
    pub nightly_price: i64,
    pub cleaning_fee: i64,
    pub min_nights: i32,
    pub max_nights: i32,
    pub check_in_time: String,
    pub check_out_time: String,
    pub house_rules: Vec<String>,
    pub sort_order: i32,
    pub amenity_ids: Option<Vec<Uuid>>,
}

struct CleanProperty {
    name: String,
    slug: String,
    summary: String,
    description: String,
    address_line: String,
    approx_location: String,
    area: String,
    city: String,
    rules: Vec<String>,
}

fn validate(b: &PropertyBody) -> AppResult<CleanProperty> {
    let mut e = Errors::default();
    let name = util::text(&mut e, "name", &b.name, 2, 120);
    let slug = util::clean(&b.slug).to_lowercase();
    let slug_ok = (2..=80).contains(&slug.len())
        && slug.split('-').all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        });
    if !slug_ok {
        e.add("slug", "Use lowercase letters, numbers and single hyphens");
    }
    if !["ACTIVE", "INACTIVE"].contains(&b.status.as_str()) {
        e.add("status", "Invalid status");
    }
    let summary = util::text(&mut e, "summary", &b.summary, 0, 300);
    let description = util::text(&mut e, "description", &b.description, 0, 8000);
    let address_line = util::text(&mut e, "addressLine", &b.address_line, 0, 300);
    let approx_location = util::text(&mut e, "approxLocation", &b.approx_location, 0, 200);
    let area = util::text(&mut e, "area", &b.area, 0, 100);
    let city = util::text(&mut e, "city", &b.city, 0, 100);
    if b.latitude.is_some_and(|v| !(-90.0..=90.0).contains(&v)) {
        e.add("latitude", "Invalid latitude");
    }
    if b.longitude.is_some_and(|v| !(-180.0..=180.0).contains(&v)) {
        e.add("longitude", "Invalid longitude");
    }
    for (f, v, lo, hi) in [
        ("bedrooms", b.bedrooms, 0, 50),
        ("beds", b.beds, 0, 50),
        ("bathrooms", b.bathrooms, 0, 50),
        ("maxGuests", b.max_guests, 1, 50),
        ("minNights", b.min_nights, 1, 365),
        ("maxNights", b.max_nights, 1, 365),
        ("sortOrder", b.sort_order, 0, 1000),
    ] {
        util::int_range(&mut e, f, v as i64, lo, hi);
    }
    if b.size_sqft.is_some_and(|v| !(50..=100_000).contains(&v)) {
        e.add(
            "sizeSqft",
            "Enter the size in square feet (50–100,000), or leave it empty",
        );
    }
    if b.max_nights < b.min_nights {
        e.add("maxNights", "Maximum stay must be ≥ minimum stay");
    }
    util::int_range(&mut e, "nightlyPrice", b.nightly_price, 0, 10_000_000);
    util::int_range(&mut e, "cleaningFee", b.cleaning_fee, 0, 10_000_000);
    let time_ok = |t: &str| t.len() == 5 && chrono::NaiveTime::parse_from_str(t, "%H:%M").is_ok();
    if !time_ok(&b.check_in_time) {
        e.add("checkInTime", "Use HH:MM");
    }
    if !time_ok(&b.check_out_time) {
        e.add("checkOutTime", "Use HH:MM");
    }
    let rules: Vec<String> = b
        .house_rules
        .iter()
        .map(|r| util::clean(r))
        .filter(|r| !r.is_empty())
        .take(30)
        .collect();
    if rules.iter().any(|r| r.chars().count() > 300) {
        e.add("houseRules", "Each rule must be at most 300 characters");
    }
    e.finish()?;
    Ok(CleanProperty {
        name,
        slug,
        summary,
        description,
        address_line,
        approx_location,
        area,
        city,
        rules,
    })
}

async fn set_amenities(tx: &mut sqlx::PgConnection, pid: Uuid, ids: &[Uuid]) -> AppResult<()> {
    sqlx::query("DELETE FROM property_amenities WHERE property_id = $1")
        .bind(pid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO property_amenities (property_id, amenity_id) SELECT $1, a.id FROM amenities a WHERE a.id = ANY($2)")
        .bind(pid)
        .bind(ids)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

#[utoipa::path(post, path = "/api/admin/properties", tag = "admin", operation_id = "admin_property_create", request_body = PropertyBody, responses((status = 201, body = AdminProperty)))]
pub async fn create(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<PropertyBody>,
) -> AppResult<(StatusCode, Json<AdminProperty>)> {
    u.require_admin()?;
    let c = validate(&b)?;
    let mut tx = s.pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO properties (name, slug, status, is_placeholder, is_featured, summary, description, address_line, approx_location, area, city,
             latitude, longitude, bedrooms, beds, bathrooms, max_guests, nightly_price, cleaning_fee, min_nights, max_nights, check_in_time, check_out_time,
             house_rules, sort_order, ical_export_token, size_sqft)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27) RETURNING id",
    )
    .bind(&c.name).bind(&c.slug).bind(&b.status).bind(b.is_placeholder).bind(b.is_featured).bind(&c.summary).bind(&c.description)
    .bind(&c.address_line).bind(&c.approx_location).bind(&c.area).bind(&c.city).bind(b.latitude).bind(b.longitude)
    .bind(b.bedrooms).bind(b.beds).bind(b.bathrooms).bind(b.max_guests).bind(b.nightly_price).bind(b.cleaning_fee)
    .bind(b.min_nights).bind(b.max_nights).bind(&b.check_in_time).bind(&b.check_out_time).bind(&c.rules).bind(b.sort_order).bind(new_token()).bind(b.size_sqft)
    .fetch_one(&mut *tx)
    .await
    .map_err(slug_conflict)?;
    if let Some(ids) = &b.amenity_ids {
        set_amenities(&mut tx, id, ids).await?;
    }
    tx.commit().await?;
    audit(
        &s.pool,
        Some(u.id),
        "property.created",
        "Property",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok((
        StatusCode::CREATED,
        Json(load_admin_property(&s, id).await?),
    ))
}

fn slug_conflict(e: sqlx::Error) -> AppError {
    if crate::error::sqlstate(&e).as_deref() == Some("23505") {
        AppError::new(
            StatusCode::CONFLICT,
            "DUPLICATE",
            "That URL slug is already used by another property",
        )
        .with_field("slug")
    } else {
        e.into()
    }
}

#[utoipa::path(put, path = "/api/admin/properties/{id}", tag = "admin", operation_id = "admin_property_update", params(("id" = Uuid, Path)), request_body = PropertyBody, responses((status = 200, body = AdminProperty)))]
pub async fn update(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<PropertyBody>,
) -> AppResult<Json<AdminProperty>> {
    u.require_admin()?;
    let c = validate(&b)?;
    let mut tx = s.pool.begin().await?;
    let r = sqlx::query(
        "UPDATE properties SET name=$2, slug=$3, status=$4, is_placeholder=$5, is_featured=$6, summary=$7, description=$8, address_line=$9, approx_location=$10,
             area=$11, city=$12, latitude=$13, longitude=$14, bedrooms=$15, beds=$16, bathrooms=$17, max_guests=$18, nightly_price=$19, cleaning_fee=$20,
             min_nights=$21, max_nights=$22, check_in_time=$23, check_out_time=$24, house_rules=$25, sort_order=$26, size_sqft=$27
         WHERE id = $1",
    )
    .bind(id).bind(&c.name).bind(&c.slug).bind(&b.status).bind(b.is_placeholder).bind(b.is_featured).bind(&c.summary).bind(&c.description)
    .bind(&c.address_line).bind(&c.approx_location).bind(&c.area).bind(&c.city).bind(b.latitude).bind(b.longitude)
    .bind(b.bedrooms).bind(b.beds).bind(b.bathrooms).bind(b.max_guests).bind(b.nightly_price).bind(b.cleaning_fee)
    .bind(b.min_nights).bind(b.max_nights).bind(&b.check_in_time).bind(&b.check_out_time).bind(&c.rules).bind(b.sort_order).bind(b.size_sqft)
    .execute(&mut *tx)
    .await
    .map_err(slug_conflict)?;
    if r.rows_affected() == 0 {
        return Err(AppError::not_found("Property"));
    }
    if let Some(ids) = &b.amenity_ids {
        set_amenities(&mut tx, id, ids).await?;
    }
    tx.commit().await?;
    audit(
        &s.pool,
        Some(u.id),
        "property.updated",
        "Property",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(Json(load_admin_property(&s, id).await?))
}

/// Delete a property. Refused if it has bookings — deactivate it instead.
#[utoipa::path(delete, path = "/api/admin/properties/{id}", tag = "admin", operation_id = "admin_property_delete", params(("id" = Uuid, Path)), responses((status = 204), (status = 409, body = crate::error::ErrorBody)))]
pub async fn delete(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    u.require_admin()?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM bookings WHERE property_id = $1")
        .bind(id)
        .fetch_one(&s.pool)
        .await?;
    if n > 0 {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "IN_USE",
            "This property has bookings. Set its status to Inactive instead of deleting it.",
        ));
    }
    let r = sqlx::query("DELETE FROM properties WHERE id = $1")
        .bind(id)
        .execute(&s.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::not_found("Property"));
    }
    audit(
        &s.pool,
        Some(u.id),
        "property.deleted",
        "Property",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Issue a new export token (the old Airbnb import URL stops working).
#[utoipa::path(post, path = "/api/admin/properties/{id}/ical-token", tag = "admin", params(("id" = Uuid, Path)), responses((status = 200, body = AdminProperty)))]
pub async fn rotate_token(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<AdminProperty>> {
    u.require_admin()?;
    sqlx::query("UPDATE properties SET ical_export_token = $2 WHERE id = $1")
        .bind(id)
        .bind(new_token())
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        "property.ical_token_rotated",
        "Property",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(Json(load_admin_property(&s, id).await?))
}

// ------------------------------------------------------------------ photos

/// Upload one or more photos (multipart field "files"; optional "alt"). JPEG/PNG/WebP, ≤ 8 MB each.
#[utoipa::path(post, path = "/api/admin/properties/{id}/images", tag = "admin", params(("id" = Uuid, Path)), request_body(content_type = "multipart/form-data", content = String), responses((status = 201, body = Vec<ImageDto>)))]
pub async fn upload_images(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    mut mp: Multipart,
) -> AppResult<(StatusCode, Json<Vec<ImageDto>>)> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM properties WHERE id = $1)")
        .bind(id)
        .fetch_one(&s.pool)
        .await?;
    if !exists {
        return Err(AppError::not_found("Property"));
    }
    let mut files: Vec<(String, &'static str, Vec<u8>)> = vec![];
    let mut alt = String::new();
    while let Some(field) = mp
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(format!("Upload failed: {e}")))?
    {
        match field.name() {
            Some("alt") => {
                alt = util::clean(&field.text().await.unwrap_or_default())
                    .chars()
                    .take(200)
                    .collect()
            }
            Some("files") | Some("file") => {
                let fname = field
                    .file_name()
                    .unwrap_or("photo")
                    .chars()
                    .take(80)
                    .collect::<String>();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|_| AppError::bad_request("Upload failed (file too large?)"))?;
                if bytes.len() > MAX_IMAGE_BYTES {
                    return Err(AppError::bad_request(format!(
                        "\"{fname}\" is larger than 8 MB"
                    )));
                }
                let ct = sniff(&bytes).ok_or_else(|| {
                    AppError::bad_request(format!("\"{fname}\" is not a JPEG, PNG or WebP image"))
                })?;
                files.push((fname, ct, bytes.to_vec()));
            }
            _ => {}
        }
        if files.len() > 20 {
            return Err(AppError::bad_request("At most 20 photos per upload"));
        }
    }
    if files.is_empty() {
        return Err(AppError::bad_request("No files received"));
    }
    let mut tx = s.pool.begin().await?;
    let mut order: i32 = sqlx::query_scalar(
        "SELECT COALESCE(max(sort_order) + 1, 0) FROM property_images WHERE property_id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    let mut out = vec![];
    for (_name, ct, data) in files {
        let img_id: Uuid = sqlx::query_scalar("INSERT INTO property_images (property_id, url, alt, sort_order) VALUES ($1, '', $2, $3) RETURNING id")
            .bind(id)
            .bind(&alt)
            .bind(order)
            .fetch_one(&mut *tx)
            .await?;
        let url = image_url(img_id);
        sqlx::query("UPDATE property_images SET url = $2, storage_key = $3 WHERE id = $1")
            .bind(img_id)
            .bind(&url)
            .bind(format!("db:{img_id}"))
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO image_blobs (image_id, content_type, byte_size, data) VALUES ($1,$2,$3,$4)")
            .bind(img_id)
            .bind(ct)
            .bind(data.len() as i32)
            .bind(&data)
            .execute(&mut *tx)
            .await?;
        out.push(ImageDto {
            id: img_id,
            url,
            alt: alt.clone(),
            sort_order: order,
            property_id: id,
        });
        order += 1;
    }
    tx.commit().await?;
    audit(
        &s.pool,
        Some(u.id),
        "property.images_uploaded",
        "Property",
        Some(id.to_string()),
        Some(serde_json::json!({"count": out.len()})),
        None,
    )
    .await;
    Ok((StatusCode::CREATED, Json(out)))
}

#[derive(Deserialize, ToSchema)]
pub struct ImageOrderBody {
    /// Image ids in the desired order
    pub ids: Vec<Uuid>,
}

#[utoipa::path(put, path = "/api/admin/properties/{id}/images/order", tag = "admin", params(("id" = Uuid, Path)), request_body = ImageOrderBody, responses((status = 204)))]
pub async fn reorder_images(
    State(s): State<AppState>,
    _u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<ImageOrderBody>,
) -> AppResult<StatusCode> {
    sqlx::query("UPDATE property_images i SET sort_order = o.ord FROM unnest($2::uuid[]) WITH ORDINALITY AS o(id, ord) WHERE i.id = o.id AND i.property_id = $1")
        .bind(id)
        .bind(&b.ids)
        .execute(&s.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct ImagePatch {
    pub alt: String,
}

#[utoipa::path(patch, path = "/api/admin/images/{id}", tag = "admin", params(("id" = Uuid, Path)), request_body = ImagePatch, responses((status = 204)))]
pub async fn update_image(
    State(s): State<AppState>,
    _u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<ImagePatch>,
) -> AppResult<StatusCode> {
    let alt: String = util::clean(&b.alt).chars().take(200).collect();
    sqlx::query("UPDATE property_images SET alt = $2 WHERE id = $1")
        .bind(id)
        .bind(alt)
        .execute(&s.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/api/admin/images/{id}", tag = "admin", params(("id" = Uuid, Path)), responses((status = 204)))]
pub async fn delete_image(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let r = sqlx::query("DELETE FROM property_images WHERE id = $1")
        .bind(id)
        .execute(&s.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::not_found("Image"));
    }
    audit(
        &s.pool,
        Some(u.id),
        "image.deleted",
        "PropertyImage",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ amenities

#[utoipa::path(get, path = "/api/admin/amenities", tag = "admin", responses((status = 200, body = Vec<AmenityDto>)))]
pub async fn all_amenities(
    State(s): State<AppState>,
    _u: AdminUser,
) -> AppResult<Json<Vec<AmenityDto>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT id, key, name, icon, category FROM amenities ORDER BY sort_order, name",
        )
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct AmenityBody {
    pub name: String,
    pub icon: Option<String>,
    pub category: Option<String>,
}

#[utoipa::path(post, path = "/api/admin/amenities", tag = "admin", request_body = AmenityBody, responses((status = 201, body = AmenityDto)))]
pub async fn create_amenity(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<AmenityBody>,
) -> AppResult<(StatusCode, Json<AmenityDto>)> {
    u.require_admin()?;
    let mut e = Errors::default();
    let name = util::text(&mut e, "name", &b.name, 2, 60);
    e.finish()?;
    let key: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let icon = b
        .icon
        .map(|i| util::clean(&i))
        .filter(|i| !i.is_empty() && i.len() <= 40 && i.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "Check".into());
    let category = b
        .category
        .map(|c| util::clean(&c))
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "General".into());
    let a: AmenityDto = sqlx::query_as(
        "INSERT INTO amenities (key, name, icon, category, sort_order) VALUES ($1,$2,$3,$4,(SELECT COALESCE(max(sort_order)+1,0) FROM amenities))
         RETURNING id, key, name, icon, category",
    )
    .bind(key)
    .bind(name)
    .bind(icon)
    .bind(category.chars().take(40).collect::<String>())
    .fetch_one(&s.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(a)))
}

// ------------------------------------------------------------------ external calendars

#[derive(Deserialize, ToSchema)]
pub struct CalendarBody {
    pub name: Option<String>,
    /// AIRBNB | BOOKING_COM | OTHER
    pub provider: Option<String>,
    /// The private iCal export URL from Airbnb (https)
    pub url: String,
}

/// Add an external calendar (e.g. Airbnb export URL) and sync it immediately.
#[utoipa::path(post, path = "/api/admin/properties/{id}/calendars", tag = "admin", params(("id" = Uuid, Path)), request_body = CalendarBody, responses((status = 201, body = SyncResult)))]
pub async fn add_calendar(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<CalendarBody>,
) -> AppResult<(StatusCode, Json<SyncResult>)> {
    u.require_admin()?;
    let url = b.url.trim().to_string();
    if url.len() > 2000 {
        return Err(AppError::bad_request("URL too long").with_field("url"));
    }
    validate_url(&url).map_err(|e| {
        AppError::new(StatusCode::UNPROCESSABLE_ENTITY, "VALIDATION_FAILED", e.0).with_field("url")
    })?;
    let provider = b
        .provider
        .as_deref()
        .filter(|p| ["AIRBNB", "BOOKING_COM", "OTHER"].contains(p))
        .unwrap_or("AIRBNB");
    let name = b
        .name
        .map(|n| util::clean(&n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Airbnb".into());
    let cal_id: Uuid = sqlx::query_scalar("INSERT INTO external_calendars (property_id, provider, name, url) VALUES ($1,$2,$3,$4) RETURNING id")
        .bind(id)
        .bind(provider)
        .bind(name.chars().take(60).collect::<String>())
        .bind(&url)
        .fetch_one(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        "calendar.added",
        "Property",
        Some(id.to_string()),
        Some(serde_json::json!({"calendar": cal_id})),
        None,
    )
    .await;
    let r = sync_calendar(&s.pool, s.feeds.as_ref(), cal_id, "manual", Utc::now()).await;
    Ok((StatusCode::CREATED, Json(r)))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalendarPatch {
    pub is_active: Option<bool>,
    pub name: Option<String>,
}

#[utoipa::path(patch, path = "/api/admin/calendars/{id}", tag = "admin", params(("id" = Uuid, Path)), request_body = CalendarPatch, responses((status = 204)))]
pub async fn update_calendar(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<CalendarPatch>,
) -> AppResult<StatusCode> {
    u.require_admin()?;
    let name = b
        .name
        .map(|n| util::clean(&n).chars().take(60).collect::<String>())
        .filter(|n| !n.is_empty());
    sqlx::query("UPDATE external_calendars SET is_active = COALESCE($2, is_active), name = COALESCE($3, name) WHERE id = $1")
        .bind(id)
        .bind(b.is_active)
        .bind(name)
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        "calendar.updated",
        "ExternalCalendar",
        Some(id.to_string()),
        Some(serde_json::json!({"isActive": b.is_active})),
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/api/admin/calendars/{id}", tag = "admin", params(("id" = Uuid, Path)), responses((status = 204)))]
pub async fn delete_calendar(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    u.require_admin()?;
    sqlx::query("DELETE FROM external_calendars WHERE id = $1")
        .bind(id)
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        "calendar.deleted",
        "ExternalCalendar",
        Some(id.to_string()),
        None,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Sync one calendar now.
#[utoipa::path(post, path = "/api/admin/calendars/{id}/sync", tag = "admin", params(("id" = Uuid, Path)), responses((status = 200, body = SyncResult)))]
pub async fn sync_now(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<SyncResult>> {
    crate::security::enforce(
        &s.pool,
        &format!("sync:{}", u.id),
        30,
        600,
        "Too many sync requests; please wait a few minutes.",
    )
    .await?;
    Ok(Json(
        sync_calendar(&s.pool, s.feeds.as_ref(), id, "manual", Utc::now()).await,
    ))
}

/// Sync all active calendars now.
#[utoipa::path(post, path = "/api/admin/calendars/sync", tag = "admin", responses((status = 200, body = Vec<SyncResult>)))]
pub async fn sync_everything(
    State(s): State<AppState>,
    u: AdminUser,
) -> AppResult<Json<Vec<SyncResult>>> {
    crate::security::enforce(
        &s.pool,
        &format!("sync:{}", u.id),
        30,
        600,
        "Too many sync requests; please wait a few minutes.",
    )
    .await?;
    Ok(Json(sync_all(&s.pool, s.feeds.as_ref(), "manual").await))
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncLogDto {
    pub id: Uuid,
    pub trigger: String,
    pub ok: bool,
    pub message: Option<String>,
    pub added: i32,
    pub updated: i32,
    pub removed: i32,
    pub conflicts: i32,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/admin/calendars/{id}/logs", tag = "admin", params(("id" = Uuid, Path)), responses((status = 200, body = Vec<SyncLogDto>)))]
pub async fn sync_logs(
    State(s): State<AppState>,
    _u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Vec<SyncLogDto>>> {
    Ok(Json(
        sqlx::query_as("SELECT id, trigger, ok, message, added, updated, removed, conflicts, started_at, finished_at FROM calendar_sync_logs WHERE calendar_id = $1 ORDER BY started_at DESC LIMIT 50")
            .bind(id)
            .fetch_all(&s.pool)
            .await?,
    ))
}
