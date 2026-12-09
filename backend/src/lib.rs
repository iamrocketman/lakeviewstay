//! Lakeview Stay API — modular monolith. Rust owns all business logic and data access.
pub mod alerts;
pub mod auth;
pub mod booking;
pub mod calendar;
pub mod config;
pub mod dates;
pub mod error;
pub mod guest;
pub mod http;
pub mod images;
pub mod notify;
pub mod outbox;
pub mod reminders;
pub mod security;
pub mod seed;
pub mod state;
pub mod webpush;
