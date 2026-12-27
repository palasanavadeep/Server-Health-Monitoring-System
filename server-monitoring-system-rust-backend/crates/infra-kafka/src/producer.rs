use std::time::Duration;

use async_trait::async_trait;
use futures::future::join_all;
use rdkafka::config::ClientConfig;
use rdkafka::message::{Header, OwnedHeaders};
use rdkafka::producer::{FutureProducer, FutureRecord};

use application::config::KafkaConfig;
use application::messaging::{DeadLetterPublisher, HitEventPublisher, PublishOutcome};
use domain::telemetry::ingest::HitEvent;
use domain::DomainError;

pub struct KafkaEventPublisher {
    producer: FutureProducer,
    topic: String,
    request_timeout: Duration,
}

impl KafkaEventPublisher {
    pub fn new(cfg: &KafkaConfig) -> Result<Self, DomainError> {
        let producer: FutureProducer = ClientConfig::new()
            .set("bootstrap.servers", &cfg.brokers)
            .set("message.timeout.ms", cfg.request_timeout_ms.to_string())
            .set("acks", &cfg.acks)
            .set("enable.idempotence", "true")
            .set("compression.type", "lz4")
            .set("linger.ms", "5")
            .set("batch.size", "65536")
            .create()
            .map_err(|e| DomainError::messaging(format!("Kafka producer init failed: {e}")))?;

        tracing::info!(
            brokers = %cfg.brokers,
            topic = %cfg.raw_hits_topic,
            "Kafka FutureProducer initialized"
        );

        Ok(Self {
            producer,
            topic: cfg.raw_hits_topic.clone(),
            request_timeout: Duration::from_millis(cfg.request_timeout_ms),
        })
    }
}

#[async_trait]
impl HitEventPublisher for KafkaEventPublisher {
    async fn publish_hit(&self, event: &HitEvent) -> Result<PublishOutcome, DomainError> {
        let payload = serde_json::to_vec(event)
            .map_err(|e| DomainError::internal(format!("Serialize HitEvent: {e}")))?;

        let headers = OwnedHeaders::new()
            .insert(Header {
                key: "event_id",
                value: Some(event.data.event_id.as_str()),
            })
            .insert(Header {
                key: "event_type",
                value: Some(event.event_type.as_str()),
            });

        let shard_key = format!("{}:{}", event.data.client_id.as_str(), event.data.service_name);
        let record = FutureRecord::to(&self.topic)
            .key(shard_key.as_str())
            .payload(&payload)
            .headers(headers);

        self.producer
            .send(record, self.request_timeout)
            .await
            .map_err(|(err, _)| DomainError::messaging(format!("Kafka publish failed: {err}")))?;

        Ok(PublishOutcome::Published)
    }

    async fn publish_batch(
        &self,
        events: &[HitEvent],
    ) -> Result<Vec<Result<(), DomainError>>, DomainError> {
        let mut serialized = Vec::with_capacity(events.len());
        for event in events {
            let bytes = serde_json::to_vec(event)
                .map_err(|e| DomainError::internal(format!("Serialize HitEvent: {e}")))?;
            let shard_key =
                format!("{}:{}", event.data.client_id.as_str(), event.data.service_name);
            serialized.push((shard_key, event.data.event_id.as_str(), bytes));
        }

        let futures = serialized.iter().map(|(key, event_id, payload)| {
            let headers = OwnedHeaders::new().insert(Header {
                key: "event_id",
                value: Some(*event_id),
            });
            let record = FutureRecord::to(&self.topic)
                .key(key.as_str())
                .payload(payload.as_slice())
                .headers(headers);
            self.producer.send(record, self.request_timeout)
        });

        let outcomes = join_all(futures).await;
        Ok(outcomes
            .into_iter()
            .map(|res| {
                res.map(|_| ())
                    .map_err(|(err, _)| DomainError::messaging(format!("Kafka publish failed: {err}")))
            })
            .collect())
    }
}

#[async_trait]
impl DeadLetterPublisher for KafkaEventPublisher {
    async fn publish_dlq(
        &self,
        dlq_topic: &str,
        key: Option<&str>,
        payload: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<(), DomainError> {
        let mut owned_headers = OwnedHeaders::new();
        for (k, v) in headers {
            owned_headers = owned_headers.insert(Header {
                key: *k,
                value: Some(*v),
            });
        }

        let mut record = FutureRecord::to(dlq_topic)
            .payload(payload)
            .headers(owned_headers);
        if let Some(k) = key {
            record = record.key(k);
        }

        self.producer
            .send(record, self.request_timeout)
            .await
            .map_err(|(err, _)| DomainError::messaging(format!("Kafka DLQ publish failed: {err}")))?;

        Ok(())
    }
}
