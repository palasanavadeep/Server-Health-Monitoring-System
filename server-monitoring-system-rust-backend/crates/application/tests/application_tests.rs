use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use application::cache::in_memory::InMemoryQuotaTracker;
use application::dto::request::ingest::IngestHitRequest;
use application::dto::response::ingest::IngestStatus;
use application::ports::analytics::AnalyticsBatchWriter;
use application::ports::messaging::{
    ConsumedMessage, EventBatchConsumer, EventPublisher, PublishOutcome,
};
use application::services::ingest::IngestService;
use application::services::resilient_publisher::ResilientEventPublisher;
use application::workers::ingest_batch_worker::BatchIngestWorker;
use domain::ingest::{HitEvent, HitEventData, RawHitRecord};
use domain::tenant_config::TenantConfig;
use domain::DomainError;
use resilience::{CircuitBreaker, RetryStrategy};

#[derive(Default)]
struct MockPublisher {
    published: Mutex<Vec<HitEvent>>,
    dlq: Mutex<Vec<(String, Vec<u8>)>>,
    fail_with: Mutex<Option<String>>,
}

#[async_trait]
impl EventPublisher for MockPublisher {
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

    async fn publish_dlq(
        &self,
        dlq_topic: &str,
        _key: Option<&str>,
        payload: &[u8],
        _headers: &[(&str, &str)],
    ) -> Result<(), DomainError> {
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
        _max_wait: Duration,
    ) -> Result<Vec<ConsumedMessage>, DomainError> {
        if self.batches.is_empty() {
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
impl AnalyticsBatchWriter for MockWriter {
    async fn write_raw_hits(&self, records: &[RawHitRecord]) -> Result<(), DomainError> {
        self.rows.lock().unwrap().extend(records.iter().cloned());
        Ok(())
    }
}

fn sample_hit(client_id: &str) -> IngestHitRequest {
    IngestHitRequest {
        service_name: "auth-service".to_string(),
        endpoint: "/login".to_string(),
        method: "POST".to_string(),
        status_code: 200,
        latency_ms: 42.5,
        client_id: client_id.to_string(),
        api_key_id: Some("k1".to_string()),
        ip: Some("127.0.0.1".to_string()),
        user_agent: Some("test-agent".to_string()),
    }
}

#[tokio::test]
async fn ingest_service_enforces_quota_and_publishes() {
    let publisher = Arc::new(MockPublisher::default());
    let quota = Arc::new(InMemoryQuotaTracker::new());
    let svc = IngestService::new(publisher.clone(), quota);

    let cfg = TenantConfig {
        client_id: "c1".to_string(),
        apdex_threshold_ms: 500.0,
        data_retention_days: 90,
        daily_ingest_quota: Some(1),
    };

    let res1 = svc.ingest_hit(sample_hit("c1"), &cfg).await.unwrap();
    assert_eq!(res1.status, IngestStatus::Queued);

    let res2 = svc.ingest_hit(sample_hit("c1"), &cfg).await.unwrap();
    assert_eq!(res2.status, IngestStatus::Rejected);
    assert!(res2.reason.unwrap().starts_with("daily_quota_exceeded"));
    assert_eq!(publisher.published.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn resilient_publisher_opens_circuit_on_failures() {
    let inner = Arc::new(MockPublisher::default());
    *inner.fail_with.lock().unwrap() = Some("non-retryable config error".to_string());

    let cb = Arc::new(CircuitBreaker::new(2, 60_000, 1));
    let retry = Arc::new(RetryStrategy::new(0, 1, 10, 0.0));
    let resilient = ResilientEventPublisher::new(inner, cb.clone(), retry);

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
            client_id: "c1".to_string(),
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
            client_id: "c1".to_string(),
            api_key_id: Some("k1".to_string()),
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

    let worker = Arc::new(BatchIngestWorker::new(
        Box::new(consumer),
        dlq_pub.clone(),
        writer.clone(),
        cb,
        retry,
        "api.hits.raw.dlq".to_string(),
        100,
        50,
    ));

    let w_clone = worker.clone();
    let handle = tokio::spawn(async move {
        w_clone.run().await;
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    worker.stop();
    let _ = handle.await;

    assert_eq!(writer.rows.lock().unwrap().len(), 1);
    assert_eq!(dlq_pub.dlq.lock().unwrap().len(), 1);
    assert_eq!(*committed.lock().unwrap(), 2);
}
