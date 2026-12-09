//! HTTP layer: routes, middleware, OpenAPI.

pub mod account;
pub mod admin_bookings;
pub mod admin_coupons;
pub mod admin_flow;
pub mod admin_misc;
pub mod admin_notify;
pub mod admin_properties;
pub mod auth_routes;
pub mod dto;
pub mod pay;
pub mod public;
pub mod util;

use std::time::Duration;

use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderValue, Method, header};
use axum::middleware;
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;
use utoipa::OpenApi;

use crate::state::AppState;

#[derive(OpenApi)]
#[openapi(
    info(title = "Lakeview Stay API", version = "1.0.0", description = "Booking, availability and Airbnb iCal synchronisation for Lakeview Stay. Dates are YYYY-MM-DD; ranges are half-open [start, end)."),
    paths(
        public::health, public::settings, public::list_properties, public::get_property, public::get_availability, public::get_quote,
        public::amenities, public::reviews, public::request_booking, public::booking_terms, public::lookup_booking, public::ical_export, public::image, pay::get_pay, pay::submit_pay,
        auth_routes::login, auth_routes::logout, auth_routes::me, auth_routes::change_password,
        account::signup, account::verify, account::resend, account::login, account::logout, account::forgot, account::reset,
        account::me, account::update_me, account::change_password, account::bookings, account::booking_detail, account::cancel_booking,
        admin_misc::dashboard, admin_misc::get_settings, admin_misc::put_settings, admin_misc::list_reviews, admin_misc::create_review,
        admin_misc::update_review, admin_misc::delete_review, admin_misc::audit_logs, admin_misc::list_users, admin_misc::create_user, admin_misc::update_user,
        admin_bookings::list, admin_bookings::detail, admin_bookings::id_photo, admin_bookings::create, admin_bookings::confirm, admin_bookings::cancel, admin_bookings::complete,
        admin_bookings::update, admin_bookings::add_payment, admin_bookings::calendar, admin_bookings::create_block, admin_bookings::delete_block,
        admin_properties::list, admin_properties::get, admin_properties::create, admin_properties::update, admin_properties::delete,
        admin_properties::rotate_token, admin_properties::upload_images, admin_properties::reorder_images, admin_properties::update_image,
        admin_properties::delete_image, admin_properties::all_amenities, admin_properties::create_amenity, admin_properties::add_calendar,
        admin_properties::update_calendar, admin_properties::delete_calendar, admin_properties::sync_now, admin_properties::sync_everything,
        admin_properties::sync_logs,
        admin_flow::counts, admin_flow::inbox, admin_flow::payments_to_verify, admin_flow::checkins, admin_flow::approve, admin_flow::reject,
        admin_flow::verify_payment, admin_flow::reject_payment, admin_flow::balance_received,
        admin_notify::push_info, admin_coupons::list, admin_coupons::create, admin_coupons::update, admin_coupons::delete, admin_misc::put_bkash_qr, admin_flow::new_pay_link, pay::coupon, admin_notify::subscribe, admin_notify::unsubscribe, admin_notify::test_push, admin_notify::alerts, admin_notify::resolve_alert,
    ),
    tags(
        (name = "public", description = "Guest-facing endpoints"),
        (name = "calendar", description = "iCal export"),
        (name = "auth", description = "Administrator sessions (HttpOnly cookie)"),
        (name = "account", description = "Guest accounts and their own bookings (HttpOnly guest cookie)"),
        (name = "admin", description = "Requires an administrator session"),
        (name = "system")
    )
)]
pub struct ApiDoc;

async fn openapi_json(_u: crate::auth::AdminUser) -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

pub fn router(state: AppState) -> Router {
    let public = Router::new()
        .route("/api/settings", get(public::settings))
        .route("/api/properties", get(public::list_properties))
        .route("/api/properties/{slug}", get(public::get_property))
        .route(
            "/api/properties/{slug}/availability",
            get(public::get_availability),
        )
        .route("/api/properties/{slug}/quote", get(public::get_quote))
        .route("/api/amenities", get(public::amenities))
        .route("/api/reviews", get(public::reviews))
        // room for a shrunk ID photo in base64
        .route(
            "/api/bookings",
            post(public::request_booking).layer(DefaultBodyLimit::max(
                crate::booking::details::MAX_ID_PHOTO_BYTES / 3 * 4 + 64 * 1024,
            )),
        )
        .route("/api/booking-terms", get(public::booking_terms))
        .route("/api/bookings/lookup", post(public::lookup_booking))
        .route(
            "/api/pay/{reference}",
            get(pay::get_pay).post(pay::submit_pay),
        )
        .route("/api/pay/{reference}/coupon", post(pay::coupon))
        .route("/api/ical/{token}", get(public::ical_export))
        .route("/api/images/{id}", get(public::image))
        // The spec lists admin routes, so it is only served to signed-in administrators.
        // (Type generation uses `lakeviewstay-api openapi` instead.)
        .route("/api/openapi.json", get(openapi_json));

    let auth = Router::new()
        .route("/api/auth/login", post(auth_routes::login))
        .route("/api/auth/logout", post(auth_routes::logout))
        .route("/api/auth/me", get(auth_routes::me))
        .route("/api/auth/password", post(auth_routes::change_password));

    let account = Router::new()
        .route("/api/account/signup", post(account::signup))
        .route("/api/account/verify", post(account::verify))
        .route("/api/account/resend", post(account::resend))
        .route("/api/account/login", post(account::login))
        .route("/api/account/logout", post(account::logout))
        .route("/api/account/forgot", post(account::forgot))
        .route("/api/account/reset", post(account::reset))
        .route(
            "/api/account/me",
            get(account::me).patch(account::update_me),
        )
        .route("/api/account/password", post(account::change_password))
        .route("/api/account/bookings", get(account::bookings))
        .route(
            "/api/account/bookings/{reference}",
            get(account::booking_detail),
        )
        .route(
            "/api/account/bookings/{reference}/cancel",
            post(account::cancel_booking),
        )
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ));

    use admin_bookings as b;
    use admin_misc as m;
    use admin_properties as p;
    let admin = Router::new()
        .route("/api/admin/dashboard", get(m::dashboard))
        .route(
            "/api/admin/settings",
            get(m::get_settings).put(m::put_settings),
        )
        .route(
            "/api/admin/reviews",
            get(m::list_reviews).post(m::create_review),
        )
        .route(
            "/api/admin/reviews/{id}",
            patch(m::update_review).delete(m::delete_review),
        )
        .route("/api/admin/audit-logs", get(m::audit_logs))
        .route("/api/admin/users", get(m::list_users).post(m::create_user))
        .route("/api/admin/users/{id}", patch(m::update_user))
        .route("/api/admin/bookings", get(b::list).post(b::create))
        .route("/api/admin/bookings/{id}", get(b::detail).patch(b::update))
        .route("/api/admin/bookings/{id}/id-photo", get(b::id_photo))
        .route("/api/admin/bookings/{id}/confirm", post(b::confirm))
        .route("/api/admin/bookings/{id}/cancel", post(b::cancel))
        .route("/api/admin/bookings/{id}/complete", post(b::complete))
        .route(
            "/api/admin/bookings/{id}/approve",
            post(admin_flow::approve),
        )
        .route("/api/admin/bookings/{id}/reject", post(admin_flow::reject))
        .route(
            "/api/admin/bookings/{id}/verify-payment",
            post(admin_flow::verify_payment),
        )
        .route(
            "/api/admin/bookings/{id}/reject-payment",
            post(admin_flow::reject_payment),
        )
        .route(
            "/api/admin/bookings/{id}/pay-link",
            post(admin_flow::new_pay_link),
        )
        .route(
            "/api/admin/coupons",
            get(admin_coupons::list).post(admin_coupons::create),
        )
        .route(
            "/api/admin/coupons/{id}",
            put(admin_coupons::update).delete(admin_coupons::delete),
        )
        .route(
            "/api/admin/settings/bkash-qr",
            put(m::put_bkash_qr).layer(DefaultBodyLimit::max(3 * 1024 * 1024)),
        )
        .route(
            "/api/admin/bookings/{id}/balance-received",
            post(admin_flow::balance_received),
        )
        .route("/api/admin/counts", get(admin_flow::counts))
        .route("/api/admin/push", get(admin_notify::push_info))
        .route("/api/admin/push/subscribe", post(admin_notify::subscribe))
        .route(
            "/api/admin/push/unsubscribe",
            post(admin_notify::unsubscribe),
        )
        .route("/api/admin/push/test", post(admin_notify::test_push))
        .route("/api/admin/alerts", get(admin_notify::alerts))
        .route(
            "/api/admin/alerts/{id}/resolve",
            post(admin_notify::resolve_alert),
        )
        .route("/api/admin/inbox", get(admin_flow::inbox))
        .route(
            "/api/admin/payments-to-verify",
            get(admin_flow::payments_to_verify),
        )
        .route("/api/admin/checkins", get(admin_flow::checkins))
        .route("/api/admin/bookings/{id}/payments", post(b::add_payment))
        .route("/api/admin/calendar", get(b::calendar))
        .route("/api/admin/blocks", post(b::create_block))
        .route("/api/admin/blocks/{id}", delete(b::delete_block))
        .route("/api/admin/properties", get(p::list).post(p::create))
        .route(
            "/api/admin/properties/{id}",
            get(p::get).put(p::update).delete(p::delete),
        )
        .route(
            "/api/admin/properties/{id}/ical-token",
            post(p::rotate_token),
        )
        .route(
            "/api/admin/properties/{id}/images",
            post(p::upload_images).layer(DefaultBodyLimit::max(
                crate::images::MAX_IMAGE_BYTES * 20 + 1024 * 1024,
            )),
        )
        .route(
            "/api/admin/properties/{id}/images/order",
            put(p::reorder_images),
        )
        .route(
            "/api/admin/images/{id}",
            patch(p::update_image).delete(p::delete_image),
        )
        .route(
            "/api/admin/amenities",
            get(p::all_amenities).post(p::create_amenity),
        )
        .route(
            "/api/admin/properties/{id}/calendars",
            post(p::add_calendar),
        )
        .route("/api/admin/calendars/sync", post(p::sync_everything))
        .route(
            "/api/admin/calendars/{id}",
            patch(p::update_calendar).delete(p::delete_calendar),
        )
        .route("/api/admin/calendars/{id}/sync", post(p::sync_now))
        .route("/api/admin/calendars/{id}/logs", get(p::sync_logs))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ));

    let origins: Vec<HeaderValue> = state
        .config
        .allowed_origins
        .iter()
        .filter_map(|o| o.parse().ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::CONTENT_TYPE])
        .allow_credentials(true)
        .max_age(Duration::from_secs(3600));

    Router::new()
        .route("/healthz", get(public::health))
        .merge(public)
        .merge(auth)
        .merge(account)
        .merge(admin)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::security::csrf_origin_check,
        ))
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(cors)
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(60),
        ))
        .layer(TraceLayer::new_for_http())
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .with_state(state)
}
