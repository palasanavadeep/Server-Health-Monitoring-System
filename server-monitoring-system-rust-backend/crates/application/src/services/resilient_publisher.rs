use std::sync::Arc;

use async_trait::async_trait;
use domain::telemetry::ingest::HitEvent;
use domain::DomainError;
use resilience::{is_retryable, CircuitBreaker, RetryStrategy};

use crate::messaging::{DeadLetterPublisher, HitEventPublisher, PublishOutcome};

/// Wraps any `HitEventPublisher` with circuit-breaker protection and exponential backoff retries.
pub struct ResilientHitPublisher {
    inner: Arc<dyn HitEventPublisher>,
    circuit_breaker: Arc<CircuitBreaker>,
    retry_strategy: Arc<RetryStrategy>,
}

impl ResilientHitPublisher {
    pub fn new(
        inner: Arc<dyn HitEventPublisher>,
        circuit_breaker: Arc<CircuitBreaker>,
        retry_strategy: Arc<RetryStrategy>,
    ) -> Self {
        Self {
            inner,
            circuit_breaker,
            retry_strategy,
        }
    }
}

#[async_trait]
impl HitEventPublisher for ResilientHitPublisher {
    async fn publish_hit(&self, event: &HitEvent) -> Result<PublishOutcome, DomainError> {
        if !self.circuit_breaker.allow_request() {
            tracing::warn!("Circuit breaker OPEN — rejecting publish_hit");
            return Ok(PublishOutcome::RejectedCircuitOpen);
        }

        let mut attempt = 0u32;
        loop {
            match self.inner.publish_hit(event).await {
                Ok(outcome) => {
                    self.circuit_breaker.on_success();
                    return Ok(outcome);
                }
                Err(err) => {
                    let msg = err.to_string();
                    if !is_retryable(&msg) || !self.retry_strategy.should_retry(attempt) {
                        self.circuit_breaker.on_failure();
                        return Err(err);
                    }
                    tracing::warn!(attempt, error = %msg, "Retrying event publish");
                    self.retry_strategy.wait(attempt).await;
                    attempt += 1;
                }
            }
        }
    }

    async fn publish_batch(
        &self,
        events: &[HitEvent],
    ) -> Result<Vec<Result<(), DomainError>>, DomainError> {
        if !self.circuit_breaker.allow_request() {
            tracing::warn!("Circuit breaker OPEN — rejecting publish_batch");
            return Err(DomainError::unavailable("service_unavailable"));
        }

        let mut attempt = 0u32;
        loop {
            match self.inner.publish_batch(events).await {
                Ok(outcomes) => {
                    let any_transient_err = outcomes
                        .iter()
                        .any(|r| matches!(r, Err(e) if is_retryable(&e.to_string())));
                    if any_transient_err {
                        self.circuit_breaker.on_failure();
                    } else {
                        self.circuit_breaker.on_success();
                    }
                    return Ok(outcomes);
                }
                Err(err) => {
                    let msg = err.to_string();
                    if !is_retryable(&msg) || !self.retry_strategy.should_retry(attempt) {
                        self.circuit_breaker.on_failure();
                        return Err(err);
                    }
                    tracing::warn!(attempt, error = %msg, "Retrying batch publish");
                    self.retry_strategy.wait(attempt).await;
                    attempt += 1;
                }
            }
        }
    }
}

/// Wraps a `DeadLetterPublisher` with retry protection for transient broker failures.
pub struct ResilientDeadLetterPublisher {
    inner: Arc<dyn DeadLetterPublisher>,
    retry_strategy: Arc<RetryStrategy>,
}

impl ResilientDeadLetterPublisher {
    pub fn new(inner: Arc<dyn DeadLetterPublisher>, retry_strategy: Arc<RetryStrategy>) -> Self {
        Self {
            inner,
            retry_strategy,
        }
    }
}

#[async_trait]
impl DeadLetterPublisher for ResilientDeadLetterPublisher {
    async fn publish_dlq(
        &self,
        dlq_topic: &str,
        key: Option<&str>,
        payload: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<(), DomainError> {
        let mut attempt = 0u32;
        loop {
            match self.inner.publish_dlq(dlq_topic, key, payload, headers).await {
                Ok(()) => return Ok(()),
                Err(err) => {
                    let msg = err.to_string();
                    if !is_retryable(&msg) || !self.retry_strategy.should_retry(attempt) {
                        return Err(err);
                    }
                    tracing::warn!(attempt, error = %msg, "Retrying DLQ publish");
                    self.retry_strategy.wait(attempt).await;
                    attempt += 1;
                }
            }
        }
    }
}
