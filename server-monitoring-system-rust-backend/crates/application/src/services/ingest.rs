use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use domain::config::TenantConfig;
use domain::telemetry::ingest::{HitEvent, HitEventData, IngestContext};
use domain::DomainError;

use crate::cache::{QuotaCheckResult, QuotaTracker};
use crate::dto::request::ingest::IngestHitRequest;
use crate::dto::response::ingest::{
    BatchEventError, BatchIngestResponse, IngestResponse, IngestStatus,
};
use crate::messaging::{HitEventPublisher, PublishOutcome};

pub struct IngestService {
    publisher: Arc<dyn HitEventPublisher>,
    quota_tracker: Arc<dyn QuotaTracker>,
}

impl IngestService {
    pub fn new(
        publisher: Arc<dyn HitEventPublisher>,
        quota_tracker: Arc<dyn QuotaTracker>,
    ) -> Self {
        Self {
            publisher,
            quota_tracker,
        }
    }

    #[tracing::instrument(
        skip(self, context, tenant_config),
        fields(client_id = %context.client_id, service_name = %req.service_name, endpoint = %req.endpoint)
    )]
    pub async fn ingest_hit(
        &self,
        req: IngestHitRequest,
        context: &IngestContext,
        tenant_config: &TenantConfig,
    ) -> Result<IngestResponse, DomainError> {
        Self::validate(&req, context)?;

        if let QuotaCheckResult::Exceeded { count, limit } = self
            .quota_tracker
            .check_and_increment(&context.client_id, tenant_config.daily_ingest_quota, 1)
            .await?
        {
            tracing::warn!(client_id = %context.client_id, count, limit, "Daily ingest quota exceeded");
            return Ok(IngestResponse::quota_exceeded(count, limit));
        }

        let (event_id, now, envelope) = Self::build_envelope(req, context);
        match self.publisher.publish_hit(&envelope).await {
            Ok(PublishOutcome::Published) => Ok(IngestResponse {
                event_id,
                status: IngestStatus::Queued,
                timestamp: now,
                reason: None,
            }),
            Ok(PublishOutcome::RejectedCircuitOpen) => Ok(IngestResponse {
                event_id,
                status: IngestStatus::Rejected,
                timestamp: now,
                reason: Some("service_unavailable".to_string()),
            }),
            Err(e) => {
                tracing::error!(error = %e, "Failed to publish API hit");
                Err(DomainError::internal("Failed to process API hit"))
            }
        }
    }

    pub async fn ingest_batch(
        &self,
        events: Vec<IngestHitRequest>,
        context: &IngestContext,
        tenant_config: &TenantConfig,
        max_batch_size: usize,
    ) -> Result<BatchIngestResponse, DomainError> {
        if events.is_empty() {
            return Err(DomainError::bad_request(
                "Batch must contain at least one event",
            ));
        }
        if events.len() > max_batch_size {
            return Err(DomainError::bad_request(format!(
                "Batch size {} exceeds maximum of {max_batch_size}",
                events.len()
            )));
        }

        let total = events.len();
        let mut valid_indices = Vec::with_capacity(total);
        let mut envelopes = Vec::with_capacity(total);
        let mut rejected = Vec::new();

        for (index, req) in events.into_iter().enumerate() {
            if let Err(e) = Self::validate(&req, context) {
                rejected.push(BatchEventError {
                    index,
                    reason: e.to_string(),
                });
                continue;
            }
            let (_, _, envelope) = Self::build_envelope(req, context);
            valid_indices.push(index);
            envelopes.push(envelope);
        }

        if envelopes.is_empty() {
            return Ok(BatchIngestResponse {
                accepted: 0,
                rejected,
                total,
            });
        }

        // Charge quota only after validation so malformed events never exhaust daily limits.
        if let QuotaCheckResult::Exceeded { count, limit } = self
            .quota_tracker
            .check_and_increment(
                &context.client_id,
                tenant_config.daily_ingest_quota,
                envelopes.len() as i64,
            )
            .await?
        {
            return Ok(BatchIngestResponse::quota_exceeded(count, limit));
        }

        let results = self.publisher.publish_batch(&envelopes).await?;
        let mut accepted = 0usize;
        for (idx, res) in valid_indices.into_iter().zip(results.into_iter()) {
            match res {
                Ok(()) => accepted += 1,
                Err(e) => rejected.push(BatchEventError {
                    index: idx,
                    reason: e.to_string(),
                }),
            }
        }

        Ok(BatchIngestResponse {
            accepted,
            rejected,
            total,
        })
    }

    fn validate(req: &IngestHitRequest, context: &IngestContext) -> Result<(), DomainError> {
        if req.service_name.trim().is_empty() {
            return Err(DomainError::bad_request("serviceName is required"));
        }
        if req.endpoint.trim().is_empty() {
            return Err(DomainError::bad_request("endpoint is required"));
        }
        if context.client_id.is_empty() {
            return Err(DomainError::bad_request("clientId is required"));
        }

        const VALID_METHODS: &[&str] =
            &["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"];
        if !VALID_METHODS
            .iter()
            .any(|m| req.method.eq_ignore_ascii_case(m))
        {
            return Err(DomainError::bad_request(format!(
                "Invalid HTTP method: {}",
                req.method
            )));
        }

        if !(100..=599).contains(&req.status_code) {
            return Err(DomainError::bad_request(format!(
                "Invalid status code: {}",
                req.status_code
            )));
        }

        if req.latency_ms < 0.0 || !req.latency_ms.is_finite() {
            return Err(DomainError::bad_request(format!(
                "Latency must be finite and non-negative, got: {}",
                req.latency_ms
            )));
        }

        Ok(())
    }

    fn build_envelope(
        req: IngestHitRequest,
        context: &IngestContext,
    ) -> (String, chrono::DateTime<Utc>, HitEvent) {
        let event_id = Uuid::new_v4().to_string();
        let now = Utc::now();

        let envelope = HitEvent {
            event_type: "API_HIT".to_string(),
            data: HitEventData {
                event_id: event_id.clone(),
                timestamp: now,
                service_name: req.service_name,
                endpoint: req.endpoint,
                method: req.method.to_ascii_uppercase(),
                status_code: req.status_code,
                latency_ms: req.latency_ms,
                client_id: context.client_id.clone(),
                api_key_id: context.api_key_id.clone(),
                ip: if context.ip.is_empty() {
                    "unknown".to_string()
                } else {
                    context.ip.clone()
                },
                user_agent: context.user_agent.clone(),
            },
            published_at: now,
            attempt: 1,
        };
        (event_id, now, envelope)
    }
}
