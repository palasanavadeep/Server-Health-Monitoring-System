use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::api_key::{ApiKeyPermissions, ApiKeySecurity};
use domain::tenant_config::TenantConfig;
use domain::DomainError;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct CachedApiKeyEntry {
    pub client_id: String,
    pub key_id: String,
    pub permissions: ApiKeyPermissions,
    pub security: ApiKeySecurity,
    pub is_active: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub client_active: bool,
}

#[async_trait]
pub trait ApiKeyCachePort: Send + Sync {
    async fn get_or_load(
        &self,
        raw_api_key: &str,
        loader: Box<dyn FnOnce() -> BoxFuture<'static, Result<CachedApiKeyEntry, DomainError>> + Send>,
    ) -> Result<Arc<CachedApiKeyEntry>, DomainError>;

    async fn invalidate_by_key_id(&self, key_id: &str);
    async fn invalidate_by_raw_key(&self, raw_api_key: &str);
}

#[async_trait]
pub trait TenantConfigCachePort: Send + Sync {
    async fn get_or_load(
        &self,
        client_id: &str,
        loader: Box<dyn FnOnce() -> BoxFuture<'static, Result<TenantConfig, DomainError>> + Send>,
    ) -> Result<Arc<TenantConfig>, DomainError>;

    async fn invalidate(&self, client_id: &str);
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

#[async_trait]
pub trait QuotaTrackerPort: Send + Sync {
    async fn check_and_increment(
        &self,
        client_id: &str,
        quota: Option<i64>,
        increment: i64,
    ) -> Result<QuotaCheckResult, DomainError>;

    async fn prune_stale_entries(&self);
}
