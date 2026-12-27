use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use chrono::Utc;
use dashmap::DashMap;
use moka::future::Cache;
use moka::Expiry;
use sha2::{Digest, Sha256};

use domain::config::TenantConfig;
use domain::entities::ApiKeyAccessRecord;
use domain::{ApiKeyHash, ClientId, DomainError, KeyId};

use crate::cache::{
    ApiKeyCache, ApiKeyLoader, QuotaCheckResult, QuotaTracker, RateLimitDecision, RateLimiter,
    TenantConfigCache, TenantConfigLoader,
};

const NEGATIVE_CACHE_TTL_SECS: u64 = 10;

/// Compute the canonical SHA-256 hex digest for a raw API key secret.
pub fn hash_api_key(raw_api_key: &str) -> ApiKeyHash {
    let digest = Sha256::digest(raw_api_key.as_bytes());
    ApiKeyHash::new(hex::encode(digest))
}

#[derive(Clone)]
enum CachedKeyState {
    Found(Arc<ApiKeyAccessRecord>),
    Missing,
}

struct ApiKeyExpiry {
    positive_ttl: Duration,
    negative_ttl: Duration,
}

impl Expiry<ApiKeyHash, CachedKeyState> for ApiKeyExpiry {
    fn expire_after_create(
        &self,
        _key: &ApiKeyHash,
        value: &CachedKeyState,
        _current_time: Instant,
    ) -> Option<Duration> {
        match value {
            CachedKeyState::Found(_) => Some(self.positive_ttl),
            CachedKeyState::Missing => Some(self.negative_ttl),
        }
    }
}

/// In-process L1 API key cache using a single `moka::future::Cache` with:
/// - true single-flight coalescing (`try_get_with`) across both hits and negative lookups
/// - per-variant TTL (`ttl_secs` for hits, 10s negative cache for unknown keys)
/// - automatic `key_id_index` cleanup via eviction listener (no unbounded map growth)
pub struct InMemoryApiKeyCache {
    cache: Cache<ApiKeyHash, CachedKeyState>,
    key_id_index: Arc<DashMap<KeyId, ApiKeyHash>>,
}

impl InMemoryApiKeyCache {
    pub fn new(ttl_secs: u64, max_capacity: u64) -> Self {
        let key_id_index = Arc::new(DashMap::new());
        let index_for_evict = key_id_index.clone();

        let cache = Cache::builder()
            .expire_after(ApiKeyExpiry {
                positive_ttl: Duration::from_secs(ttl_secs),
                negative_ttl: Duration::from_secs(NEGATIVE_CACHE_TTL_SECS),
            })
            .max_capacity(max_capacity)
            .eviction_listener(move |_hash, state: CachedKeyState, _cause| {
                if let CachedKeyState::Found(entry) = state {
                    index_for_evict.remove(&entry.key_id);
                }
            })
            .build();

        Self {
            cache,
            key_id_index,
        }
    }
}

#[async_trait]
impl ApiKeyCache for InMemoryApiKeyCache {
    async fn get_or_load(
        &self,
        key_hash: &ApiKeyHash,
        loader: ApiKeyLoader,
    ) -> Result<Option<Arc<ApiKeyAccessRecord>>, DomainError> {
        let state = self
            .cache
            .try_get_with(key_hash.clone(), async move {
                match loader().await? {
                    Some(record) => Ok(CachedKeyState::Found(Arc::new(record))),
                    None => Ok(CachedKeyState::Missing),
                }
            })
            .await
            .map_err(|e: Arc<DomainError>| DomainError::storage(e.to_string()))?;

        match state {
            CachedKeyState::Found(entry) => {
                self.key_id_index
                    .insert(entry.key_id.clone(), key_hash.clone());
                Ok(Some(entry))
            }
            CachedKeyState::Missing => Ok(None),
        }
    }

    async fn invalidate_by_key_id(&self, key_id: &KeyId) {
        if let Some((_, key_hash)) = self.key_id_index.remove(key_id) {
            self.cache.invalidate(&key_hash).await;
        }
    }

    async fn invalidate_by_key_hash(&self, key_hash: &ApiKeyHash) {
        self.cache.invalidate(key_hash).await;
    }
}

/// In-process L1 tenant configuration cache using `moka::future::Cache`.
pub struct InMemoryTenantConfigCache {
    inner: Cache<ClientId, Arc<TenantConfig>>,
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
impl TenantConfigCache for InMemoryTenantConfigCache {
    async fn get_or_load(
        &self,
        client_id: &ClientId,
        loader: TenantConfigLoader,
    ) -> Result<Arc<TenantConfig>, DomainError> {
        self.inner
            .try_get_with(client_id.clone(), async move {
                loader().await.map(Arc::new)
            })
            .await
            .map_err(|e| DomainError::internal(e.to_string()))
    }

    async fn invalidate(&self, client_id: &ClientId) {
        self.inner.invalidate(client_id).await;
    }
}

/// In-process fallback daily ingest quota tracker (`DashMap` + `AtomicI64`).
pub struct InMemoryQuotaTracker {
    counters: DashMap<String, Arc<AtomicI64>>,
}

impl InMemoryQuotaTracker {
    pub fn new() -> Self {
        Self {
            counters: DashMap::new(),
        }
    }

    /// Remove counters belonging to previous UTC days.
    pub fn prune_stale_entries(&self) {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        self.counters.retain(|key, _| key.ends_with(&today));
    }
}

impl Default for InMemoryQuotaTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl QuotaTracker for InMemoryQuotaTracker {
    async fn check_and_increment(
        &self,
        client_id: &ClientId,
        quota: Option<i64>,
        increment: i64,
    ) -> Result<QuotaCheckResult, DomainError> {
        let Some(limit) = quota else {
            return Ok(QuotaCheckResult::Unlimited);
        };

        let today = Utc::now().format("%Y-%m-%d").to_string();
        let key = format!("{}:{today}", client_id.as_str());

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
}

struct RateBucket {
    window_id: u64,
    count: AtomicU64,
}

/// In-process fixed-window rate limiter fallback used when Redis is unavailable.
pub struct InMemoryRateLimiter {
    buckets: DashMap<String, RateBucket>,
}

impl InMemoryRateLimiter {
    pub fn new() -> Self {
        Self {
            buckets: DashMap::new(),
        }
    }
}

impl Default for InMemoryRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl RateLimiter for InMemoryRateLimiter {
    async fn check_and_increment(
        &self,
        subject: &str,
        max_requests: u64,
        window_ms: u64,
    ) -> RateLimitDecision {
        let window_ms = window_ms.max(1_000);
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let current_window = now_ms / window_ms;
        let elapsed_in_window = now_ms % window_ms;
        let retry_after_secs = ((window_ms - elapsed_in_window) + 999) / 1_000;

        let mut entry = self
            .buckets
            .entry(subject.to_string())
            .or_insert_with(|| RateBucket {
                window_id: current_window,
                count: AtomicU64::new(0),
            });

        if entry.window_id != current_window {
            entry.window_id = current_window;
            entry.count.store(0, Ordering::Relaxed);
        }

        let current = entry.count.fetch_add(1, Ordering::Relaxed) + 1;
        if current > max_requests {
            RateLimitDecision {
                allowed: false,
                remaining: 0,
                retry_after_secs: retry_after_secs.max(1),
            }
        } else {
            RateLimitDecision {
                allowed: true,
                remaining: max_requests - current,
                retry_after_secs: 0,
            }
        }
    }
}
