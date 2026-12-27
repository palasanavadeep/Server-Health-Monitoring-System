use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use application::cache::in_memory::{
    hash_api_key, InMemoryApiKeyCache, InMemoryQuotaTracker, InMemoryRateLimiter,
};
use application::cache::{ApiKeyCache, RateLimiter};
use application::dto::request::ingest::IngestHitRequest;
use application::dto::response::ingest::IngestStatus;
use application::messaging::{
    ConsumedMessage, DeadLetterPublisher, EventBatchConsumer, HitEventPublisher, PublishOutcome,
};
use application::repositories::AnalyticsWriter;
use application::services::ingest::IngestService;
use application::services::resilient_publisher::ResilientHitPublisher;
use application::workers::ingest_batch_worker::BatchIngestWorker;
use domain::config::TenantConfig;
use domain::entities::{ApiKeyAccessRecord, ApiKeyPermissions, ApiKeySecurity};
use domain::telemetry::ingest::{HitEvent, HitEventData, IngestContext, RawHitRecord};
use domain::{ClientId, DomainError, KeyId};
use resilience::{CircuitBreaker, RetryStrategy};

#[derive(Default)]
struct MockPublisher {
    published: Mutex<Vec<HitEvent>>,
    dlq: Mutex<Vec<(String, Vec<u8>)>>,
    fail_with: Mutex<Option<String>>,
    fail_dlq: Mutex<bool>,
}

#[async_trait]
impl HitEventPublisher for MockPublisher {
    async fn publish_hit(&self, event: &HitEvent) -> Result<PublishOutcome, DomainError> {
        if let Some(ref err) = *self.fail_with.lock().unwrap() {
            return Err(DomainError::messaging(err.clone()));
        }
        self.published.lock().unwrap().push(event.clone());
        Ok(PublishOutcome::Published)
    }

    async fn publish_batch(
        &self,
        events: &[HitEvent],
    ) -> Result<Vec<Result<(), DomainError>>, DomainError> {
        if let Some(ref err) = *self.fail_with.lock().unwrap() {
            return Err(DomainError::messaging(err.clone()));
        }
        self.published.lock().unwrap().extend(events.iter().cloned());
        Ok(events.iter().map(|_| Ok(())).collect())
    }
}

#[async_trait]
impl DeadLetterPublisher for MockPublisher {
    async fn publish_dlq(
        &self,
        dlq_topic: &str,
        _key: Option<&str>,
        payload: &[u8],
        _headers: &[(&str, &str)],
    ) -> Result<(), DomainError> {
        if *self.fail_dlq.lock().unwrap() {
            return Err(DomainError::messaging("dlq unreachable"));
        }
        self.dlq
            .lock()
            .unwrap()
            .push((dlq_topic.to_string(), payload.to_vec()));
        Ok(())
    }
}

struct MockBatchConsumer {
    batches: Vec<Vec<ConsumedMessage>>,
    committed_count: Arc<Mutex<usize>>,
}

#[async_trait]
impl EventBatchConsumer for MockBatchConsumer {
    async fn poll_batch(
        &mut self,
        _max_messages: usize,
        max_wait: Duration,
    ) -> Result<Vec<ConsumedMessage>, DomainError> {
        if self.batches.is_empty() {
            tokio::time::sleep(max_wait.min(Duration::from_millis(10))).await;
            Ok(vec![])
        } else {
            Ok(self.batches.remove(0))
        }
    }

    async fn commit_batch(&mut self, messages: &[ConsumedMessage]) -> Result<(), DomainError> {
        *self.committed_count.lock().unwrap() += messages.len();
        Ok(())
    }
}

#[derive(Default)]
struct MockWriter {
    rows: Mutex<Vec<RawHitRecord>>,
}

#[async_trait]
impl AnalyticsWriter for MockWriter {
    async fn write_raw_hits(&self, records: &[RawHitRecord]) -> Result<(), DomainError> {
        self.rows.lock().unwrap().extend(records.iter().cloned());
        Ok(())
    }
}

fn sample_hit(method: &str) -> IngestHitRequest {
    IngestHitRequest {
        service_name: "auth-service".to_string(),
        endpoint: "/login".to_string(),
        method: method.to_string(),
        status_code: 200,
        latency_ms: 42.5,
    }
}

fn sample_context(client_id: &str) -> IngestContext {
    IngestContext {
        client_id: ClientId::new(client_id),
        api_key_id: Some(KeyId::new("k1")),
        ip: "127.0.0.1".to_string(),
        user_agent: "test-agent".to_string(),
    }
}

#[tokio::test]
async fn ingest_service_enforces_quota_and_publishes() {
    let publisher = Arc::new(MockPublisher::default());
    let quota = Arc::new(InMemoryQuotaTracker::new());
    let svc = IngestService::new(publisher.clone(), quota);

    let ctx = sample_context("c1");
    let cfg = TenantConfig {
        client_id: ClientId::new("c1"),
        apdex_threshold_ms: 500.0,
        data_retention_days: 90,
        daily_ingest_quota: Some(1),
    };

    let res1 = svc.ingest_hit(sample_hit("POST"), &ctx, &cfg).await.unwrap();
    assert_eq!(res1.status, IngestStatus::Queued);

    let res2 = svc.ingest_hit(sample_hit("post"), &ctx, &cfg).await.unwrap();
    assert_eq!(res2.status, IngestStatus::Rejected);
    assert!(res2.reason.unwrap().starts_with("daily_quota_exceeded"));
    assert_eq!(publisher.published.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn ingest_batch_charges_quota_only_for_valid_events() {
    let publisher = Arc::new(MockPublisher::default());
    let quota = Arc::new(InMemoryQuotaTracker::new());
    let svc = IngestService::new(publisher.clone(), quota);

    let ctx = sample_context("c1");
    let cfg = TenantConfig {
        client_id: ClientId::new("c1"),
        apdex_threshold_ms: 500.0,
        data_retention_days: 90,
        daily_ingest_quota: Some(1),
    };

    // 1 invalid + 1 valid event => only 1 quota unit should be charged (succeeds)
    let res = svc
        .ingest_batch(vec![sample_hit("INVALID"), sample_hit("GET")], &ctx, &cfg, 100)
        .await
        .unwrap();
    assert_eq!(res.accepted, 1);
    assert_eq!(res.rejected.len(), 1);
    assert_eq!(res.rejected[0].index, 0);

    // Next valid event hits the 1-event quota
    let res2 = svc.ingest_hit(sample_hit("GET"), &ctx, &cfg).await.unwrap();
    assert_eq!(res2.status, IngestStatus::Rejected);
}

#[tokio::test]
async fn resilient_publisher_opens_circuit_on_failures() {
    let inner = Arc::new(MockPublisher::default());
    *inner.fail_with.lock().unwrap() = Some("non-retryable config error".to_string());

    let cb = Arc::new(CircuitBreaker::new(2, 60_000, 1));
    let retry = Arc::new(RetryStrategy::new(0, 1, 10, 0.0));
    let resilient = ResilientHitPublisher::new(inner, cb.clone(), retry);

    let evt = HitEvent {
        event_type: "API_HIT".to_string(),
        data: HitEventData {
            event_id: "e1".to_string(),
            timestamp: chrono::Utc::now(),
            service_name: "svc".to_string(),
            endpoint: "/".to_string(),
            method: "GET".to_string(),
            status_code: 200,
            latency_ms: 10.0,
            client_id: ClientId::new("c1"),
            api_key_id: None,
            ip: "127.0.0.1".to_string(),
            user_agent: "".to_string(),
        },
        published_at: chrono::Utc::now(),
        attempt: 1,
    };

    assert!(resilient.publish_hit(&evt).await.is_err());
    assert!(resilient.publish_hit(&evt).await.is_err());
    let outcome = resilient.publish_hit(&evt).await.unwrap();
    assert_eq!(outcome, PublishOutcome::RejectedCircuitOpen);
}

#[tokio::test]
async fn batch_worker_persists_valid_and_dlqs_malformed() {
    let valid_evt = HitEvent {
        event_type: "API_HIT".to_string(),
        data: HitEventData {
            event_id: "evt-1".to_string(),
            timestamp: chrono::Utc::now(),
            service_name: "orders".to_string(),
            endpoint: "/checkout".to_string(),
            method: "POST".to_string(),
            status_code: 201,
            latency_ms: 88.0,
            client_id: ClientId::new("c1"),
            api_key_id: Some(KeyId::new("k1")),
            ip: "10.0.0.2".to_string(),
            user_agent: "sdk".to_string(),
        },
        published_at: chrono::Utc::now(),
        attempt: 1,
    };

    let msgs = vec![
        ConsumedMessage {
            topic: "api.hits.raw".to_string(),
            partition: 0,
            offset: 10,
            key: Some("c1".to_string()),
            payload: serde_json::to_vec(&valid_evt).unwrap(),
            headers: HashMap::new(),
        },
        ConsumedMessage {
            topic: "api.hits.raw".to_string(),
            partition: 0,
            offset: 11,
            key: Some("c1".to_string()),
            payload: b"not-json".to_vec(),
            headers: HashMap::new(),
        },
    ];

    let committed = Arc::new(Mutex::new(0usize));
    let consumer = MockBatchConsumer {
        batches: vec![msgs],
        committed_count: committed.clone(),
    };
    let dlq_pub = Arc::new(MockPublisher::default());
    let writer = Arc::new(MockWriter::default());
    let cb = Arc::new(CircuitBreaker::new(5, 1000, 1));
    let retry = Arc::new(RetryStrategy::new(2, 1, 5, 0.0));

    let worker = BatchIngestWorker::new(
        Box::new(consumer),
        dlq_pub.clone(),
        writer.clone(),
        cb,
        retry,
        "api.hits.raw.dlq".to_string(),
        100,
        50,
    );

    let shutdown = worker.shutdown_handle();
    let stats = worker.stats();
    let handle = tokio::spawn(worker.run());
    tokio::time::sleep(Duration::from_millis(80)).await;
    shutdown.cancel();
    let _ = handle.await;

    assert_eq!(writer.rows.lock().unwrap().len(), 1);
    assert_eq!(dlq_pub.dlq.lock().unwrap().len(), 1);
    assert_eq!(*committed.lock().unwrap(), 2);
    assert_eq!(stats.snapshot().0, 1);
}

#[tokio::test]
async fn batch_worker_does_not_commit_when_dlq_publish_fails() {
    let msgs = vec![ConsumedMessage {
        topic: "api.hits.raw".to_string(),
        partition: 0,
        offset: 12,
        key: Some("c1".to_string()),
        payload: b"not-json".to_vec(),
        headers: HashMap::new(),
    }];

    let committed = Arc::new(Mutex::new(0usize));
    let consumer = MockBatchConsumer {
        batches: vec![msgs],
        committed_count: committed.clone(),
    };
    let dlq_pub = Arc::new(MockPublisher::default());
    *dlq_pub.fail_dlq.lock().unwrap() = true;

    let writer = Arc::new(MockWriter::default());
    let worker = BatchIngestWorker::new(
        Box::new(consumer),
        dlq_pub,
        writer,
        Arc::new(CircuitBreaker::new(5, 1000, 1)),
        Arc::new(RetryStrategy::new(0, 1, 5, 0.0)),
        "api.hits.raw.dlq".to_string(),
        100,
        50,
    );

    let shutdown = worker.shutdown_handle();
    let stats = worker.stats();
    let handle = tokio::spawn(worker.run());
    tokio::time::sleep(Duration::from_millis(60)).await;
    shutdown.cancel();
    let _ = handle.await;

    assert_eq!(*committed.lock().unwrap(), 0);
    assert_eq!(stats.snapshot().3, 1); // dlq_failures = 1
}

#[tokio::test]
async fn api_key_cache_negative_caches_missing_keys() {
    let cache = InMemoryApiKeyCache::new(60, 100);
    let key_hash = hash_api_key("sm_key_does_not_exist");
    let db_calls = Arc::new(Mutex::new(0usize));

    for _ in 0..3 {
        let calls = db_calls.clone();
        let res = cache
            .get_or_load(
                &key_hash,
                Box::new(move || {
                    Box::pin(async move {
                        *calls.lock().unwrap() += 1;
                        Ok(None)
                    })
                }),
            )
            .await
            .unwrap();
        assert!(res.is_none());
    }
    assert_eq!(*db_calls.lock().unwrap(), 1);

    // Confirm positive entries store and invalidate cleanly
    let valid_hash = hash_api_key("sm_key_valid");
    let rec = ApiKeyAccessRecord {
        client_id: ClientId::new("c1"),
        key_id: KeyId::new("k1"),
        key_hash: valid_hash.clone(),
        permissions: ApiKeyPermissions::default(),
        security: ApiKeySecurity::default(),
        is_active: true,
        expires_at: None,
        client_active: true,
    };
    let loaded = cache
        .get_or_load(&valid_hash, Box::new(move || Box::pin(async move { Ok(Some(rec)) })))
        .await
        .unwrap();
    assert!(loaded.is_some());
    cache.invalidate_by_key_id(&KeyId::new("k1")).await;
}

#[tokio::test]
async fn api_key_cache_coalesces_concurrent_misses_single_flight() {
    let cache = Arc::new(InMemoryApiKeyCache::new(60, 100));
    let key_hash = hash_api_key("sm_key_cold_miss");
    let db_calls = Arc::new(Mutex::new(0usize));

    let mut set = tokio::task::JoinSet::new();
    for _ in 0..10 {
        let c = cache.clone();
        let h = key_hash.clone();
        let calls = db_calls.clone();
        set.spawn(async move {
            c.get_or_load(
                &h,
                Box::new(move || {
                    Box::pin(async move {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        *calls.lock().unwrap() += 1;
                        Ok(None)
                    })
                }),
            )
            .await
            .unwrap()
        });
    }

    let mut count = 0;
    while let Some(res) = set.join_next().await {
        assert!(res.unwrap().is_none());
        count += 1;
    }
    assert_eq!(count, 10);
    assert_eq!(*db_calls.lock().unwrap(), 1);
}

#[tokio::test]
async fn rate_limiter_enforces_window_limit() {
    let limiter = InMemoryRateLimiter::new();
    let d1 = limiter.check_and_increment("127.0.0.1", 2, 60_000).await;
    assert!(d1.allowed);
    assert_eq!(d1.remaining, 1);

    let d2 = limiter.check_and_increment("127.0.0.1", 2, 60_000).await;
    assert!(d2.allowed);
    assert_eq!(d2.remaining, 0);

    let d3 = limiter.check_and_increment("127.0.0.1", 2, 60_000).await;
    assert!(!d3.allowed);
    assert!(d3.retry_after_secs >= 1);
}

#[test]
fn client_and_api_key_response_dtos_serialize_flat_without_secrets() {
    use application::dto::response::client::{ApiKeyResponse, ClientResponse};
    use chrono::Utc;
    use domain::entities::{ApiKey, Client, IssueApiKeyParams};
    use domain::{ApiKeyHash, AuditMetadata, UserId};

    let now = Utc::now();
    let client = Client {
        id: Some(ClientId::new("c1")),
        name: "Acme".into(),
        slug: "acme".into(),
        email: "ops@acme.com".into(),
        description: None,
        website: Some("https://acme.example".into()),
        is_active: true,
        audit: AuditMetadata::from_record(Some(UserId::new("u1")), now, now),
    };

    let client_json = serde_json::to_value(ClientResponse::from(client)).unwrap();
    assert_eq!(client_json["id"], "c1");
    assert_eq!(client_json["createdBy"], "u1");
    assert!(client_json.get("createdAt").is_some());
    assert!(client_json.get("updatedAt").is_some());
    assert!(client_json.get("description").is_none());
    assert!(client_json.get("audit").is_none());

    let mut api_key = ApiKey::issue(IssueApiKeyParams {
        key_id: KeyId::new("kid-1"),
        masked_preview: "sm_key_1234****5678".into(),
        key_hash: ApiKeyHash::new("super-secret-sha256-digest"),
        client_id: ClientId::new("c1"),
        name: "Ingest Key".into(),
        description: None,
        environment: None,
        allowed_ips: vec!["10.0.0.0/8".into()],
        allowed_origins: vec![],
        can_ingest: true,
        can_read_analytics: false,
        expires_at: None,
        rotation_warning_days: None,
        created_by: UserId::new("u1"),
    });
    api_key.audit = AuditMetadata::from_record(Some(UserId::new("u1")), now, now);

    let key_json = serde_json::to_value(ApiKeyResponse::from(api_key)).unwrap();
    assert_eq!(key_json["keyId"], "kid-1");
    assert_eq!(key_json["createdBy"], "u1");
    assert_eq!(key_json["security"]["allowedIPs"][0], "10.0.0.0/8");
    assert!(key_json.get("keyHash").is_none());
    assert!(key_json.get("audit").is_none());
}

#[test]
fn update_tenant_config_request_validates_and_preserves_double_option() {
    use application::dto::request::client::UpdateTenantConfigRequest;
    use domain::config::TenantConfigUpdate;
    use validator::Validate;

    let omitted: UpdateTenantConfigRequest =
        serde_json::from_str(r#"{"apdexThresholdMs": 300.0}"#).unwrap();
    assert!(omitted.validate().is_ok());
    let patch_omitted: TenantConfigUpdate = omitted.into();
    assert_eq!(patch_omitted.daily_ingest_quota, None);

    let cleared: UpdateTenantConfigRequest =
        serde_json::from_str(r#"{"dailyIngestQuota": null}"#).unwrap();
    assert!(cleared.validate().is_ok());
    let patch_cleared: TenantConfigUpdate = cleared.into();
    assert_eq!(patch_cleared.daily_ingest_quota, Some(None));

    let custom: UpdateTenantConfigRequest =
        serde_json::from_str(r#"{"dailyIngestQuota": 500000}"#).unwrap();
    assert!(custom.validate().is_ok());
    let patch_custom: TenantConfigUpdate = custom.into();
    assert_eq!(patch_custom.daily_ingest_quota, Some(Some(500000)));

    let invalid: UpdateTenantConfigRequest =
        serde_json::from_str(r#"{"apdexThresholdMs": 1.0, "dailyIngestQuota": -5}"#).unwrap();
    assert!(invalid.validate().is_err());
}
