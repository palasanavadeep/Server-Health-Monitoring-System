use std::sync::Arc;
use std::time::Duration;

use application::config::IngestWorkerConfig;
use application::messaging::{DeadLetterPublisher, EventBatchConsumer};
use application::repositories::AnalyticsWriter;
use application::services::resilient_publisher::ResilientDeadLetterPublisher;
use application::workers::ingest_batch_worker::BatchIngestWorker;
use infra_clickhouse::{create_clickhouse_client, ClickHouseAnalyticsWriter};
use infra_kafka::{KafkaBatchConsumer, KafkaEventPublisher};
use resilience::{CircuitBreaker, RetryStrategy};

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    let config = IngestWorkerConfig::from_env();
    observability::init_telemetry("ingestor-worker", &config.environment);

    tracing::info!(
        brokers = %config.kafka.brokers,
        topic = %config.kafka.raw_hits_topic,
        group = %config.kafka.consumer_group,
        clickhouse = %config.clickhouse.url,
        "Starting ClickHouse Kafka Ingestor Worker"
    );

    let startup_retry = RetryStrategy::new(
        config.startup_max_retries,
        config.startup_base_delay_ms,
        config.resilience.retry_max_delay_ms,
        config.resilience.retry_jitter_factor,
    );

    let mut attempt = 0u32;
    let (consumer, raw_dlq_publisher): (Box<dyn EventBatchConsumer>, Arc<dyn DeadLetterPublisher>) =
        loop {
            match (
                KafkaBatchConsumer::new(&config.kafka),
                KafkaEventPublisher::new(&config.kafka),
            ) {
                (Ok(c), Ok(p)) => break (Box::new(c), Arc::new(p)),
                (Err(e), _) | (_, Err(e)) => {
                    attempt += 1;
                    tracing::error!(attempt, error = %e, "Failed to initialize Kafka worker clients");
                    if !startup_retry.should_retry(attempt) {
                        std::process::exit(1);
                    }
                    startup_retry.wait(attempt - 1).await;
                }
            }
        };

    let ch_client = create_clickhouse_client(&config.clickhouse);
    let writer: Arc<dyn AnalyticsWriter> = Arc::new(ClickHouseAnalyticsWriter::new(ch_client));

    let circuit_breaker = Arc::new(CircuitBreaker::new(
        config.resilience.cb_failure_threshold,
        config.resilience.cb_cooldown_ms,
        config.resilience.cb_half_open_attempts,
    ));
    let retry_strategy = Arc::new(RetryStrategy::new(
        config.kafka.retry_attempts,
        config.kafka.retry_delay_ms,
        config.resilience.retry_max_delay_ms,
        config.resilience.retry_jitter_factor,
    ));
    let dlq_publisher: Arc<dyn DeadLetterPublisher> =
        Arc::new(ResilientDeadLetterPublisher::new(raw_dlq_publisher, retry_strategy.clone()));

    let worker = BatchIngestWorker::new(
        consumer,
        dlq_publisher,
        writer,
        circuit_breaker,
        retry_strategy,
        config.kafka.dlq_topic.clone(),
        config.batch_max_size,
        config.batch_flush_interval_ms,
    );

    let shutdown = worker.shutdown_handle();
    let stats = worker.stats();
    let stats_shutdown = shutdown.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            tokio::select! {
                _ = stats_shutdown.cancelled() => break,
                _ = interval.tick() => {
                    let (batches, written, dlq_ok, dlq_err, retries) = stats.snapshot();
                    tracing::info!(
                        batches_committed = batches,
                        events_written = written,
                        dlq_routed = dlq_ok,
                        dlq_failures = dlq_err,
                        write_retries = retries,
                        "ingestor-worker heartbeat"
                    );
                }
            }
        }
    });

    let handle = tokio::spawn(worker.run());

    application::shutdown::wait_for_signal().await;
    tracing::info!("Shutdown signal received — draining ingestor-worker");
    shutdown.cancel();

    let drain_timeout = Duration::from_secs(config.graceful_shutdown_secs);
    if tokio::time::timeout(drain_timeout, handle).await.is_err() {
        tracing::warn!("ingestor-worker did not drain within timeout");
    }
}
