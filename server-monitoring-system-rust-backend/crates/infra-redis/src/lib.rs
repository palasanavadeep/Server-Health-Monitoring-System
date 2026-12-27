use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use redis::aio::ConnectionManager;
use redis::{AsyncCommands, Client};

use application::cache::in_memory::{
    InMemoryApiKeyCache, InMemoryQuotaTracker, InMemoryRateLimiter, InMemoryTenantConfigCache,
};
use application::cache::{
    ApiKeyCache, ApiKeyLoader, QuotaCheckResult, QuotaTracker, RateLimitDecision, RateLimiter,
    TenantConfigCache, TenantConfigLoader,
};
use application::config::RedisConfig;
use application::health::{HealthCheck, HealthStatus};
use domain::config::TenantConfig;
use domain::entities::ApiKeyAccessRecord;
use domain::{ApiKeyHash, ClientId, DomainError, KeyId};

/// Shared Redis client + connection manager for distributed quotas and L1 cache invalidation.
#[derive(Clone)]
pub struct RedisHandles {
    pub client: Client,
    pub manager: ConnectionManager,
    pub key_prefix: String,
}

impl RedisHandles {
    pub async fn connect(cfg: &RedisConfig) -> Result<Option<Self>, DomainError> {
        let Some(ref url) = cfg.url else {
            tracing::info!("REDIS_URL not configured — using in-process caches and quotas");
            return Ok(None);
        };

        let client = Client::open(url.as_str())
            .map_err(|e| DomainError::storage(format!("Redis client open failed: {e}")))?;
        let manager = ConnectionManager::new(client.clone())
            .await
            .map_err(|e| DomainError::storage(format!("Redis connection manager failed: {e}")))?;

        tracing::info!("Redis connected for distributed quotas and cache invalidation");
        Ok(Some(Self {
            client,
            manager,
            key_prefix: cfg.key_prefix.clone(),
        }))
    }

    pub fn api_key_invalidation_channel(&self) -> String {
        format!("{}:inv:apikey", self.key_prefix)
    }

    pub fn tenant_config_invalidation_channel(&self) -> String {
        format!("{}:inv:tenantcfg", self.key_prefix)
    }
}

pub struct RedisHealthProbe {
    manager: ConnectionManager,
}

impl RedisHealthProbe {
    pub fn new(manager: ConnectionManager) -> Self {
        Self { manager }
    }
}

#[async_trait]
impl HealthCheck for RedisHealthProbe {
    fn component_name(&self) -> &'static str {
        "redis"
    }

    async fn check(&self) -> HealthStatus {
        let mut conn = self.manager.clone();
        let res: redis::RedisResult<String> = redis::cmd("PING").query_async(&mut conn).await;
        let healthy = res.is_ok();
        HealthStatus {
            name: "redis".to_string(),
            healthy,
            status: if healthy { "up" } else { "down" }.to_string(),
        }
    }
}

/// Distributed daily ingest quota tracker backed by Redis (`INCRBY` + `EXPIRE`),
/// with automatic fail-open fallback to in-process tracking if Redis is briefly unreachable.
pub struct RedisQuotaTracker {
    manager: ConnectionManager,
    prefix: String,
    fallback: InMemoryQuotaTracker,
}

impl RedisQuotaTracker {
    pub fn new(handles: &RedisHandles) -> Self {
        Self {
            manager: handles.manager.clone(),
            prefix: handles.key_prefix.clone(),
            fallback: InMemoryQuotaTracker::new(),
        }
    }

    pub fn prune_fallback(&self) {
        self.fallback.prune_stale_entries();
    }
}

#[async_trait]
impl QuotaTracker for RedisQuotaTracker {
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
        let key = format!("{}:quota:{}:{today}", self.prefix, client_id.as_str());
        let mut conn = self.manager.clone();

        let res: redis::RedisResult<i64> = redis::pipe()
            .atomic()
            .incr(&key, increment)
            .expire(&key, 90_000)
            .ignore()
            .query_async::<Vec<i64>>(&mut conn)
            .await
            .map(|vals| vals.into_iter().next().unwrap_or(increment));

        match res {
            Ok(count) => {
                if count > limit {
                    Ok(QuotaCheckResult::Exceeded { count, limit })
                } else {
                    Ok(QuotaCheckResult::Allowed { count })
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "Redis quota check failed — falling back to local counter");
                self.fallback
                    .check_and_increment(client_id, quota, increment)
                    .await
            }
        }
    }
}

/// L1 moka API key cache synchronized across replicas via Redis Pub/Sub invalidation.
/// Broadcasts only opaque key IDs and SHA-256 hashes (never plaintext API key secrets).
pub struct RedisSyncedApiKeyCache {
    local: Arc<InMemoryApiKeyCache>,
    handles: RedisHandles,
}

impl RedisSyncedApiKeyCache {
    pub fn new(local: Arc<InMemoryApiKeyCache>, handles: RedisHandles) -> Self {
        Self { local, handles }
    }

    pub fn spawn_invalidation_listener(&self) {
        let client = self.handles.client.clone();
        let channel = self.handles.api_key_invalidation_channel();
        let local = self.local.clone();

        tokio::spawn(async move {
            use futures::StreamExt;
            loop {
                match client.get_async_pubsub().await {
                    Ok(mut pubsub) => {
                        if let Err(e) = pubsub.subscribe(&channel).await {
                            tracing::error!(error = %e, "Redis Pub/Sub subscribe failed");
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                            continue;
                        }
                        let mut stream = pubsub.on_message();
                        while let Some(msg) = stream.next().await {
                            if let Ok(payload) = msg.get_payload::<String>() {
                                if let Some(key_id) = payload.strip_prefix("id:") {
                                    local.invalidate_by_key_id(&KeyId::new(key_id)).await;
                                } else if let Some(key_hash) = payload.strip_prefix("hash:") {
                                    local
                                        .invalidate_by_key_hash(&ApiKeyHash::new(key_hash))
                                        .await;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "Redis Pub/Sub connect failed — retrying");
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    }
                }
            }
        });
    }
}

#[async_trait]
impl ApiKeyCache for RedisSyncedApiKeyCache {
    async fn get_or_load(
        &self,
        key_hash: &ApiKeyHash,
        loader: ApiKeyLoader,
    ) -> Result<Option<Arc<ApiKeyAccessRecord>>, DomainError> {
        self.local.get_or_load(key_hash, loader).await
    }

    async fn invalidate_by_key_id(&self, key_id: &KeyId) {
        self.local.invalidate_by_key_id(key_id).await;
        let mut conn = self.handles.manager.clone();
        let channel = self.handles.api_key_invalidation_channel();
        let msg = format!("id:{}", key_id.as_str());
        if let Err(e) = conn.publish::<_, _, i64>(&channel, msg).await {
            tracing::warn!(error = %e, "Failed to broadcast API key invalidation");
        }
    }

    async fn invalidate_by_key_hash(&self, key_hash: &ApiKeyHash) {
        self.local.invalidate_by_key_hash(key_hash).await;
        let mut conn = self.handles.manager.clone();
        let channel = self.handles.api_key_invalidation_channel();
        let msg = format!("hash:{}", key_hash.as_str());
        if let Err(e) = conn.publish::<_, _, i64>(&channel, msg).await {
            tracing::warn!(error = %e, "Failed to broadcast API key hash invalidation");
        }
    }
}

/// L1 moka TenantConfig cache synchronized across replicas via Redis Pub/Sub invalidation.
pub struct RedisSyncedTenantConfigCache {
    local: Arc<InMemoryTenantConfigCache>,
    handles: RedisHandles,
}

impl RedisSyncedTenantConfigCache {
    pub fn new(local: Arc<InMemoryTenantConfigCache>, handles: RedisHandles) -> Self {
        Self { local, handles }
    }

    pub fn spawn_invalidation_listener(&self) {
        let client = self.handles.client.clone();
        let channel = self.handles.tenant_config_invalidation_channel();
        let local = self.local.clone();

        tokio::spawn(async move {
            use futures::StreamExt;
            loop {
                match client.get_async_pubsub().await {
                    Ok(mut pubsub) => {
                        if let Err(e) = pubsub.subscribe(&channel).await {
                            tracing::error!(error = %e, "Redis Pub/Sub tenant_config subscribe failed");
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                            continue;
                        }
                        let mut stream = pubsub.on_message();
                        while let Some(msg) = stream.next().await {
                            if let Ok(client_id) = msg.get_payload::<String>() {
                                local.invalidate(&ClientId::new(client_id)).await;
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "Redis Pub/Sub connect failed — retrying");
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    }
                }
            }
        });
    }
}

#[async_trait]
impl TenantConfigCache for RedisSyncedTenantConfigCache {
    async fn get_or_load(
        &self,
        client_id: &ClientId,
        loader: TenantConfigLoader,
    ) -> Result<Arc<TenantConfig>, DomainError> {
        self.local.get_or_load(client_id, loader).await
    }

    async fn invalidate(&self, client_id: &ClientId) {
        self.local.invalidate(client_id).await;
        let mut conn = self.handles.manager.clone();
        let channel = self.handles.tenant_config_invalidation_channel();
        if let Err(e) = conn.publish::<_, _, i64>(&channel, client_id.as_str()).await {
            tracing::warn!(error = %e, "Failed to broadcast tenant config invalidation");
        }
    }
}

/// Distributed fixed-window HTTP rate limiter backed by Redis (`INCR` + `PEXPIRE`),
/// with automatic fail-open fallback to `InMemoryRateLimiter` if Redis is unreachable.
pub struct RedisRateLimiter {
    manager: ConnectionManager,
    prefix: String,
    fallback: InMemoryRateLimiter,
}

impl RedisRateLimiter {
    pub fn new(handles: &RedisHandles) -> Self {
        Self {
            manager: handles.manager.clone(),
            prefix: handles.key_prefix.clone(),
            fallback: InMemoryRateLimiter::new(),
        }
    }
}

#[async_trait]
impl RateLimiter for RedisRateLimiter {
    async fn check_and_increment(
        &self,
        subject: &str,
        max_requests: u64,
        window_ms: u64,
    ) -> RateLimitDecision {
        let window_ms = window_ms.max(1_000);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let bucket = now_ms / window_ms;
        let key = format!("{}:rl:{subject}:{bucket}", self.prefix);
        let mut conn = self.manager.clone();
        let ttl_ms = (window_ms + 1_000) as i64;

        let res: redis::RedisResult<i64> = redis::pipe()
            .atomic()
            .incr(&key, 1i64)
            .pexpire(&key, ttl_ms)
            .ignore()
            .query_async::<Vec<i64>>(&mut conn)
            .await
            .map(|vals| vals.into_iter().next().unwrap_or(1));

        match res {
            Ok(count) => {
                let count = count.max(0) as u64;
                if count > max_requests {
                    let elapsed = now_ms % window_ms;
                    let retry_after_secs = (((window_ms - elapsed) + 999) / 1_000).max(1);
                    RateLimitDecision {
                        allowed: false,
                        remaining: 0,
                        retry_after_secs,
                    }
                } else {
                    RateLimitDecision {
                        allowed: true,
                        remaining: max_requests - count,
                        retry_after_secs: 0,
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "Redis rate limit check failed — falling back to local limiter");
                self.fallback
                    .check_and_increment(subject, max_requests, window_ms)
                    .await
            }
        }
    }
}
