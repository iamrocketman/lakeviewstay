//! Rate limiting (Postgres-backed so it holds across instances), client IP, CSRF origin
//! checks and audit logging.

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, TimeZone, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppError;
use crate::state::AppState;

/// Fixed-window counter. Returns true when the request is allowed.
pub async fn rate_limit(
    pool: &PgPool,
    key: &str,
    limit: i32,
    window_secs: i64,
) -> sqlx::Result<bool> {
    let now = Utc::now().timestamp();
    let window_start: DateTime<Utc> = Utc
        .timestamp_opt(now - now.rem_euclid(window_secs), 0)
        .unwrap();
    let count: i32 = sqlx::query_scalar(
        "INSERT INTO rate_limits (key, window_start, count) VALUES ($1, $2, 1)
         ON CONFLICT (key, window_start) DO UPDATE SET count = rate_limits.count + 1
         RETURNING count",
    )
    .bind(key)
    .bind(window_start)
    .fetch_one(pool)
    .await?;
    Ok(count <= limit)
}

pub async fn enforce(
    pool: &PgPool,
    key: &str,
    limit: i32,
    window_secs: i64,
    msg: &str,
) -> Result<(), AppError> {
    if rate_limit(pool, key, limit, window_secs).await? {
        Ok(())
    } else {
        Err(AppError::too_many(msg))
    }
}

/// Client IP from the configured edge header (leftmost entry), else "unknown".
/// The visitor's IP from the configured proxy header (first entry), or None when the header
/// is not configured or absent. Callers skip IP-keyed rate limits when None, rather than
/// putting every visitor into one shared bucket.
pub fn client_ip(headers: &HeaderMap, header_name: Option<&str>) -> Option<String> {
    header_name
        .and_then(|h| headers.get(h))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().chars().take(64).collect())
        .filter(|s: &String| !s.is_empty())
}

/// CSRF defence for cookie-authenticated, state-changing requests: if the browser sent an
/// Origin (all modern browsers do for POST/PUT/PATCH/DELETE), it must be allow-listed.
/// Combined with SameSite=Lax cookies. Server-to-server calls (no Origin) pass.
pub async fn csrf_origin_check(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let m = req.method();
    if m != Method::GET && m != Method::HEAD && m != Method::OPTIONS {
        let origin = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok());
        let fetch_site = req
            .headers()
            .get("sec-fetch-site")
            .and_then(|v| v.to_str().ok());
        let allowed = match origin {
            Some("null") => false,
            Some(o) => state
                .config
                .allowed_origins
                .iter()
                .any(|a| a == o.trim_end_matches('/')),
            None => fetch_site != Some("cross-site"),
        };
        if !allowed {
            return AppError::forbidden("Cross-site request blocked").into_response();
        }
    }
    next.run(req).await
}

pub async fn audit(
    pool: &PgPool,
    user_id: Option<Uuid>,
    action: &str,
    entity_type: &str,
    entity_id: Option<String>,
    details: Option<serde_json::Value>,
    ip: Option<&str>,
) {
    let r = sqlx::query("INSERT INTO audit_logs (user_id, action, entity_type, entity_id, details, ip) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(user_id)
        .bind(action)
        .bind(entity_type)
        .bind(entity_id)
        .bind(details)
        .bind(ip)
        .execute(pool)
        .await;
    if let Err(e) = r {
        tracing::error!(error = %e, action, "audit log write failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ip_header() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", "203.0.113.9, 10.0.0.1".parse().unwrap());
        assert_eq!(
            client_ip(&h, Some("x-forwarded-for")).as_deref(),
            Some("203.0.113.9")
        );
        assert_eq!(client_ip(&h, None), None);
        assert_eq!(client_ip(&h, Some("fly-client-ip")), None);
    }
}
