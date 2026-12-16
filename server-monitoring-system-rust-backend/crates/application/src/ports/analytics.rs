use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::ingest::RawHitRecord;
use domain::metrics::{
    ApiMetricsEntry, EndpointMetrics, EndpointStat, OverallStats, ServiceEndpointStat,
    ServiceSummary, TimeSeriesEntry,
};
use domain::tenant_config::TenantConfig;
use domain::DomainError;

/// CQRS Command / Write-side port for persisting raw API hits in micro-batches.
#[async_trait]
pub trait AnalyticsBatchWriter: Send + Sync {
    async fn write_raw_hits(&self, records: &[RawHitRecord]) -> Result<(), DomainError>;
}

/// CQRS Query / Read-side port for analytics dashboards and service health queries.
#[async_trait]
pub trait AnalyticsQueryReader: Send + Sync {
    async fn get_overall_stats(
        &self,
        client_id: Option<&str>,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<OverallStats, DomainError>;

    async fn get_top_endpoints(
        &self,
        client_id: Option<&str>,
        limit: i64,
        start_time: Option<DateTime<Utc>>,
        end_time: Option<DateTime<Utc>>,
    ) -> Result<Vec<EndpointStat>, DomainError>;

    async fn get_time_series(
        &self,
        client_id: Option<&str>,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<TimeSeriesEntry>, DomainError>;

    async fn get_endpoint_metrics_page(
        &self,
        client_id: &str,
        tenant_config: &TenantConfig,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<ApiMetricsEntry>, i64), DomainError>;

    async fn get_endpoint_metrics(
        &self,
        client_id: &str,
        service_name: &str,
        endpoint: &str,
        method: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<EndpointMetrics, DomainError>;

    async fn get_all_services_summary(
        &self,
        client_id: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Vec<ServiceSummary>, DomainError>;

    async fn get_service_summary(
        &self,
        client_id: &str,
        service_name: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Option<ServiceSummary>, DomainError>;

    async fn get_service_endpoints(
        &self,
        client_id: &str,
        service_name: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Vec<ServiceEndpointStat>, DomainError>;
}
