use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Request};
use axum::http::HeaderMap;
use chrono::NaiveDate;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::error::AppError;
use crate::state::AppState;

/// JSON body extractor that reports problems in the API's error format.
pub struct ApiJson<T>(pub T);

impl<T: DeserializeOwned> FromRequest<AppState> for ApiJson<T> {
    type Rejection = AppError;
    async fn from_request(req: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(v)) => Ok(ApiJson(v)),
            Err(e) => Err(match e {
                JsonRejection::MissingJsonContentType(_) => {
                    AppError::bad_request("Expected a JSON body")
                }
                other if other.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE => {
                    AppError::new(
                        axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                        "TOO_LARGE",
                        "That upload is too large. Please choose a smaller photo (max 5 MB).",
                    )
                }
                other => AppError::bad_request(format!(
                    "Invalid request body: {}",
                    other.body_text().chars().take(200).collect::<String>()
                )),
            }),
        }
    }
}

/// Collects per-field validation errors.
#[derive(Default)]
pub struct Errors(Map<String, Value>);

impl Errors {
    pub fn add(&mut self, field: &str, msg: impl Into<String>) {
        self.0
            .entry(field.to_string())
            .or_insert_with(|| Value::String(msg.into()));
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn finish(self) -> Result<(), AppError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(AppError::validation(Value::Object(self.0)))
        }
    }
}

/// Trim and strip control characters (keeps \n and \t).
pub fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn text(e: &mut Errors, field: &str, v: &str, min: usize, max: usize) -> String {
    let s = clean(v);
    let n = s.chars().count();
    if n < min {
        e.add(
            field,
            if min <= 1 {
                "This field is required".to_string()
            } else {
                format!("Must be at least {min} characters")
            },
        );
    } else if n > max {
        e.add(field, format!("Must be at most {max} characters"));
    }
    s
}

pub fn opt_text(e: &mut Errors, field: &str, v: &Option<String>, max: usize) -> Option<String> {
    v.as_deref()
        .map(|s| text(e, field, s, 0, max))
        .filter(|s| !s.is_empty())
}

pub fn email(e: &mut Errors, field: &str, v: &str) -> String {
    let s = clean(v).to_lowercase();
    let valid = s.len() <= 200
        && s.split_once('@').is_some_and(|(l, d)| {
            !l.is_empty()
                && d.contains('.')
                && !d.starts_with('.')
                && !d.ends_with('.')
                && !s.contains(char::is_whitespace)
        });
    if !valid {
        e.add(field, "Enter a valid email address");
    }
    s
}

pub fn phone(e: &mut Errors, field: &str, v: &str) -> String {
    let s: String = clean(v)
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')'))
        .collect();
    let digits = s.strip_prefix('+').unwrap_or(&s);
    if !(8..=15).contains(&digits.len()) || !digits.chars().all(|c| c.is_ascii_digit()) {
        e.add(field, "Enter a valid phone number, e.g. +8801XXXXXXXXX");
    }
    s
}

pub fn date(e: &mut Errors, field: &str, v: &str) -> Option<NaiveDate> {
    match NaiveDate::parse_from_str(v.trim(), "%Y-%m-%d") {
        Ok(d) => Some(d),
        Err(_) => {
            e.add(field, "Enter a valid date (YYYY-MM-DD)");
            None
        }
    }
}

pub fn int_range(e: &mut Errors, field: &str, v: i64, min: i64, max: i64) -> i64 {
    if v < min || v > max {
        e.add(field, format!("Must be between {min} and {max}"));
    }
    v
}

pub fn ip(headers: &HeaderMap, state: &AppState) -> Option<String> {
    crate::security::client_ip(headers, state.config.client_ip_header.as_deref())
}

pub fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validators() {
        let mut e = Errors::default();
        assert_eq!(
            email(&mut e, "a", " Guest@Example.COM "),
            "guest@example.com"
        );
        assert_eq!(phone(&mut e, "p", "+880 1712-345678"), "+8801712345678");
        assert!(e.finish().is_ok());
        let mut e = Errors::default();
        email(&mut e, "a", "nope");
        phone(&mut e, "p", "12ab");
        date(&mut e, "d", "2026-02-30");
        text(&mut e, "n", " x ", 2, 10);
        let err = e.finish().unwrap_err();
        assert_eq!(err.code(), Some("VALIDATION_FAILED"));
        assert_eq!(clean("a\u{0000}b\u{0007} "), "ab");
    }
}
