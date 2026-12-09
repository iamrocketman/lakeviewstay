//! Admin -> Coupons: codes guests can apply on the payment page. Creating and changing
//! them is ADMIN only; both roles can see them.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::util::{self, ApiJson, Errors};
use crate::auth::AdminUser;
use crate::booking::coupon::{normalise, valid_code};
use crate::error::{AppError, AppResult};
use crate::security::audit;
use crate::state::AppState;

#[derive(Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct CouponDto {
    pub id: Uuid,
    pub code: String,
    /// PERCENT | AMOUNT
    pub kind: String,
    /// Percent (1-100) or whole taka
    pub value: i64,
    pub max_uses: Option<i32>,
    /// Bookings holding the code that were not rejected or cancelled
    pub uses: i64,
    pub expires_at: Option<DateTime<Utc>>,
    pub active: bool,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

macro_rules! coupon_select {
    ($where:literal) => {
        concat!(
            "SELECT c.id, c.code, c.kind, c.value, c.max_uses, c.expires_at, c.active, c.note, c.created_at,
                    (SELECT count(*) FROM bookings b WHERE b.coupon_id = c.id AND b.status NOT IN ('REJECTED', 'CANCELLED')) AS uses
               FROM coupons c ",
            $where
        )
    };
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CouponBody {
    pub code: String,
    /// PERCENT | AMOUNT
    pub kind: String,
    pub value: i64,
    pub max_uses: Option<i32>,
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default)]
    pub note: String,
}

fn yes() -> bool {
    true
}

fn check(b: &CouponBody) -> AppResult<(String, String, String)> {
    let mut e = Errors::default();
    let code = normalise(&b.code);
    if !valid_code(&code) {
        e.add("code", "3-30 letters, numbers, - or _");
    }
    let kind = b.kind.trim().to_uppercase();
    match kind.as_str() {
        "PERCENT" if !(1..=100).contains(&b.value) => e.add("value", "Between 1 and 100"),
        "AMOUNT" if !(1..=10_000_000).contains(&b.value) => {
            e.add("value", "Enter an amount in taka")
        }
        "PERCENT" | "AMOUNT" => {}
        _ => e.add("kind", "Choose percent or amount"),
    }
    if b.max_uses.is_some_and(|m| m < 1) {
        e.add("maxUses", "At least 1, or leave empty for no limit");
    }
    let note = util::text(&mut e, "note", &b.note, 0, 200);
    e.finish()?;
    Ok((code, kind, note))
}

fn taken(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::Database(d) if d.code().as_deref() == Some("23505") => AppError::new(
            StatusCode::CONFLICT,
            "CODE_TAKEN",
            "That code already exists",
        )
        .with_field("code"),
        _ => AppError::Db(e),
    }
}

#[utoipa::path(get, path = "/api/admin/coupons", tag = "admin", responses((status = 200, body = [CouponDto])))]
pub async fn list(State(s): State<AppState>, _u: AdminUser) -> AppResult<Json<Vec<CouponDto>>> {
    Ok(Json(
        sqlx::query_as(coupon_select!("ORDER BY c.active DESC, c.created_at DESC"))
            .fetch_all(&s.pool)
            .await?,
    ))
}

async fn one(s: &AppState, id: Uuid) -> AppResult<CouponDto> {
    sqlx::query_as(coupon_select!("WHERE c.id = $1"))
        .bind(id)
        .fetch_optional(&s.pool)
        .await?
        .ok_or_else(|| AppError::not_found("Coupon"))
}

#[utoipa::path(post, path = "/api/admin/coupons", tag = "admin", request_body = CouponBody,
    responses((status = 200, body = CouponDto), (status = 409, description = "CODE_TAKEN", body = crate::error::ErrorBody)))]
pub async fn create(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<CouponBody>,
) -> AppResult<Json<CouponDto>> {
    u.require_admin()?;
    let (code, kind, note) = check(&b)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO coupons (code, kind, value, max_uses, expires_at, active, note) VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id",
    )
    .bind(&code).bind(&kind).bind(b.value).bind(b.max_uses).bind(b.expires_at).bind(b.active).bind(&note)
    .fetch_one(&s.pool)
    .await
    .map_err(taken)?;
    audit(
        &s.pool,
        Some(u.id),
        "coupon.created",
        "Coupon",
        Some(id.to_string()),
        Some(serde_json::json!({ "code": code, "kind": kind, "value": b.value })),
        None,
    )
    .await;
    Ok(Json(one(&s, id).await?))
}

/// Change a coupon. Bookings that already use it keep the discount they got.
#[utoipa::path(put, path = "/api/admin/coupons/{id}", tag = "admin", params(("id" = Uuid, Path)), request_body = CouponBody,
    responses((status = 200, body = CouponDto), (status = 409, description = "CODE_TAKEN", body = crate::error::ErrorBody)))]
pub async fn update(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
    ApiJson(b): ApiJson<CouponBody>,
) -> AppResult<Json<CouponDto>> {
    u.require_admin()?;
    let (code, kind, note) = check(&b)?;
    let n = sqlx::query(
        "UPDATE coupons SET code=$2, kind=$3, value=$4, max_uses=$5, expires_at=$6, active=$7, note=$8, updated_at=now() WHERE id=$1",
    )
    .bind(id).bind(&code).bind(&kind).bind(b.value).bind(b.max_uses).bind(b.expires_at).bind(b.active).bind(&note)
    .execute(&s.pool)
    .await
    .map_err(taken)?
    .rows_affected();
    if n == 0 {
        return Err(AppError::not_found("Coupon"));
    }
    audit(
        &s.pool,
        Some(u.id),
        "coupon.updated",
        "Coupon",
        Some(id.to_string()),
        Some(
            serde_json::json!({ "code": code, "kind": kind, "value": b.value, "active": b.active }),
        ),
        None,
    )
    .await;
    Ok(Json(one(&s, id).await?))
}

/// Delete a coupon. Bookings that used it keep the code and discount on record.
#[utoipa::path(delete, path = "/api/admin/coupons/{id}", tag = "admin", params(("id" = Uuid, Path)), responses((status = 204)))]
pub async fn delete(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    u.require_admin()?;
    let code: Option<String> =
        sqlx::query_scalar("DELETE FROM coupons WHERE id = $1 RETURNING code")
            .bind(id)
            .fetch_optional(&s.pool)
            .await?;
    let Some(code) = code else {
        return Err(AppError::not_found("Coupon"));
    };
    audit(
        &s.pool,
        Some(u.id),
        "coupon.deleted",
        "Coupon",
        Some(id.to_string()),
        Some(serde_json::json!({ "code": code })),
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
