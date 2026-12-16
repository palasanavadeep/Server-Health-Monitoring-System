//! Metrics domain types shared between analytics ports and application services.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Overall statistics aggregated across all endpoints for a time range.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OverallStats {
    pub total_hits: i64,
    pub error_hits: i64,
    pub avg_latency: f64,
    pub unique_services: i64,
    pub unique_endpoints: i64,
}

/// Summary statistics for a single endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointStat {
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
    pub total_hits: i64,
    pub avg_latency: f64,
    pub error_hits: i64,
}

/// One time-bucket row from a time-series query.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeSeriesEntry {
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

/// Full aggregated row for one endpoint, including computed performance metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiMetricsEntry {
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
    pub total_hits: i64,
    pub error_hits: i64,
    pub avg_latency: f64,
    pub min_latency: f64,
    pub max_latency: f64,
    pub metrics: EndpointMetrics,
}

/// Health status of a service derived from Apdex and error rate.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceHealthStatus {
    Healthy,
    Degraded,
    Critical,
}

impl ServiceHealthStatus {
    pub fn classify(apdex_score: f64, error_rate_pct: f64) -> Self {
        if apdex_score >= 0.9 && error_rate_pct <= 1.0 {
            Self::Healthy
        } else if apdex_score >= 0.7 && error_rate_pct <= 5.0 {
            Self::Degraded
        } else {
            Self::Critical
        }
    }
}

/// Aggregated summary for a single service.
#[derive(Debug, Clone)]
pub struct ServiceSummary {
    pub service_name: String,
    pub total_hits: i64,
    pub error_hits: i64,
    pub avg_latency: f64,
    pub min_latency: f64,
    pub max_latency: f64,
    pub endpoint_count: i64,
    pub percentiles: LatencyPercentiles,
    pub apdex: ApdexScore,
    pub status_distribution: StatusDistribution,
}

/// Endpoint stat used in the service detail endpoint list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceEndpointStat {
    pub endpoint: String,
    pub method: String,
    pub total_hits: i64,
    pub error_hits: i64,
    pub avg_latency: f64,
    pub p99_latency: f64,
    pub apdex_score: f64,
    pub error_rate: f64,
}

/// Performance metrics for a single endpoint aggregation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EndpointMetrics {
    pub percentiles: LatencyPercentiles,
    pub status_distribution: StatusDistribution,
    pub apdex: ApdexScore,
    pub throughput_rpm: f64,
}

/// Latency percentile estimates (ms).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LatencyPercentiles {
    pub p50: f64,
    pub p75: f64,
    pub p90: f64,
    pub p95: f64,
    pub p99: f64,
}

/// HTTP response status class distribution.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatusDistribution {
    pub status_1xx: i64,
    pub status_2xx: i64,
    pub status_3xx: i64,
    pub status_4xx: i64,
    pub status_5xx: i64,
}

/// Apdex (Application Performance Index) score and component counts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApdexScore {
    pub score: f64,
    pub satisfied: i64,
    pub tolerating: i64,
    pub frustrated: i64,
}

impl ApdexScore {
    pub fn from_counts(satisfied: i64, tolerating: i64, frustrated: i64) -> Self {
        let total = satisfied + tolerating + frustrated;
        let score = if total > 0 {
            let raw = (satisfied as f64 + tolerating as f64 / 2.0) / total as f64;
            (raw * 10_000.0).round() / 10_000.0
        } else {
            1.0
        };
        Self {
            score,
            satisfied,
            tolerating,
            frustrated,
        }
    }
}

/// HTTP status code class for a single request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusClass {
    Status1xx,
    Status2xx,
    Status3xx,
    Status4xx,
    Status5xx,
}

impl StatusClass {
    pub fn from_code(status_code: u16) -> Self {
        match status_code {
            100..=199 => Self::Status1xx,
            200..=299 => Self::Status2xx,
            300..=399 => Self::Status3xx,
            400..=499 => Self::Status4xx,
            _ => Self::Status5xx,
        }
    }
}
