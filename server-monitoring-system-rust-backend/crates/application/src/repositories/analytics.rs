use async_trait::async_trait;
use chrono::{DateTime, Utc};

use domain::config::TenantConfig;
use domain::telemetry::ingest::RawHitRecord;
use domain::telemetry::metrics::{
    ApiMetricsEntry, EndpointMetrics, EndpointStat, OverallStats, ServiceEndpointStat,
    ServiceSummary, TimeSeriesEntry,
};
use domain::{ClientId, DomainError};

/// Write-side analytics contract for persisting raw hit micro-batches.
#[async_trait]
pub trait AnalyticsWriter: Send + Sync {
    async fn write_raw_hits(&self, records: &[RawHitRecord]) -> Result<(), DomainError>;
}

/// Read-side analytics contract for dashboards, percentile rollups, and service health.
#[async_trait]
pub trait AnalyticsReader: Send + Sync {
    async fn get_overall_stats(
        &self,
        client_id: Option<&ClientId>,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<OverallStats, DomainError>;

    async fn get_top_endpoints(
        &self,
        client_id: Option<&ClientId>,
        limit: i64,
        start_time: Option<DateTime<Utc>>,
        end_time: Option<DateTime<Utc>>,
    ) -> Result<Vec<EndpointStat>, DomainError>;

    async fn get_time_series(
        &self,
        client_id: Option<&ClientId>,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<TimeSeriesEntry>, DomainError>;

    async fn get_endpoint_metrics_page(
        &self,
        client_id: &ClientId,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<ApiMetricsEntry>, i64), DomainError>;

    async fn get_endpoint_metrics(
        &self,
        client_id: &ClientId,
        service_name: &str,
        endpoint: &str,
        method: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<EndpointMetrics, DomainError>;

    async fn get_all_services_summary(
        &self,
        client_id: &ClientId,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Vec<ServiceSummary>, DomainError>;

    async fn get_service_summary(
        &self,
        client_id: &ClientId,
        service_name: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Option<ServiceSummary>, DomainError>;

    async fn get_service_endpoints(
        &self,
        client_id: &ClientId,
        service_name: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Vec<ServiceEndpointStat>, DomainError>;
}
