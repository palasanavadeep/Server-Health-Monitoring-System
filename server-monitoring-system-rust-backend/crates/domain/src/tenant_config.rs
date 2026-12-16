//! Tenant configuration domain types (Option 2B: no histogram profiles).
//!
//! ClickHouse computes percentiles natively via DDSketch across all latency
//! ranges automatically, so per-tenant configuration focuses on:
//! - `apdex_threshold_ms` — the Apdex T value used for satisfaction scoring
//! - `data_retention_days` — retention window for tenant analytics data
//! - `daily_ingest_quota` — optional soft/hard daily ingest limit

use serde::{Deserialize, Serialize};

/// Per-tenant metric configuration stored in the Control Plane (PostgreSQL).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantConfig {
    pub client_id: String,
    /// Apdex T threshold in milliseconds. Requests <= T are Satisfied.
    pub apdex_threshold_ms: f64,
    /// Retention window in days for analytics data.
    pub data_retention_days: i32,
    /// Daily ingest quota. `None` = unlimited.
    pub daily_ingest_quota: Option<i64>,
}

impl Default for TenantConfig {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            apdex_threshold_ms: 500.0,
            data_retention_days: 90,
            daily_ingest_quota: None,
        }
    }
}

fn deserialize_double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// Partial update request for tenant configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantConfigUpdate {
    #[serde(default)]
    pub apdex_threshold_ms: Option<f64>,
    #[serde(default)]
    pub data_retention_days: Option<i32>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub daily_ingest_quota: Option<Option<i64>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deserialize_tenant_config_update_omitted_quota() {
        let json = r#"{"apdexThresholdMs": 300.0}"#;
        let update: TenantConfigUpdate = serde_json::from_str(json).unwrap();
        assert_eq!(update.daily_ingest_quota, None);
    }

    #[test]
    fn test_deserialize_tenant_config_update_null_quota_unlimited() {
        let json = r#"{"dailyIngestQuota": null}"#;
        let update: TenantConfigUpdate = serde_json::from_str(json).unwrap();
        assert_eq!(update.daily_ingest_quota, Some(None));
    }

    #[test]
    fn test_deserialize_tenant_config_update_custom_quota() {
        let json = r#"{"dailyIngestQuota": 500000}"#;
        let update: TenantConfigUpdate = serde_json::from_str(json).unwrap();
        assert_eq!(update.daily_ingest_quota, Some(Some(500000)));
    }
}
