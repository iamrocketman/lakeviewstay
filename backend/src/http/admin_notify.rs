//! Admin push subscriptions and host alerts.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::util::ApiJson;
use crate::auth::AdminUser;
use crate::error::{AppError, AppResult};
use crate::security::audit;
use crate::state::AppState;

/// Push services we deliver to (the server POSTs to the endpoint, so arbitrary URLs are refused).
const PUSH_HOSTS: [&str; 4] = [
    "fcm.googleapis.com",
    "push.services.mozilla.com",
    "push.apple.com",
    "notify.windows.com",
];

fn allowed_endpoint(endpoint: &str) -> bool {
    let Ok(u) = url::Url::parse(endpoint) else {
        return false;
    };
    u.scheme() == "https"
        && u.port().is_none()
        && u.host_str().is_some_and(|h| {
            PUSH_HOSTS
                .iter()
                .any(|p| h == *p || h.ends_with(&format!(".{p}")))
        })
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushInfo {
    /// False when the server has no VAPID keys (push unavailable)
    pub configured: bool,
    /// applicationServerKey for PushManager.subscribe
    pub public_key: Option<String>,
    /// Devices of the signed-in user that receive notifications
    pub devices: Vec<PushDevice>,
}

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushDevice {
    pub id: Uuid,
    pub device: String,
    /// First 16 hex chars of SHA-256(endpoint): lets a browser recognise its own entry
    /// without the API handing out endpoints.
    pub endpoint_tag: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/admin/push", tag = "admin", responses((status = 200, body = PushInfo)))]
pub async fn push_info(State(s): State<AppState>, u: AdminUser) -> AppResult<Json<PushInfo>> {
    let devices = sqlx::query_as("SELECT id, device, left(encode(sha256(convert_to(endpoint, 'UTF8')), 'hex'), 16) AS endpoint_tag, created_at, last_used_at FROM push_subscriptions WHERE user_id = $1 ORDER BY created_at")
        .bind(u.id)
        .fetch_all(&s.pool)
        .await?;
    Ok(Json(PushInfo {
        configured: s.mailer.vapid.is_some(),
        public_key: s.mailer.vapid.as_ref().map(|v| v.public_b64.clone()),
        devices,
    }))
}

#[derive(Deserialize, ToSchema)]
pub struct SubscriptionKeys {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeBody {
    /// PushSubscription.endpoint
    pub endpoint: String,
    pub keys: SubscriptionKeys,
    /// Short label such as "iPhone" (shown in the device list)
    pub device: Option<String>,
}

fn b64_len(v: &str) -> Option<usize> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(v.trim_end_matches('='))
        .ok()
        .map(|b| b.len())
}

/// Register this browser for notifications (replaces an earlier registration of the same endpoint).
#[utoipa::path(post, path = "/api/admin/push/subscribe", tag = "admin", request_body = SubscribeBody,
    responses((status = 200, body = PushInfo), (status = 422, body = crate::error::ErrorBody)))]
pub async fn subscribe(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<SubscribeBody>,
) -> AppResult<Json<PushInfo>> {
    if s.mailer.vapid.is_none() {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "PUSH_NOT_CONFIGURED",
            "Push notifications are not set up on the server (VAPID keys missing).",
        ));
    }
    if b.endpoint.len() > 1000 || !allowed_endpoint(&b.endpoint) {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "BAD_SUBSCRIPTION",
            "This browser's push service is not supported.",
        ));
    }
    if b64_len(&b.keys.p256dh) != Some(65) || b64_len(&b.keys.auth) != Some(16) {
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "BAD_SUBSCRIPTION",
            "Invalid subscription keys.",
        ));
    }
    let device: String = b
        .device
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, device) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (endpoint) DO UPDATE SET user_id = $1, p256dh = $3, auth = $4, device = $5, created_at = now()
         RETURNING id",
    )
    .bind(u.id)
    .bind(&b.endpoint)
    .bind(&b.keys.p256dh)
    .bind(&b.keys.auth)
    .bind(&device)
    .fetch_one(&s.pool)
    .await?;
    audit(
        &s.pool,
        Some(u.id),
        "push.subscribed",
        "PushSubscription",
        Some(id.to_string()),
        Some(serde_json::json!({ "device": device })),
        None,
    )
    .await;
    push_info(State(s), u).await
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeBody {
    /// Either the endpoint of this browser, or the id of one of your devices
    pub endpoint: Option<String>,
    pub id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/admin/push/unsubscribe", tag = "admin", request_body = UnsubscribeBody, responses((status = 200, body = PushInfo)))]
pub async fn unsubscribe(
    State(s): State<AppState>,
    u: AdminUser,
    ApiJson(b): ApiJson<UnsubscribeBody>,
) -> AppResult<Json<PushInfo>> {
    sqlx::query("DELETE FROM push_subscriptions WHERE user_id = $1 AND (endpoint = $2 OR id = $3)")
        .bind(u.id)
        .bind(&b.endpoint)
        .bind(b.id)
        .execute(&s.pool)
        .await?;
    audit(
        &s.pool,
        Some(u.id),
        "push.unsubscribed",
        "PushSubscription",
        b.id.map(|i| i.to_string()),
        None,
        None,
    )
    .await;
    push_info(State(s), u).await
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushTestResult {
    /// Devices a test notification was queued for
    pub queued: usize,
}

/// Send a test notification to the signed-in user's devices.
#[utoipa::path(post, path = "/api/admin/push/test", tag = "admin", responses((status = 200, body = PushTestResult)))]
pub async fn test_push(State(s): State<AppState>, u: AdminUser) -> AppResult<Json<PushTestResult>> {
    crate::security::enforce(
        &s.pool,
        &format!("push:test:{}", u.id),
        10,
        3600,
        "Too many test notifications. Try again later.",
    )
    .await?;
    let key = format!("test:{}:{}", u.id, Uuid::new_v4());
    let payload = serde_json::json!({ "title": "Lakeview Stay", "body": "Notifications are working on this device.", "url": "/admin", "tag": "test" });
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "INSERT INTO notification_outbox (channel, dedupe_key, kind, recipient, subject, push_payload, is_alert)
         SELECT 'PUSH', $1 || ':' || id, 'test', id::text, 'Test', $2, true FROM push_subscriptions WHERE user_id = $3 RETURNING id",
    )
    .bind(&key)
    .bind(payload)
    .bind(u.id)
    .fetch_all(&s.pool)
    .await?;
    for id in &ids {
        crate::outbox::deliver(&s.pool, &s.mailer, *id).await;
    }
    Ok(Json(PushTestResult { queued: ids.len() }))
}

// ------------------------------------------------------------------ alerts

#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlertDto {
    pub id: Uuid,
    /// AIRBNB_CLASH | CALENDAR_SYNC_FAILING | NOTIFICATION_FAILED | REQUEST_EXPIRED
    pub kind: String,
    pub title: String,
    pub message: String,
    pub booking_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolved_by: Option<String>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AlertQuery {
    /// Include resolved alerts (default false)
    pub all: Option<bool>,
}

#[utoipa::path(get, path = "/api/admin/alerts", tag = "admin", params(AlertQuery), responses((status = 200, body = Vec<AlertDto>)))]
pub async fn alerts(
    State(s): State<AppState>,
    _u: AdminUser,
    Query(q): Query<AlertQuery>,
) -> AppResult<Json<Vec<AlertDto>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT a.id, a.kind, a.title, a.message, a.booking_id, a.created_at, a.resolved_at, u.email AS resolved_by
               FROM admin_alerts a LEFT JOIN users u ON u.id = a.resolved_by
              WHERE $1 OR a.resolved_at IS NULL ORDER BY a.resolved_at IS NOT NULL, a.created_at DESC LIMIT 200",
        )
        .bind(q.all.unwrap_or(false))
        .fetch_all(&s.pool)
        .await?,
    ))
}

#[utoipa::path(post, path = "/api/admin/alerts/{id}/resolve", tag = "admin", params(("id" = Uuid, Path)),
    responses((status = 200, body = AlertDto), (status = 409, body = crate::error::ErrorBody)))]
pub async fn resolve_alert(
    State(s): State<AppState>,
    u: AdminUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<AlertDto>> {
    let done: Option<Uuid> = sqlx::query_scalar("UPDATE admin_alerts SET resolved_at = now(), resolved_by = $2 WHERE id = $1 AND resolved_at IS NULL RETURNING id")
        .bind(id)
        .bind(u.id)
        .fetch_optional(&s.pool)
        .await?;
    let a: AlertDto = sqlx::query_as(
        "SELECT a.id, a.kind, a.title, a.message, a.booking_id, a.created_at, a.resolved_at, u.email AS resolved_by
           FROM admin_alerts a LEFT JOIN users u ON u.id = a.resolved_by WHERE a.id = $1",
    )
    .bind(id)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(|| AppError::not_found("Alert"))?;
    if done.is_none() {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "ALREADY_HANDLED",
            "Someone already resolved this alert.",
        )
        .with_data(serde_json::json!({ "resolvedBy": a.resolved_by })));
    }
    audit(
        &s.pool,
        Some(u.id),
        "alert.resolved",
        "AdminAlert",
        Some(id.to_string()),
        Some(serde_json::json!({ "kind": a.kind })),
        None,
    )
    .await;
    Ok(Json(a))
}
