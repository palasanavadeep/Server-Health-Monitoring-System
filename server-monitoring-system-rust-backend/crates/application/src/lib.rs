//! Application layer — use-cases, ports (traits), DTOs, and worker orchestration.
//!
//! Depends ONLY on `domain` and `resilience`. Zero database, broker, or HTTP framework deps.

pub mod cache;
pub mod config;
pub mod dto;
pub mod ports;
pub mod security;
pub mod services;
pub mod workers;
