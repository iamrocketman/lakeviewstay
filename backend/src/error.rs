//! One error contract for the whole API: `{ "code", "message", "field"?, ... }`.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    /// Machine-readable error code, e.g. DATES_UNAVAILABLE
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Per-field validation messages
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Value>,
    /// Extra data (e.g. fresh unavailable ranges after a conflict)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Boxed to keep `Result<T, AppError>` small.
    #[error("{}", .0.message)]
    Coded(Box<Coded>),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

#[derive(Debug)]
pub struct Coded {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub field: Option<String>,
    pub errors: Option<Value>,
    pub data: Option<Value>,
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        AppError::Coded(Box::new(Coded {
            status,
            code,
            message: message.into(),
            field: None,
            errors: None,
            data: None,
        }))
    }
    pub fn with_field(mut self, f: impl Into<String>) -> Self {
        if let AppError::Coded(c) = &mut self {
            c.field = Some(f.into());
        }
        self
    }
    pub fn with_data(mut self, d: Value) -> Self {
        if let AppError::Coded(c) = &mut self {
            c.data = Some(d);
        }
        self
    }
    pub fn validation(errors: Value) -> Self {
        AppError::Coded(Box::new(Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code: "VALIDATION_FAILED",
            message: "Please check the highlighted fields.".into(),
            field: None,
            errors: Some(errors),
            data: None,
        }))
    }
    pub fn not_found(what: &str) -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            format!("{what} not found"),
        )
    }
    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "UNAUTHENTICATED",
            "Please sign in",
        )
    }
    pub fn forbidden(msg: &str) -> Self {
        Self::new(StatusCode::FORBIDDEN, "FORBIDDEN", msg)
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "BAD_REQUEST", msg)
    }
    pub fn too_many(msg: &str) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", msg)
    }
    pub fn code(&self) -> Option<&'static str> {
        match self {
            AppError::Coded(c) => Some(c.code),
            _ => None,
        }
    }
}

/// SQLSTATE of a database error, if any.
pub fn sqlstate(e: &sqlx::Error) -> Option<String> {
    e.as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.to_string())
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::Coded(c) => {
                let Coded {
                    status,
                    code,
                    message,
                    field,
                    errors,
                    data,
                } = *c;
                (
                    status,
                    Json(ErrorBody {
                        code,
                        message,
                        field,
                        errors,
                        data,
                    }),
                )
                    .into_response()
            }
            AppError::Db(e) => {
                // Never leak SQL details to clients.
                match sqlstate(&e).as_deref() {
                    Some("23P01") => AppError::new(
                        StatusCode::CONFLICT,
                        "DATES_UNAVAILABLE",
                        "Those dates overlap a confirmed booking",
                    )
                    .into_response(),
                    Some("23505") => AppError::new(
                        StatusCode::CONFLICT,
                        "DUPLICATE",
                        "A record with that value already exists",
                    )
                    .into_response(),
                    Some("23503") => AppError::new(
                        StatusCode::CONFLICT,
                        "IN_USE",
                        "This record is referenced by other data",
                    )
                    .into_response(),
                    _ => {
                        tracing::error!(error = %e, "database error");
                        internal()
                    }
                }
            }
            AppError::Other(e) => {
                tracing::error!(error = ?e, "internal error");
                internal()
            }
        }
    }
}

fn internal() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorBody {
            code: "INTERNAL",
            message: "Something went wrong. Please try again.".into(),
            field: None,
            errors: None,
            data: None,
        }),
    )
        .into_response()
}
