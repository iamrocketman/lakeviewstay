//! Lakeview Stay API binary.
//!
//!   lakeviewstay-api                 run migrations, start the server and the sync scheduler
//!   lakeviewstay-api migrate         apply database migrations and exit
//!   lakeviewstay-api seed            insert amenities and placeholder properties (idempotent)
//!   lakeviewstay-api create-admin    create/reset an admin from ADMIN_EMAIL / ADMIN_PASSWORD
//!   lakeviewstay-api sync            run one calendar sync and exit
//!   lakeviewstay-api openapi         print the OpenAPI document
//!   lakeviewstay-api vapid-keys      print a new key pair for push notifications

use std::sync::Arc;

use lakeviewstay_api::calendar::fetch::{FeedSource, HttpFeedSource};
use lakeviewstay_api::config::Config;
use lakeviewstay_api::notify::Mailer;
use lakeviewstay_api::state::AppState;
use lakeviewstay_api::{auth, calendar, http, seed};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;
use utoipa::OpenApi;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let json_logs = std::env::var("LOG_FORMAT")
        .map(|v| v == "json")
        .unwrap_or(false);
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info,sqlx=warn"));
    if json_logs {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    let cmd = std::env::args().nth(1).unwrap_or_else(|| "serve".into());
    if cmd == "openapi" {
        println!("{}", http::ApiDoc::openapi().to_pretty_json()?);
        return Ok(());
    }
    if cmd == "vapid-keys" {
        // Printed once for the operator to copy into the environment; never logged.
        let (public, private) = lakeviewstay_api::webpush::Vapid::generate();
        println!(
            "VAPID_PUBLIC_KEY={public}\nVAPID_PRIVATE_KEY={private}\nVAPID_SUBJECT=mailto:you@example.com"
        );
        return Ok(());
    }

    let cfg = Config::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(cfg.db_max_connections)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(&cfg.database_url)
        .await?;

    match cmd.as_str() {
        "migrate" => {
            sqlx::migrate!("./migrations").run(&pool).await?;
            println!("✓ migrations applied");
        }
        "seed" => {
            sqlx::migrate!("./migrations").run(&pool).await?;
            seed::run(&pool).await?;
        }
        "create-admin" => {
            let email =
                std::env::var("ADMIN_EMAIL").map_err(|_| anyhow::anyhow!("set ADMIN_EMAIL"))?;
            let password = std::env::var("ADMIN_PASSWORD")
                .map_err(|_| anyhow::anyhow!("set ADMIN_PASSWORD (min 12 chars)"))?;
            let created =
                auth::upsert_admin(&pool, &email, &password, Some("Administrator")).await?;
            println!(
                "✓ admin {} {}",
                email.trim().to_lowercase(),
                if created {
                    "created"
                } else {
                    "password reset (sessions revoked)"
                }
            );
        }
        "sync" => {
            let feeds = HttpFeedSource::default();
            for r in calendar::sync::sync_all(&pool, &feeds, "cli").await {
                println!(
                    "{} {} {:?}",
                    r.calendar_id,
                    if r.ok { "ok" } else { "FAILED" },
                    r.message
                );
            }
        }
        "serve" => {
            sqlx::migrate!("./migrations").run(&pool).await?;
            let feeds: Arc<dyn FeedSource> = Arc::new(HttpFeedSource::default());
            let state = AppState {
                pool: pool.clone(),
                config: Arc::new(cfg.clone()),
                feeds: feeds.clone(),
                mailer: Arc::new(Mailer::new(&cfg)),
            };
            lakeviewstay_api::outbox::spawn_worker(pool.clone(), state.mailer.clone());
            if std::env::var("DISABLE_SCHEDULER")
                .map(|v| v != "1")
                .unwrap_or(true)
            {
                calendar::scheduler::spawn(pool.clone(), feeds, cfg.sync_interval);
                tracing::info!(
                    every_minutes = cfg.sync_interval.as_secs() / 60,
                    "calendar sync scheduler started"
                );
            }
            if cfg.client_ip_header.is_none() {
                tracing::warn!(
                    "CLIENT_IP_HEADER not set — per-IP rate limits are disabled (per-email limits still apply)"
                );
            }
            if cfg.resend_api_key.is_none() {
                tracing::warn!("RESEND_API_KEY not set — email notifications are disabled");
            }
            let app = http::router(state);
            let listener = tokio::net::TcpListener::bind(&cfg.bind_addr).await?;
            tracing::info!(addr = %cfg.bind_addr, "Lakeview Stay API listening");
            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown())
                .await?;
        }
        other => anyhow::bail!("unknown command: {other}"),
    }
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down");
}
