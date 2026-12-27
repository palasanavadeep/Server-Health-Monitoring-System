use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use domain::telemetry::ingest::{HitEvent, RawHitRecord};
use resilience::{is_retryable, CircuitBreaker, RetryStrategy};
use tokio_util::sync::CancellationToken;

use crate::messaging::{ConsumedMessage, DeadLetterPublisher, EventBatchConsumer};
use crate::repositories::AnalyticsWriter;

#[derive(Default, Debug)]
pub struct WorkerStats {
    pub batches_committed: AtomicU64,
    pub events_written: AtomicU64,
    pub dlq_routed: AtomicU64,
    pub dlq_failures: AtomicU64,
    pub write_retries: AtomicU64,
}

impl WorkerStats {
    pub fn snapshot(&self) -> (u64, u64, u64, u64, u64) {
        (
            self.batches_committed.load(Ordering::Relaxed),
            self.events_written.load(Ordering::Relaxed),
            self.dlq_routed.load(Ordering::Relaxed),
            self.dlq_failures.load(Ordering::Relaxed),
            self.write_retries.load(Ordering::Relaxed),
        )
    }
}

/// Broker- and storage-agnostic micro-batch ingest worker.
///
/// Consumes batches from `EventBatchConsumer`, validates `HitEvent`s, routes malformed
/// payloads to `DeadLetterPublisher`, persists valid records via `AnalyticsWriter`, and
/// commits offsets only after durable persistence (or confirmed DLQ handoff) succeeds.
pub struct BatchIngestWorker {
    consumer: Box<dyn EventBatchConsumer>,
    dlq_publisher: Arc<dyn DeadLetterPublisher>,
    writer: Arc<dyn AnalyticsWriter>,
    circuit_breaker: Arc<CircuitBreaker>,
    retry_strategy: Arc<RetryStrategy>,
    dlq_topic: String,
    batch_max_size: usize,
    flush_interval: Duration,
    cancel_token: CancellationToken,
    stats: Arc<WorkerStats>,
}

impl BatchIngestWorker {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        consumer: Box<dyn EventBatchConsumer>,
        dlq_publisher: Arc<dyn DeadLetterPublisher>,
        writer: Arc<dyn AnalyticsWriter>,
        circuit_breaker: Arc<CircuitBreaker>,
        retry_strategy: Arc<RetryStrategy>,
        dlq_topic: String,
        batch_max_size: usize,
        flush_interval_ms: u64,
    ) -> Self {
        Self {
            consumer,
            dlq_publisher,
            writer,
            circuit_breaker,
            retry_strategy,
            dlq_topic,
            batch_max_size: batch_max_size.max(1),
            flush_interval: Duration::from_millis(flush_interval_ms.max(50)),
            cancel_token: CancellationToken::new(),
            stats: Arc::new(WorkerStats::default()),
        }
    }

    pub fn shutdown_handle(&self) -> CancellationToken {
        self.cancel_token.clone()
    }

    pub fn stats(&self) -> Arc<WorkerStats> {
        self.stats.clone()
    }

    pub async fn run(mut self) {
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

            let messages = match self
                .consumer
                .poll_batch(self.batch_max_size, self.flush_interval)
                .await
            {
                Ok(batch) => batch,
                Err(e) => {
                    tracing::error!(error = %e, "Failed to poll message batch from broker");
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
            };

            if messages.is_empty() {
                continue;
            }

            self.process_batch(messages).await;
        }

        tracing::info!("BatchIngestWorker stopped cleanly");
    }

    async fn route_to_dlq(
        &mut self,
        msg: &ConsumedMessage,
        reason: &str,
        detail: Option<&str>,
    ) -> bool {
        let mut headers = vec![("x-dlq-reason", reason)];
        if let Some(d) = detail {
            headers.push(("x-dlq-error", d));
        }

        match self
            .dlq_publisher
            .publish_dlq(&self.dlq_topic, msg.key.as_deref(), &msg.payload, &headers)
            .await
        {
            Ok(()) => {
                self.stats.dlq_routed.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(e) => {
                self.stats.dlq_failures.fetch_add(1, Ordering::Relaxed);
                tracing::error!(error = %e, reason, "Failed to route message to DLQ");
                false
            }
        }
    }

    async fn process_batch(&mut self, messages: Vec<ConsumedMessage>) {
        let mut records: Vec<RawHitRecord> = Vec::with_capacity(messages.len());
        let mut valid_msgs: Vec<&ConsumedMessage> = Vec::with_capacity(messages.len());
        let mut all_dlq_succeeded = true;

        for msg in &messages {
            match serde_json::from_slice::<HitEvent>(&msg.payload) {
                Ok(event) if event.event_type == "API_HIT" => {
                    records.push(RawHitRecord::from(event.data));
                    valid_msgs.push(msg);
                }
                Ok(event) => {
                    tracing::warn!(event_type = %event.event_type, "Unknown event_type — routing to DLQ");
                    if !self.route_to_dlq(msg, "UNKNOWN_EVENT_TYPE", None).await {
                        all_dlq_succeeded = false;
                    }
                }
                Err(err) => {
                    let err_str = err.to_string();
                    tracing::warn!(error = %err_str, "Malformed HitEvent payload — routing to DLQ");
                    if !self
                        .route_to_dlq(msg, "DESERIALIZATION_ERROR", Some(&err_str))
                        .await
                    {
                        all_dlq_succeeded = false;
                    }
                }
            }
        }

        if records.is_empty() {
            if all_dlq_succeeded {
                if let Err(e) = self.consumer.commit_batch(&messages).await {
                    tracing::error!(error = %e, "Failed to commit DLQ-only batch");
                }
            } else {
                tracing::error!("DLQ publish failed for malformed batch — leaving offsets uncommitted");
            }
            return;
        }

        let mut attempt = 0u32;
        loop {
            match self.writer.write_raw_hits(&records).await {
                Ok(()) => {
                    self.circuit_breaker.on_success();
                    if all_dlq_succeeded {
                        if let Err(e) = self.consumer.commit_batch(&messages).await {
                            tracing::error!(error = %e, "Batch written but offset commit failed");
                        } else {
                            self.stats.batches_committed.fetch_add(1, Ordering::Relaxed);
                        }
                    } else {
                        tracing::error!(
                            "Valid records written, but DLQ routing failed for malformed siblings — leaving offsets uncommitted"
                        );
                    }
                    self.stats
                        .events_written
                        .fetch_add(records.len() as u64, Ordering::Relaxed);
                    return;
                }
                Err(e) => {
                    let msg = e.to_string();
                    tracing::error!(attempt, error = %msg, batch_len = records.len(), "Analytics batch write failed");

                    if !is_retryable(&msg) && attempt == 0 {
                        let mut sink_dlq_ok = all_dlq_succeeded;
                        for m in &valid_msgs {
                            if !self
                                .route_to_dlq(m, "NON_RETRYABLE_SINK_ERROR", Some(&msg))
                                .await
                            {
                                sink_dlq_ok = false;
                            }
                        }
                        if sink_dlq_ok {
                            if let Err(commit_err) = self.consumer.commit_batch(&messages).await {
                                tracing::error!(error = %commit_err, "Failed to commit DLQ-routed batch");
                            }
                        }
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

                    self.stats.write_retries.fetch_add(1, Ordering::Relaxed);
                    self.retry_strategy.wait(attempt).await;
                    attempt += 1;
                }
            }
        }
    }
}
