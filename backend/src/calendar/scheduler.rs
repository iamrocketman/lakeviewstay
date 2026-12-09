//! In-process scheduled synchronisation (the API is a long-running server).
//! A session-level `pg_try_advisory_lock` ensures only one instance syncs at a time when
//! the service is scaled out.

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;

use super::fetch::FeedSource;
use super::sync::sync_all;
use crate::booking::service::auto_complete;

const SCHEDULER_LOCK_KEY: i64 = 0x1515_7A75_0001;

pub fn spawn(pool: PgPool, source: Arc<dyn FeedSource>, every: Duration) {
    tokio::spawn(async move {
        // small initial delay so startup/migrations finish first
        tokio::time::sleep(Duration::from_secs(20)).await;
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = run_once(&pool, source.as_ref()).await {
                tracing::error!(error = %e, "scheduled sync run failed");
            }
        }
    });
}

pub async fn run_once(pool: &PgPool, source: &dyn FeedSource) -> sqlx::Result<()> {
    // Hold a dedicated connection for the session-level lock.
    let mut conn = pool.acquire().await?;
    let got: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(SCHEDULER_LOCK_KEY)
        .fetch_one(&mut *conn)
        .await?;
    if !got {
        tracing::info!("another instance is syncing; skipping");
        return Ok(());
    }
    let results = sync_all(pool, source, "scheduled").await;
    let failed = results.iter().filter(|r| !r.ok).count();
    tracing::info!(
        calendars = results.len(),
        failed,
        "scheduled calendar sync finished"
    );
    match auto_complete(pool, chrono::Utc::now()).await {
        Ok(n) if n > 0 => tracing::info!(completed = n, "auto-completed past bookings"),
        Err(e) => tracing::warn!(error = %e, "auto-complete failed"),
        _ => {}
    }
    // Housekeeping
    let _ = sqlx::query("DELETE FROM rate_limits WHERE window_start < now() - interval '1 day'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM sessions WHERE expires_at < now()")
        .execute(pool)
        .await;
    if let Ok(mut conn) = pool.acquire().await {
        match crate::booking::flow::expire_stale_holds(&mut conn, None).await {
            Ok(v) if !v.is_empty() => tracing::info!(released = v.len(), "released unpaid holds"),
            Err(e) => tracing::warn!(error = %e, "releasing unpaid holds failed"),
            _ => {}
        }
    }
    match crate::booking::details::purge_old_id_photos(pool).await {
        Ok(n) if n > 0 => tracing::info!(purged = n, "deleted old guest ID photos"),
        Err(e) => tracing::warn!(error = %e, "ID photo purge failed"),
        _ => {}
    }
    let _ =
        sqlx::query("DELETE FROM calendar_sync_logs WHERE started_at < now() - interval '90 days'")
            .execute(pool)
            .await;
    sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(SCHEDULER_LOCK_KEY)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
