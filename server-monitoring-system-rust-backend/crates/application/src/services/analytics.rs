use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};

use domain::config::TenantConfig;
use domain::telemetry::metrics::ServiceHealthStatus;
use domain::{ClientId, DomainError};

use crate::dto::response::analytics::{
    ApiMetricsResponse, DashboardResponse, EndpointMetricsResponse, EndpointStatResponse,
    OverallStatsResponse, ServiceEndpointStatResponse, ServiceHealthResponse,
    ServiceMetricsResponse, ServiceSummaryResponse, TimeRange, TimeSeriesEntryResponse,
};
use crate::repositories::AnalyticsReader;

pub struct AnalyticsService {
    reader: Arc<dyn AnalyticsReader>,
}

impl AnalyticsService {
    pub fn new(reader: Arc<dyn AnalyticsReader>) -> Self {
        Self { reader }
    }

    fn resolve_time_range(
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> (DateTime<Utc>, DateTime<Utc>) {
        let end = end_ms
            .and_then(DateTime::from_timestamp_millis)
            .unwrap_or_else(Utc::now);
        let start = start_ms
            .and_then(DateTime::from_timestamp_millis)
            .unwrap_or_else(|| Utc::now() - Duration::hours(24));
        (start, end)
    }

    fn error_rate(error_hits: i64, total_hits: i64) -> f64 {
        if total_hits == 0 {
            return 0.0;
        }
        ((error_hits as f64 / total_hits as f64) * 10_000.0).round() / 100.0
    }

    fn throughput_rpm(total_hits: i64, window_minutes: f64) -> f64 {
        if window_minutes <= 0.0 {
            return 0.0;
        }
        (total_hits as f64 / window_minutes * 100.0).round() / 100.0
    }

    pub async fn get_overall_stats(
        &self,
        client_id: Option<&ClientId>,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> Result<OverallStatsResponse, DomainError> {
        let (start, end) = Self::resolve_time_range(start_ms, end_ms);
        let stats = self.reader.get_overall_stats(client_id, start, end).await?;

        Ok(OverallStatsResponse {
            total_hits: stats.total_hits,
            error_hits: stats.error_hits,
            success_hits: stats.total_hits - stats.error_hits,
            error_rate: Self::error_rate(stats.error_hits, stats.total_hits),
            avg_latency: stats.avg_latency,
            unique_services: stats.unique_services,
            unique_endpoints: stats.unique_endpoints,
            time_range: TimeRange { start, end },
        })
    }

    pub async fn get_top_endpoints(
        &self,
        client_id: Option<&ClientId>,
        limit: i64,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> Result<Vec<EndpointStatResponse>, DomainError> {
        let start = start_ms.and_then(DateTime::from_timestamp_millis);
        let end = end_ms.and_then(DateTime::from_timestamp_millis);
        let endpoints = self
            .reader
            .get_top_endpoints(client_id, limit, start, end)
            .await?;

        Ok(endpoints
            .into_iter()
            .map(|ep| EndpointStatResponse {
                service_name: ep.service_name,
                endpoint: ep.endpoint,
                method: ep.method,
                total_hits: ep.total_hits,
                avg_latency: ep.avg_latency,
                error_hits: ep.error_hits,
                error_rate: Self::error_rate(ep.error_hits, ep.total_hits),
            })
            .collect())
    }

    pub async fn get_time_series(
        &self,
        client_id: Option<&ClientId>,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
        limit: i64,
    ) -> Result<Vec<TimeSeriesEntryResponse>, DomainError> {
        let (start, end) = Self::resolve_time_range(start_ms, end_ms);
        let rows = self
            .reader
            .get_time_series(client_id, start, end, limit)
            .await?;

        Ok(rows
            .into_iter()
            .map(|r| TimeSeriesEntryResponse {
                service_name: r.service_name,
                endpoint: r.endpoint,
                method: r.method,
                total_hits: r.total_hits,
                error_hits: r.error_hits,
                avg_latency: r.avg_latency,
                min_latency: r.min_latency,
                max_latency: r.max_latency,
                time_bucket: r.time_bucket,
            })
            .collect())
    }

    pub async fn get_endpoint_metrics_page(
        &self,
        client_id: &ClientId,
        tenant_config: &TenantConfig,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
        page: i64,
        limit: i64,
    ) -> Result<(Vec<ApiMetricsResponse>, i64, i64, i64), DomainError> {
        let page = page.max(1);
        let limit = limit.clamp(1, 100);
        let offset = (page - 1) * limit;

        let default_days = tenant_config.data_retention_days.clamp(1, 30) as i64;
        let end = end_ms
            .and_then(DateTime::from_timestamp_millis)
            .unwrap_or_else(Utc::now);
        let retention_floor =
            Utc::now() - Duration::days(tenant_config.data_retention_days.max(1) as i64);
        let start = start_ms
            .and_then(DateTime::from_timestamp_millis)
            .unwrap_or_else(|| end - Duration::days(default_days))
            .max(retention_floor);

        let (rows, total) = self
            .reader
            .get_endpoint_metrics_page(client_id, tenant_config, start, end, limit, offset)
            .await?;

        let items = rows
            .into_iter()
            .map(|r| ApiMetricsResponse {
                service_name: r.service_name,
                endpoint: r.endpoint,
                method: r.method,
                total_hits: r.total_hits,
                error_hits: r.error_hits,
                success_hits: r.total_hits - r.error_hits,
                error_rate: Self::error_rate(r.error_hits, r.total_hits),
                avg_latency: r.avg_latency,
                min_latency: r.min_latency,
                max_latency: r.max_latency,
                percentiles: r.metrics.percentiles,
                status_distribution: r.metrics.status_distribution,
                apdex: r.metrics.apdex,
                throughput_rpm: r.metrics.throughput_rpm,
            })
            .collect();

        Ok((items, total, page, limit))
    }

    pub async fn get_endpoint_metrics(
        &self,
        client_id: &ClientId,
        service_name: &str,
        endpoint: &str,
        method: &str,
        tenant_config: &TenantConfig,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> Result<EndpointMetricsResponse, DomainError> {
        let (start, end) = Self::resolve_time_range(start_ms, end_ms);
        let metrics = self
            .reader
            .get_endpoint_metrics(
                client_id,
                service_name,
                endpoint,
                method,
                tenant_config,
                start,
                end,
            )
            .await?;

        Ok(EndpointMetricsResponse {
            percentiles: metrics.percentiles,
            status_distribution: metrics.status_distribution,
            apdex: metrics.apdex,
            throughput_rpm: metrics.throughput_rpm,
            time_range: TimeRange { start, end },
        })
    }

    pub async fn get_dashboard(
        &self,
        client_id: Option<&ClientId>,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> DashboardResponse {
        let (stats_res, top_res, ts_res) = tokio::join!(
            self.get_overall_stats(client_id, start_ms, end_ms),
            self.get_top_endpoints(client_id, 5, start_ms, end_ms),
            self.get_time_series(client_id, start_ms, end_ms, 168),
        );

        if let Err(ref e) = stats_res {
            tracing::error!(error = %e, "get_dashboard: failed to fetch overall stats");
        }
        if let Err(ref e) = top_res {
            tracing::error!(error = %e, "get_dashboard: failed to fetch top endpoints");
        }
        if let Err(ref e) = ts_res {
            tracing::error!(error = %e, "get_dashboard: failed to fetch time series");
        }

        DashboardResponse {
            stats: stats_res.ok(),
            top_endpoints: top_res.ok(),
            recent_activity: ts_res.ok(),
        }
    }

    pub async fn get_services_health(
        &self,
        client_id: &ClientId,
        tenant_config: &TenantConfig,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> Result<Vec<ServiceHealthResponse>, DomainError> {
        let (start, end) = Self::resolve_time_range(start_ms, end_ms);
        let window_minutes = ((end - start).num_seconds() as f64 / 60.0).max(1.0);

        let summaries = self
            .reader
            .get_all_services_summary(client_id, tenant_config, start, end)
            .await?;

        Ok(summaries
            .into_iter()
            .map(|s| {
                let error_rate = Self::error_rate(s.error_hits, s.total_hits);
                let status = ServiceHealthStatus::classify(s.apdex.score, error_rate);

                ServiceHealthResponse {
                    service_name: s.service_name,
                    total_hits: s.total_hits,
                    error_hits: s.error_hits,
                    success_hits: s.total_hits - s.error_hits,
                    error_rate,
                    avg_latency: s.avg_latency,
                    p99_latency: s.percentiles.p99,
                    apdex: s.apdex.score,
                    throughput_rpm: Self::throughput_rpm(s.total_hits, window_minutes),
                    endpoint_count: s.endpoint_count,
                    status,
                    status_distribution: s.status_distribution,
                }
            })
            .collect())
    }

    pub async fn get_service_metrics(
        &self,
        client_id: &ClientId,
        service_name: &str,
        tenant_config: &TenantConfig,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> Result<ServiceMetricsResponse, DomainError> {
        let (start, end) = Self::resolve_time_range(start_ms, end_ms);
        let window_minutes = ((end - start).num_seconds() as f64 / 60.0).max(1.0);

        let (summary_res, endpoints_res) = tokio::join!(
            self.reader
                .get_service_summary(client_id, service_name, tenant_config, start, end),
            self.reader
                .get_service_endpoints(client_id, service_name, tenant_config, start, end),
        );

        let summary_domain = summary_res?.ok_or_else(|| {
            DomainError::not_found(format!(
                "Service '{}' has no data in the requested time range",
                service_name
            ))
        })?;
        let endpoint_stats = endpoints_res?;

        let error_rate = Self::error_rate(summary_domain.error_hits, summary_domain.total_hits);
        let status = ServiceHealthStatus::classify(summary_domain.apdex.score, error_rate);

        let summary = ServiceSummaryResponse {
            total_hits: summary_domain.total_hits,
            error_hits: summary_domain.error_hits,
            success_hits: summary_domain.total_hits - summary_domain.error_hits,
            error_rate,
            avg_latency: summary_domain.avg_latency,
            min_latency: summary_domain.min_latency,
            max_latency: summary_domain.max_latency,
            throughput_rpm: Self::throughput_rpm(summary_domain.total_hits, window_minutes),
            percentiles: summary_domain.percentiles,
            apdex: summary_domain.apdex,
            status_distribution: summary_domain.status_distribution,
            status,
        };

        let endpoints = endpoint_stats
            .into_iter()
            .map(|e| ServiceEndpointStatResponse {
                endpoint: e.endpoint,
                method: e.method,
                total_hits: e.total_hits,
                error_hits: e.error_hits,
                error_rate: e.error_rate,
                avg_latency: e.avg_latency,
                p99_latency: e.p99_latency,
                apdex_score: e.apdex_score,
            })
            .collect();

        Ok(ServiceMetricsResponse {
            service_name: service_name.to_string(),
            summary,
            endpoints,
            time_range: TimeRange { start, end },
        })
    }
}
