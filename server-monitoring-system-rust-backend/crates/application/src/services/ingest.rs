use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use domain::ingest::{HitEvent, HitEventData};
use domain::tenant_config::TenantConfig;
use domain::DomainError;

use crate::dto::request::ingest::IngestHitRequest;
use crate::dto::response::ingest::{
    BatchEventError, BatchIngestResponse, IngestResponse, IngestStatus,
};
use crate::ports::cache::{QuotaCheckResult, QuotaTrackerPort};
use crate::ports::messaging::{EventPublisher, PublishOutcome};

pub struct IngestService {
    producer: Arc<dyn EventPublisher>,
    quota_tracker: Arc<dyn QuotaTrackerPort>,
}

impl IngestService {
    pub fn new(
        producer: Arc<dyn EventPublisher>,
        quota_tracker: Arc<dyn QuotaTrackerPort>,
    ) -> Self {
        Self {
            producer,
            quota_tracker,
        }
    }

    #[tracing::instrument(
        skip(self, tenant_config),
        fields(service_name = %req.service_name, endpoint = %req.endpoint)
    )]
    pub async fn ingest_hit(
        &self,
        req: IngestHitRequest,
        tenant_config: &TenantConfig,
    ) -> Result<IngestResponse, DomainError> {
        self.validate(&req)?;

        if let QuotaCheckResult::Exceeded { count, limit } = self
            .quota_tracker
            .check_and_increment(&req.client_id, tenant_config.daily_ingest_quota, 1)
            .await?
        {
            tracing::warn!(client_id = %req.client_id, count, limit, "Daily ingest quota exceeded");
            return Ok(IngestResponse::quota_exceeded(count, limit));
        }

        let (event_id, now, envelope) = Self::build_envelope(req);
        match self.producer.publish_hit(&envelope).await {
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

        let batch_size = events.len() as i64;
        let client_id = events.first().map(|e| e.client_id.as_str()).unwrap_or("");

        if let QuotaCheckResult::Exceeded { count, limit } = self
            .quota_tracker
            .check_and_increment(client_id, tenant_config.daily_ingest_quota, batch_size)
            .await?
        {
            return Ok(BatchIngestResponse::quota_exceeded(count, limit));
        }

        let total = events.len();
        let mut valid_indices = Vec::with_capacity(total);
        let mut envelopes = Vec::with_capacity(total);
        let mut rejected = Vec::new();

        for (index, req) in events.into_iter().enumerate() {
            if let Err(e) = self.validate(&req) {
                rejected.push(BatchEventError {
                    index,
                    reason: e.to_string(),
                });
                continue;
            }
            let (_, _, envelope) = Self::build_envelope(req);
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

        let results = self.producer.publish_batch(&envelopes).await?;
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

    fn validate(&self, req: &IngestHitRequest) -> Result<(), DomainError> {
        if req.service_name.trim().is_empty() {
            return Err(DomainError::bad_request("serviceName is required"));
        }
        if req.endpoint.trim().is_empty() {
            return Err(DomainError::bad_request("endpoint is required"));
        }
        if req.client_id.trim().is_empty() {
            return Err(DomainError::bad_request("clientId is required"));
        }

        const VALID_METHODS: &[&str] =
            &["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"];
        if !VALID_METHODS.contains(&req.method.to_uppercase().as_str()) {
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

    fn build_envelope(req: IngestHitRequest) -> (String, chrono::DateTime<Utc>, HitEvent) {
        let event_id = Uuid::new_v4().to_string();
        let now = Utc::now();

        let envelope = HitEvent {
            event_type: "API_HIT".to_string(),
            data: HitEventData {
                event_id: event_id.clone(),
                timestamp: now,
                service_name: req.service_name,
                endpoint: req.endpoint,
                method: req.method.to_uppercase(),
                status_code: req.status_code,
                latency_ms: req.latency_ms,
                client_id: req.client_id,
                api_key_id: req.api_key_id,
                ip: req.ip.unwrap_or_else(|| "unknown".to_string()),
                user_agent: req.user_agent.unwrap_or_default(),
            },
            published_at: now,
            attempt: 1,
        };
        (event_id, now, envelope)
    }
}
