//! Pure domain layer — zero infrastructure, HTTP, or database dependencies.

pub mod api_key;
pub mod client;
pub mod error;
pub mod ingest;
pub mod metrics;
pub mod role;
pub mod tenant_config;
pub mod updates;
pub mod user;

pub use error::DomainError;
