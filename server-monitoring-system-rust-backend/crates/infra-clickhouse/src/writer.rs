use async_trait::async_trait;
use chrono::{DateTime, Utc};
use clickhouse::{Client, Row};
use serde::Serialize;

use application::ports::analytics::AnalyticsBatchWriter;
use domain::ingest::RawHitRecord;
use domain::DomainError;

#[derive(Debug, Row, Serialize)]
struct RawHitRow<'a> {
    event_id: &'a str,
    client_id: &'a str,
    api_key_id: &'a str,
    service_name: &'a str,
    endpoint: &'a str,
    method: &'a str,
    status_code: u16,
    latency_ms: f64,
    ip: &'a str,
    user_agent: &'a str,
    #[serde(with = "clickhouse::serde::chrono::datetime64::millis")]
    timestamp: DateTime<Utc>,
}

/// High-throughput columnar RowBinary batch writer for ClickHouse `raw_hits`.
///
/// Materialized views in ClickHouse automatically roll up every inserted block
/// into `endpoint_metrics_hourly` (`AggregatingMergeTree`).
pub struct ClickHouseAnalyticsWriter {
    client: Client,
}

impl ClickHouseAnalyticsWriter {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

#[async_trait]
impl AnalyticsBatchWriter for ClickHouseAnalyticsWriter {
    async fn write_raw_hits(&self, records: &[RawHitRecord]) -> Result<(), DomainError> {
        if records.is_empty() {
            return Ok(());
        }

        let mut insert = self
            .client
            .insert("raw_hits")
            .map_err(|e| DomainError::storage(format!("ClickHouse insert init failed: {e}")))?;

        for r in records {
            let row = RawHitRow {
                event_id: &r.event_id,
                client_id: &r.client_id,
                api_key_id: &r.api_key_id,
                service_name: &r.service_name,
                endpoint: &r.endpoint,
                method: &r.method,
                status_code: r.status_code,
                latency_ms: r.latency_ms,
                ip: &r.ip,
                user_agent: &r.user_agent,
                timestamp: r.timestamp,
            };
            insert
                .write(&row)
                .await
                .map_err(|e| DomainError::storage(format!("ClickHouse row write failed: {e}")))?;
        }

        insert
            .end()
            .await
            .map_err(|e| DomainError::storage(format!("ClickHouse insert commit failed: {e}")))?;

        Ok(())
    }
}
