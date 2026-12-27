use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use domain::telemetry::ingest::HitEvent;
use domain::DomainError;

/// Outcome of publishing a single telemetry hit event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishOutcome {
    Published,
    RejectedCircuitOpen,
}

/// Publishes validated telemetry hit events to the streaming broker.
#[async_trait]
pub trait HitEventPublisher: Send + Sync {
    async fn publish_hit(&self, event: &HitEvent) -> Result<PublishOutcome, DomainError>;

    async fn publish_batch(
        &self,
        events: &[HitEvent],
    ) -> Result<Vec<Result<(), DomainError>>, DomainError>;
}

/// Routes malformed or permanently unprocessable messages to a Dead Letter Queue.
#[async_trait]
pub trait DeadLetterPublisher: Send + Sync {
    async fn publish_dlq(
        &self,
        dlq_topic: &str,
        key: Option<&str>,
        payload: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<(), DomainError>;
}

/// Broker-agnostic envelope representing a consumed stream message.
#[derive(Debug, Clone)]
pub struct ConsumedMessage {
    pub topic: String,
    pub partition: i32,
    pub offset: i64,
    pub key: Option<String>,
    pub payload: Vec<u8>,
    pub headers: HashMap<String, String>,
}

/// Consumes micro-batches of events and acknowledges durable persistence.
#[async_trait]
pub trait EventBatchConsumer: Send {
    async fn poll_batch(
        &mut self,
        max_messages: usize,
        max_wait: Duration,
    ) -> Result<Vec<ConsumedMessage>, DomainError>;

    async fn commit_batch(&mut self, messages: &[ConsumedMessage]) -> Result<(), DomainError>;
}
