use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use dashmap::DashMap;
use moka::future::Cache;
use sha2::{Digest, Sha256};

use domain::tenant_config::TenantConfig;
use domain::DomainError;

use crate::ports::cache::{
    ApiKeyCachePort, BoxFuture, CachedApiKeyEntry, QuotaCheckResult, QuotaTrackerPort,
    TenantConfigCachePort,
};

/// In-process L1 API key cache using `moka::future::Cache` with single-flight loading
/// and a secondary `key_id -> key_hash` index for instant revocation by `key_id`.
pub struct InMemoryApiKeyCache {
    inner: Cache<String, Arc<CachedApiKeyEntry>>,
    key_id_index: DashMap<String, String>,
}

impl InMemoryApiKeyCache {
    pub fn new(ttl_secs: u64, max_capacity: u64) -> Self {
        Self {
            inner: Cache::builder()
                .time_to_live(Duration::from_secs(ttl_secs))
                .max_capacity(max_capacity)
                .build(),
            key_id_index: DashMap::new(),
        }
    }

    pub fn hash_key(raw_api_key: &str) -> String {
        let digest = Sha256::digest(raw_api_key.as_bytes());
        hex::encode(digest)
    }
}

#[async_trait]
impl ApiKeyCachePort for InMemoryApiKeyCache {
    async fn get_or_load(
        &self,
        raw_api_key: &str,
        loader: Box<
            dyn FnOnce() -> BoxFuture<'static, Result<CachedApiKeyEntry, DomainError>> + Send,
        >,
    ) -> Result<Arc<CachedApiKeyEntry>, DomainError> {
        let key_hash = Self::hash_key(raw_api_key);
        let entry = self
            .inner
            .try_get_with(key_hash.clone(), async move { loader().await.map(Arc::new) })
            .await
            .map_err(|e| DomainError::internal(e.to_string()))?;

        self.key_id_index.insert(entry.key_id.clone(), key_hash);
        Ok(entry)
    }

    async fn invalidate_by_key_id(&self, key_id: &str) {
        if let Some((_, key_hash)) = self.key_id_index.remove(key_id) {
            self.inner.invalidate(&key_hash).await;
        }
    }

    async fn invalidate_by_raw_key(&self, raw_api_key: &str) {
        let key_hash = Self::hash_key(raw_api_key);
        self.inner.invalidate(&key_hash).await;
    }
}

/// In-process L1 tenant config cache using `moka::future::Cache`.
pub struct InMemoryTenantConfigCache {
    inner: Cache<String, Arc<TenantConfig>>,
}

impl InMemoryTenantConfigCache {
    pub fn new(ttl_secs: u64, max_capacity: u64) -> Self {
        Self {
            inner: Cache::builder()
                .time_to_live(Duration::from_secs(ttl_secs))
                .max_capacity(max_capacity)
                .build(),
        }
    }
}

#[async_trait]
impl TenantConfigCachePort for InMemoryTenantConfigCache {
    async fn get_or_load(
        &self,
        client_id: &str,
        loader: Box<dyn FnOnce() -> BoxFuture<'static, Result<TenantConfig, DomainError>> + Send>,
    ) -> Result<Arc<TenantConfig>, DomainError> {
        self.inner
            .try_get_with(client_id.to_string(), async move {
                loader().await.map(Arc::new)
            })
            .await
            .map_err(|e| DomainError::internal(e.to_string()))
    }

    async fn invalidate(&self, client_id: &str) {
        self.inner.invalidate(client_id).await;
    }
}

/// In-process fallback daily ingest quota tracker (`DashMap` + `AtomicI64`).
/// Used when Redis is not configured or as an L1 fallback.
pub struct InMemoryQuotaTracker {
    counters: DashMap<String, Arc<AtomicI64>>,
}

impl InMemoryQuotaTracker {
    pub fn new() -> Self {
        Self {
            counters: DashMap::new(),
        }
    }
}

impl Default for InMemoryQuotaTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl QuotaTrackerPort for InMemoryQuotaTracker {
    async fn check_and_increment(
        &self,
        client_id: &str,
        quota: Option<i64>,
        increment: i64,
    ) -> Result<QuotaCheckResult, DomainError> {
        let Some(limit) = quota else {
            return Ok(QuotaCheckResult::Unlimited);
        };

        let today = Utc::now().format("%Y-%m-%d").to_string();
        let key = format!("{client_id}:{today}");

        let count = self
            .counters
            .entry(key)
            .or_insert_with(|| Arc::new(AtomicI64::new(0)))
            .fetch_add(increment, Ordering::Relaxed)
            + increment;

        if count > limit {
            Ok(QuotaCheckResult::Exceeded { count, limit })
        } else {
            Ok(QuotaCheckResult::Allowed { count })
        }
    }

    async fn prune_stale_entries(&self) {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        self.counters.retain(|key, _| key.ends_with(&today));
    }
}
