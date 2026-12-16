use std::sync::Arc;
use std::time::Duration;

use domain::ingest::{HitEvent, RawHitRecord};
use resilience::{is_retryable, CircuitBreaker, RetryStrategy};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::ports::analytics::AnalyticsBatchWriter;
use crate::ports::messaging::{ConsumedMessage, EventBatchConsumer, EventPublisher};

#[derive(Default, Debug, Clone)]
pub struct WorkerStats {
    pub batches_committed: u64,
    pub events_written: u64,
    pub dlq_routed: u64,
    pub write_retries: u64,
}

/// Generic broker- and storage-agnostic micro-batch ingest worker.
///
/// Consumes batches from [`EventBatchConsumer`], validates/deserializes `HitEvent`s,
/// routes malformed payloads to DLQ, writes valid batches via [`AnalyticsBatchWriter`],
/// and commits offsets only after durable persistence succeeds.
pub struct BatchIngestWorker {
    consumer: Arc<Mutex<Box<dyn EventBatchConsumer>>>,
    dlq_publisher: Arc<dyn EventPublisher>,
    writer: Arc<dyn AnalyticsBatchWriter>,
    circuit_breaker: Arc<CircuitBreaker>,
    retry_strategy: Arc<RetryStrategy>,
    dlq_topic: String,
    batch_max_size: usize,
    flush_interval: Duration,
    cancel_token: CancellationToken,
    stats: Arc<Mutex<WorkerStats>>,
}

impl BatchIngestWorker {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        consumer: Box<dyn EventBatchConsumer>,
        dlq_publisher: Arc<dyn EventPublisher>,
        writer: Arc<dyn AnalyticsBatchWriter>,
        circuit_breaker: Arc<CircuitBreaker>,
        retry_strategy: Arc<RetryStrategy>,
        dlq_topic: String,
        batch_max_size: usize,
        flush_interval_ms: u64,
    ) -> Self {
        Self {
            consumer: Arc::new(Mutex::new(consumer)),
            dlq_publisher,
            writer,
            circuit_breaker,
            retry_strategy,
            dlq_topic,
            batch_max_size: batch_max_size.max(1),
            flush_interval: Duration::from_millis(flush_interval_ms.max(50)),
            cancel_token: CancellationToken::new(),
            stats: Arc::new(Mutex::new(WorkerStats::default())),
        }
    }

    pub fn stop(&self) {
        self.cancel_token.cancel();
        tracing::info!("BatchIngestWorker stop requested");
    }

    pub async fn stats(&self) -> WorkerStats {
        self.stats.lock().await.clone()
    }

    pub async fn run(&self) {
        tracing::info!(
            batch_max_size = self.batch_max_size,
            flush_ms = self.flush_interval.as_millis() as u64,
            dlq_topic = %self.dlq_topic,
            "BatchIngestWorker loop started"
        );

        loop {
            if self.cancel_token.is_cancelled() {
                tracing::info!("BatchIngestWorker cancellation received — exiting loop");
                break;
            }

            if !self.circuit_breaker.allow_request() {
                tracing::warn!("Analytics sink circuit breaker OPEN — pausing consumption briefly");
                tokio::select! {
                    _ = self.cancel_token.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_millis(1_000)) => continue,
                }
            }

            let messages = {
                let mut consumer = self.consumer.lock().await;
                match consumer
                    .poll_batch(self.batch_max_size, self.flush_interval)
                    .await
                {
                    Ok(batch) => batch,
                    Err(e) => {
                        tracing::error!(error = %e, "Failed to poll message batch from broker");
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        continue;
                    }
                }
            };

            if messages.is_empty() {
                continue;
            }

            self.process_batch(messages).await;
        }

        tracing::info!("BatchIngestWorker stopped cleanly");
    }

    async fn process_batch(&self, messages: Vec<ConsumedMessage>) {
        let mut records: Vec<RawHitRecord> = Vec::with_capacity(messages.len());
        let mut valid_msgs: Vec<&ConsumedMessage> = Vec::with_capacity(messages.len());
        let mut dlq_count = 0u64;

        for msg in &messages {
            match serde_json::from_slice::<HitEvent>(&msg.payload) {
                Ok(event) if event.event_type == "API_HIT" => {
                    records.push(RawHitRecord::from(event.data));
                    valid_msgs.push(msg);
                }
                Ok(event) => {
                    tracing::warn!(event_type = %event.event_type, "Unknown event_type — routing to DLQ");
                    let _ = self
                        .dlq_publisher
                        .publish_dlq(
                            &self.dlq_topic,
                            msg.key.as_deref(),
                            &msg.payload,
                            &[("x-dlq-reason", "UNKNOWN_EVENT_TYPE")],
                        )
                        .await;
                    dlq_count += 1;
                }
                Err(err) => {
                    let err_str = err.to_string();
                    tracing::warn!(error = %err_str, "Malformed HitEvent payload — routing to DLQ");
                    let _ = self
                        .dlq_publisher
                        .publish_dlq(
                            &self.dlq_topic,
                            msg.key.as_deref(),
                            &msg.payload,
                            &[
                                ("x-dlq-reason", "DESERIALIZATION_ERROR"),
                                ("x-dlq-error", &err_str),
                            ],
                        )
                        .await;
                    dlq_count += 1;
                }
            }
        }

        if records.is_empty() {
            let mut consumer = self.consumer.lock().await;
            if let Err(e) = consumer.commit_batch(&messages).await {
                tracing::error!(error = %e, "Failed to commit DLQ-only batch");
            }
            let mut stats = self.stats.lock().await;
            stats.dlq_routed += dlq_count;
            return;
        }

        let mut attempt = 0u32;
        loop {
            match self.writer.write_raw_hits(&records).await {
                Ok(()) => {
                    self.circuit_breaker.on_success();
                    let mut consumer = self.consumer.lock().await;
                    if let Err(e) = consumer.commit_batch(&messages).await {
                        tracing::error!(error = %e, "Batch written but offset commit failed");
                    }
                    let mut stats = self.stats.lock().await;
                    stats.batches_committed += 1;
                    stats.events_written += records.len() as u64;
                    stats.dlq_routed += dlq_count;
                    tracing::debug!(
                        written = records.len(),
                        dlq = dlq_count,
                        "Micro-batch persisted and committed"
                    );
                    return;
                }
                Err(e) => {
                    let msg = e.to_string();
                    tracing::error!(attempt, error = %msg, batch_len = records.len(), "Analytics batch write failed");

                    if !is_retryable(&msg) && attempt == 0 {
                        // Non-retryable payload/schema failure: route valid messages to DLQ and commit
                        // so poison batches do not permanently block the partition.
                        for m in &valid_msgs {
                            let _ = self
                                .dlq_publisher
                                .publish_dlq(
                                    &self.dlq_topic,
                                    m.key.as_deref(),
                                    &m.payload,
                                    &[("x-dlq-reason", "NON_RETRYABLE_SINK_ERROR"), ("x-dlq-error", &msg)],
                                )
                                .await;
                            dlq_count += 1;
                        }
                        let mut consumer = self.consumer.lock().await;
                        let _ = consumer.commit_batch(&messages).await;
                        let mut stats = self.stats.lock().await;
                        stats.dlq_routed += dlq_count;
                        return;
                    }

                    if !self.retry_strategy.should_retry(attempt) {
                        self.circuit_breaker.on_failure();
                        tracing::error!(
                            batch_len = records.len(),
                            "Exhausted sink retries — leaving offsets uncommitted for redelivery"
                        );
                        return;
                    }

                    self.stats.lock().await.write_retries += 1;
                    self.retry_strategy.wait(attempt).await;
                    attempt += 1;
                }
            }
        }
    }
}
