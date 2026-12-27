use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use domain::telemetry::metrics::{
    ApdexScore, LatencyPercentiles, ServiceHealthStatus, StatusDistribution,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeRange {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverallStatsResponse {
    pub total_hits: i64,
    pub error_hits: i64,
    pub success_hits: i64,
    pub error_rate: f64,
    pub avg_latency: f64,
    pub unique_services: i64,
    pub unique_endpoints: i64,
    pub time_range: TimeRange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointStatResponse {
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
    pub total_hits: i64,
    pub avg_latency: f64,
    pub error_hits: i64,
    pub error_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeSeriesEntryResponse {
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
    pub total_hits: i64,
    pub error_hits: i64,
    pub avg_latency: f64,
    pub min_latency: f64,
    pub max_latency: f64,
    pub time_bucket: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiMetricsResponse {
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
    pub total_hits: i64,
    pub error_hits: i64,
    pub success_hits: i64,
    pub error_rate: f64,
    pub avg_latency: f64,
    pub min_latency: f64,
    pub max_latency: f64,
    pub percentiles: LatencyPercentiles,
    pub status_distribution: StatusDistribution,
    pub apdex: ApdexScore,
    pub throughput_rpm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointMetricsResponse {
    pub percentiles: LatencyPercentiles,
    pub status_distribution: StatusDistribution,
    pub apdex: ApdexScore,
    pub throughput_rpm: f64,
    pub time_range: TimeRange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardResponse {
    pub stats: Option<OverallStatsResponse>,
    pub top_endpoints: Option<Vec<EndpointStatResponse>>,
    #[serde(rename = "recentActitivy")]
    pub recent_activity: Option<Vec<TimeSeriesEntryResponse>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHealthResponse {
    pub service_name: String,
    pub total_hits: i64,
    pub error_hits: i64,
    pub success_hits: i64,
    pub error_rate: f64,
    pub avg_latency: f64,
    pub p99_latency: f64,
    pub apdex: f64,
    pub throughput_rpm: f64,
    pub endpoint_count: i64,
    pub status: ServiceHealthStatus,
    pub status_distribution: StatusDistribution,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSummaryResponse {
    pub total_hits: i64,
    pub error_hits: i64,
    pub success_hits: i64,
    pub error_rate: f64,
    pub avg_latency: f64,
    pub min_latency: f64,
    pub max_latency: f64,
    pub throughput_rpm: f64,
    pub percentiles: LatencyPercentiles,
    pub apdex: ApdexScore,
    pub status_distribution: StatusDistribution,
    pub status: ServiceHealthStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceEndpointStatResponse {
    pub endpoint: String,
    pub method: String,
    pub total_hits: i64,
    pub error_hits: i64,
    pub error_rate: f64,
    pub avg_latency: f64,
    pub p99_latency: f64,
    pub apdex_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceMetricsResponse {
    pub service_name: String,
    pub summary: ServiceSummaryResponse,
    pub endpoints: Vec<ServiceEndpointStatResponse>,
    pub time_range: TimeRange,
}
