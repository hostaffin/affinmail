pub mod admin;
pub mod api_keys;
pub mod auth;
pub mod batch;
pub mod client;
pub mod domain;
pub mod health;
pub mod import_mail;
pub mod infra;
pub mod provision;
pub mod security;

pub fn db_error<E: std::fmt::Display>(e: E) -> &'static str {
    eprintln!("database error: {e}");
    "database error"
}
