//! Pure domain layer — zero infrastructure, HTTP, or database dependencies.
//!
//! Organized cleanly by responsibility:
//! - `entities`: Core persistent business entities (`User`, `Client`, `ApiKey`)
//! - `config`: Tenant configuration models (`TenantConfig`)
//! - `security`: Authorization & network policies (`Role`, `AuthPrincipal`, `IpAllowList`)
//! - `telemetry`: Event ingestion & analytics metric models (`HitEvent`, `OverallStats`, etc.)
//! - `shared`: Typed identifiers, secrets, and composable `AuditMetadata`

pub mod config;
pub mod entities;
pub mod error;
pub mod security;
pub mod shared;
pub mod telemetry;

pub use error::DomainError;
pub use security::AuthPrincipal;
pub use shared::{ApiKeyHash, AuditMetadata, ClientId, KeyId, PasswordHash, UserId};
