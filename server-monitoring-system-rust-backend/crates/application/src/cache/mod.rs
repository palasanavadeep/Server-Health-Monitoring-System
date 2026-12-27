pub mod in_memory;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use domain::config::TenantConfig;
use domain::entities::ApiKeyAccessRecord;
use domain::{ApiKeyHash, ClientId, DomainError, KeyId};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type ApiKeyLoader = Box<
    dyn FnOnce() -> BoxFuture<'static, Result<Option<ApiKeyAccessRecord>, DomainError>> + Send,
>;
pub type TenantConfigLoader =
    Box<dyn FnOnce() -> BoxFuture<'static, Result<TenantConfig, DomainError>> + Send>;

/// Distributed-aware lookup and invalidation contract for hashed API key access records.
#[async_trait]
pub trait ApiKeyCache: Send + Sync {
    async fn get_or_load(
        &self,
        key_hash: &ApiKeyHash,
        loader: ApiKeyLoader,
    ) -> Result<Option<Arc<ApiKeyAccessRecord>>, DomainError>;

    async fn invalidate_by_key_id(&self, key_id: &KeyId);
    async fn invalidate_by_key_hash(&self, key_hash: &ApiKeyHash);
}

/// Distributed-aware cache contract for per-tenant configuration.
#[async_trait]
pub trait TenantConfigCache: Send + Sync {
    async fn get_or_load(
        &self,
        client_id: &ClientId,
        loader: TenantConfigLoader,
    ) -> Result<Arc<TenantConfig>, DomainError>;

    async fn invalidate(&self, client_id: &ClientId);
}

#[derive(Debug, Clone)]
pub enum QuotaCheckResult {
    Unlimited,
    Allowed { count: i64 },
    Exceeded { count: i64, limit: i64 },
}

impl QuotaCheckResult {
    pub fn is_allowed(&self) -> bool {
        !matches!(self, QuotaCheckResult::Exceeded { .. })
    }
}

/// Enforces per-tenant daily ingest quotas.
#[async_trait]
pub trait QuotaTracker: Send + Sync {
    async fn check_and_increment(
        &self,
        client_id: &ClientId,
        quota: Option<i64>,
        increment: i64,
    ) -> Result<QuotaCheckResult, DomainError>;
}

#[derive(Debug, Clone)]
pub struct RateLimitDecision {
    pub allowed: bool,
    pub remaining: u64,
    pub retry_after_secs: u64,
}

/// Distributed sliding/fixed-window rate limiter contract for HTTP routes.
#[async_trait]
pub trait RateLimiter: Send + Sync {
    async fn check_and_increment(
        &self,
        subject: &str,
        max_requests: u64,
        window_ms: u64,
    ) -> RateLimitDecision;
}
