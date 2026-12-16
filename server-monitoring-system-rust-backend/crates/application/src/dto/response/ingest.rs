use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestResponse {
    pub event_id: String,
    pub status: IngestStatus,
    pub timestamp: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl IngestResponse {
    pub fn quota_exceeded(count: i64, limit: i64) -> Self {
        Self {
            event_id: String::new(),
            status: IngestStatus::Rejected,
            timestamp: Utc::now(),
            reason: Some(format!("daily_quota_exceeded:{count}/{limit}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngestStatus {
    Queued,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchIngestResponse {
    pub accepted: usize,
    pub rejected: Vec<BatchEventError>,
    pub total: usize,
}

impl BatchIngestResponse {
    pub fn quota_exceeded(count: i64, limit: i64) -> Self {
        Self {
            accepted: 0,
            total: 0,
            rejected: vec![BatchEventError {
                index: 0,
                reason: format!("daily_quota_exceeded:{count}/{limit}"),
            }],
        }
    }

    pub fn is_fully_accepted(&self) -> bool {
        self.rejected.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchEventError {
    pub index: usize,
    pub reason: String,
}
