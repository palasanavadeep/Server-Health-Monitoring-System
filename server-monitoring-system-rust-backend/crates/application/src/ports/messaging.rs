use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use domain::ingest::HitEvent;
use domain::DomainError;

/// Outcome of publishing a single ingest event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishOutcome {
    Published,
    RejectedCircuitOpen,
}

/// Port for publishing events to the message broker (Kafka, RabbitMQ, NATS, etc.).
#[async_trait]
pub trait EventPublisher: Send + Sync {
    async fn publish_hit(&self, event: &HitEvent) -> Result<PublishOutcome, DomainError>;

    async fn publish_batch(&self, events: &[HitEvent]) -> Result<Vec<Result<(), DomainError>>, DomainError>;

    async fn publish_dlq(
        &self,
        dlq_topic: &str,
        key: Option<&str>,
        payload: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<(), DomainError>;
}

/// Broker-agnostic envelope for a consumed message.
#[derive(Debug, Clone)]
pub struct ConsumedMessage {
    pub topic: String,
    pub partition: i32,
    pub offset: i64,
    pub key: Option<String>,
    pub payload: Vec<u8>,
    pub headers: HashMap<String, String>,
}

/// Port for consuming event batches from a partitioned/queued message broker.
#[async_trait]
pub trait EventBatchConsumer: Send {
    /// Poll up to `max_messages` waiting at most `max_wait`.
    async fn poll_batch(
        &mut self,
        max_messages: usize,
        max_wait: Duration,
    ) -> Result<Vec<ConsumedMessage>, DomainError>;

    /// Commit offsets / acknowledge durable processing of a batch.
    async fn commit_batch(&mut self, messages: &[ConsumedMessage]) -> Result<(), DomainError>;
}
