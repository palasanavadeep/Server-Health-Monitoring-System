//! Ingest messaging envelope & analytics raw hit record.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Event envelope published onto the message broker (e.g., Kafka topic `api.hits.raw`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitEvent {
    #[serde(rename = "type")]
    pub event_type: String,
    pub data: HitEventData,
    pub published_at: DateTime<Utc>,
    pub attempt: u32,
}

/// Payload inside the `HitEvent` envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitEventData {
    pub event_id: String,
    pub timestamp: DateTime<Utc>,
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
    pub status_code: u16,
    pub latency_ms: f64,
    pub client_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key_id: Option<String>,
    #[serde(default = "default_ip")]
    pub ip: String,
    #[serde(default)]
    pub user_agent: String,
}

fn default_ip() -> String {
    "unknown".to_string()
}

/// Normalized raw hit record persisted to the analytics OLAP store (ClickHouse).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawHitRecord {
    pub event_id: String,
    pub client_id: String,
    pub api_key_id: String,
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
    pub status_code: u16,
    pub latency_ms: f64,
    pub ip: String,
    pub user_agent: String,
    pub timestamp: DateTime<Utc>,
}

impl From<HitEventData> for RawHitRecord {
    fn from(d: HitEventData) -> Self {
        Self {
            event_id: d.event_id,
            client_id: d.client_id,
            api_key_id: d.api_key_id.unwrap_or_default(),
            service_name: d.service_name,
            endpoint: d.endpoint,
            method: d.method,
            status_code: d.status_code,
            latency_ms: d.latency_ms,
            ip: d.ip,
            user_agent: d.user_agent,
            timestamp: d.timestamp,
        }
    }
}
