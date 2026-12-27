//! Application layer — business services, domain contracts, DTOs, and worker orchestration.
//!
//! Depends only on `domain` and `resilience`. Contains no database, broker, or HTTP framework code.

pub mod cache;
pub mod config;
pub mod dto;
pub mod health;
pub mod messaging;
pub mod repositories;
pub mod security;
pub mod services;
pub mod shutdown;
pub mod workers;
