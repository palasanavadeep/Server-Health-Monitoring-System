use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, Timelike, Utc};
use clickhouse::{Client, Row};
use serde::Deserialize;

use application::ports::analytics::AnalyticsQueryReader;
use domain::metrics::{
    ApdexScore, ApiMetricsEntry, EndpointMetrics, EndpointStat, LatencyPercentiles, OverallStats,
    ServiceEndpointStat, ServiceSummary, StatusDistribution, TimeSeriesEntry,
};
use domain::tenant_config::TenantConfig;
use domain::DomainError;

const MAX_QUERY_LIMIT: i64 = 1_000;

pub struct ClickHouseAnalyticsReader {
    client: Client,
}

impl ClickHouseAnalyticsReader {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

fn truncate_to_hour(dt: DateTime<Utc>) -> DateTime<Utc> {
    dt.with_minute(0)
        .and_then(|d| d.with_second(0))
        .and_then(|d| d.with_nanosecond(0))
        .unwrap_or(dt)
}

fn sanitize_f64(v: f64) -> f64 {
    if v.is_finite() {
        (v * 100.0).round() / 100.0
    } else {
        0.0
    }
}

fn quantiles_to_percentiles(q: &[f64]) -> LatencyPercentiles {
    LatencyPercentiles {
        p50: q.first().copied().map(sanitize_f64).unwrap_or(0.0),
        p75: q.get(1).copied().map(sanitize_f64).unwrap_or(0.0),
        p90: q.get(2).copied().map(sanitize_f64).unwrap_or(0.0),
        p95: q.get(3).copied().map(sanitize_f64).unwrap_or(0.0),
        p99: q.get(4).copied().map(sanitize_f64).unwrap_or(0.0),
    }
}

#[derive(Debug, Row, Deserialize)]
struct OverallStatsRow {
    total_hits: u64,
    error_hits: u64,
    avg_latency: f64,
    unique_services: u64,
    unique_endpoints: u64,
}

#[derive(Debug, Row, Deserialize)]
struct EndpointStatRow {
    service_name: String,
    endpoint: String,
    method: String,
    total_hits: u64,
    avg_latency: f64,
    error_hits: u64,
}

#[derive(Debug, Row, Deserialize)]
struct TimeSeriesRow {
    service_name: String,
    endpoint: String,
    method: String,
    total_hits: u64,
    error_hits: u64,
    avg_latency: f64,
    min_latency: f64,
    max_latency: f64,
    time_bucket_ms: i64,
}

#[derive(Debug, Row, Deserialize)]
struct EndpointRollupRow {
    service_name: String,
    endpoint: String,
    method: String,
    total_hits: u64,
    error_hits: u64,
    avg_latency: f64,
    min_latency: f64,
    max_latency: f64,
    active_buckets: u64,
    status_1xx: u64,
    status_2xx: u64,
    status_3xx: u64,
    status_4xx: u64,
    status_5xx: u64,
    quantiles: Vec<f64>,
}

#[derive(Debug, Row, Deserialize)]
struct SingleEndpointRollupRow {
    total_hits: u64,
    status_1xx: u64,
    status_2xx: u64,
    status_3xx: u64,
    status_4xx: u64,
    status_5xx: u64,
    quantiles: Vec<f64>,
}

#[derive(Debug, Row, Deserialize)]
struct ApdexCountsRow {
    satisfied: u64,
    tolerating: u64,
    frustrated: u64,
}

#[derive(Debug, Row, Deserialize)]
struct KeyedApdexRow {
    key_a: String,
    key_b: String,
    key_c: String,
    satisfied: u64,
    tolerating: u64,
    frustrated: u64,
}

#[derive(Debug, Row, Deserialize)]
struct ServiceApdexRow {
    service_name: String,
    satisfied: u64,
    tolerating: u64,
    frustrated: u64,
}

#[derive(Debug, Row, Deserialize)]
struct ServiceSummaryRow {
    service_name: String,
    total_hits: u64,
    error_hits: u64,
    avg_latency: f64,
    min_latency: f64,
    max_latency: f64,
    endpoint_count: u64,
    status_1xx: u64,
    status_2xx: u64,
    status_3xx: u64,
    status_4xx: u64,
    status_5xx: u64,
    quantiles: Vec<f64>,
}

#[derive(Debug, Row, Deserialize)]
struct ServiceEndpointRow {
    endpoint: String,
    method: String,
    total_hits: u64,
    error_hits: u64,
    avg_latency: f64,
    quantiles: Vec<f64>,
}

#[derive(Debug, Row, Deserialize)]
struct CountRow {
    cnt: u64,
}

#[async_trait]
impl AnalyticsQueryReader for ClickHouseAnalyticsReader {
    async fn get_overall_stats(
        &self,
        client_id: Option<&str>,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<OverallStats, DomainError> {
        let start_s = truncate_to_hour(start_time).timestamp();
        let end_s = end_time.timestamp();

        let row = if let Some(cid) = client_id {
            self.client
                .query(
                    r#"
                    SELECT
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        unique_services,
                        unique_endpoints
                    FROM (
                        SELECT
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            uniqExact(service_name) AS unique_services,
                            uniqExact((endpoint, method)) AS unique_endpoints
                        FROM endpoint_metrics_hourly
                        WHERE client_id = ?
                          AND time_bucket >= fromUnixTimestamp(?)
                          AND time_bucket <= fromUnixTimestamp(?)
                    )
                    "#,
                )
                .bind(cid)
                .bind(start_s)
                .bind(end_s)
                .fetch_optional::<OverallStatsRow>()
                .await
        } else {
            self.client
                .query(
                    r#"
                    SELECT
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        unique_services,
                        unique_endpoints
                    FROM (
                        SELECT
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            uniqExact(service_name) AS unique_services,
                            uniqExact((endpoint, method)) AS unique_endpoints
                        FROM endpoint_metrics_hourly
                        WHERE time_bucket >= fromUnixTimestamp(?)
                          AND time_bucket <= fromUnixTimestamp(?)
                    )
                    "#,
                )
                .bind(start_s)
                .bind(end_s)
                .fetch_optional::<OverallStatsRow>()
                .await
        }
        .map_err(|e| DomainError::storage(e.to_string()))?;

        Ok(match row {
            Some(r) => OverallStats {
                total_hits: r.total_hits as i64,
                error_hits: r.error_hits as i64,
                avg_latency: sanitize_f64(r.avg_latency),
                unique_services: r.unique_services as i64,
                unique_endpoints: r.unique_endpoints as i64,
            },
            None => OverallStats::default(),
        })
    }

    async fn get_top_endpoints(
        &self,
        client_id: Option<&str>,
        limit: i64,
        start_time: Option<DateTime<Utc>>,
        end_time: Option<DateTime<Utc>>,
    ) -> Result<Vec<EndpointStat>, DomainError> {
        let limit = limit.clamp(1, MAX_QUERY_LIMIT);
        let start_s = start_time.map(|t| truncate_to_hour(t).timestamp());
        let end_s = end_time.map(|t| t.timestamp());

        let mut where_clause = String::from("WHERE 1 = 1");
        if client_id.is_some() {
            where_clause.push_str(" AND client_id = ?");
        }
        if start_s.is_some() {
            where_clause.push_str(" AND time_bucket >= fromUnixTimestamp(?)");
        }
        if end_s.is_some() {
            where_clause.push_str(" AND time_bucket <= fromUnixTimestamp(?)");
        }

        let sql = format!(
            r#"
            SELECT
                service_name,
                endpoint,
                method,
                total_hits,
                if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                error_hits
            FROM (
                SELECT
                    service_name,
                    endpoint,
                    method,
                    sum(total_hits) AS total_hits,
                    sum(sum_latency) AS sum_latency,
                    sum(error_hits) AS error_hits
                FROM endpoint_metrics_hourly
                {where_clause}
                GROUP BY service_name, endpoint, method
            )
            ORDER BY total_hits DESC
            LIMIT ?
            "#
        );

        let mut q = self.client.query(&sql);
        if let Some(cid) = client_id {
            q = q.bind(cid);
        }
        if let Some(s) = start_s {
            q = q.bind(s);
        }
        if let Some(e) = end_s {
            q = q.bind(e);
        }
        q = q.bind(limit);

        let rows = q
            .fetch_all::<EndpointStatRow>()
            .await
            .map_err(|e| DomainError::storage(e.to_string()))?;

        Ok(rows
            .into_iter()
            .map(|r| EndpointStat {
                service_name: r.service_name,
                endpoint: r.endpoint,
                method: r.method,
                total_hits: r.total_hits as i64,
                avg_latency: sanitize_f64(r.avg_latency),
                error_hits: r.error_hits as i64,
            })
            .collect())
    }

    async fn get_time_series(
        &self,
        client_id: Option<&str>,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<TimeSeriesEntry>, DomainError> {
        let limit = limit.clamp(1, MAX_QUERY_LIMIT);
        let start_s = truncate_to_hour(start_time).timestamp();
        let end_s = end_time.timestamp();

        let rows = if let Some(cid) = client_id {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name,
                        endpoint,
                        method,
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        min_latency,
                        max_latency,
                        time_bucket_ms
                    FROM (
                        SELECT
                            service_name,
                            endpoint,
                            method,
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            min(min_latency) AS min_latency,
                            max(max_latency) AS max_latency,
                            toInt64(toUnixTimestamp(time_bucket)) * 1000 AS time_bucket_ms
                        FROM endpoint_metrics_hourly
                        WHERE client_id = ?
                          AND time_bucket >= fromUnixTimestamp(?)
                          AND time_bucket <= fromUnixTimestamp(?)
                        GROUP BY service_name, endpoint, method, time_bucket
                    )
                    ORDER BY time_bucket_ms DESC
                    LIMIT ?
                    "#,
                )
                .bind(cid)
                .bind(start_s)
                .bind(end_s)
                .bind(limit)
                .fetch_all::<TimeSeriesRow>()
                .await
        } else {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name,
                        endpoint,
                        method,
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        min_latency,
                        max_latency,
                        time_bucket_ms
                    FROM (
                        SELECT
                            service_name,
                            endpoint,
                            method,
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            min(min_latency) AS min_latency,
                            max(max_latency) AS max_latency,
                            toInt64(toUnixTimestamp(time_bucket)) * 1000 AS time_bucket_ms
                        FROM endpoint_metrics_hourly
                        WHERE time_bucket >= fromUnixTimestamp(?)
                          AND time_bucket <= fromUnixTimestamp(?)
                        GROUP BY service_name, endpoint, method, time_bucket
                    )
                    ORDER BY time_bucket_ms DESC
                    LIMIT ?
                    "#,
                )
                .bind(start_s)
                .bind(end_s)
                .bind(limit)
                .fetch_all::<TimeSeriesRow>()
                .await
        }
        .map_err(|e| DomainError::storage(e.to_string()))?;

        Ok(rows
            .into_iter()
            .map(|r| TimeSeriesEntry {
                service_name: r.service_name,
                endpoint: r.endpoint,
                method: r.method,
                total_hits: r.total_hits as i64,
                error_hits: r.error_hits as i64,
                avg_latency: sanitize_f64(r.avg_latency),
                min_latency: sanitize_f64(r.min_latency),
                max_latency: sanitize_f64(r.max_latency),
                time_bucket: DateTime::from_timestamp_millis(r.time_bucket_ms)
                    .unwrap_or_else(Utc::now),
            })
            .collect())
    }

    async fn get_endpoint_metrics_page(
        &self,
        client_id: &str,
        tenant_config: &TenantConfig,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<ApiMetricsEntry>, i64), DomainError> {
        let t = tenant_config.apdex_threshold_ms;
        let t4 = t * 4.0;

        let count_fut = async {
            let row = self
                .client
                .query(
                    "SELECT uniqExact((service_name, endpoint, method)) AS cnt FROM endpoint_metrics_hourly WHERE client_id = ?",
                )
                .bind(client_id)
                .fetch_one::<CountRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))?;
            Ok::<i64, DomainError>(row.cnt as i64)
        };

        let page_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name,
                        endpoint,
                        method,
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        min_latency,
                        max_latency,
                        active_buckets,
                        status_1xx,
                        status_2xx,
                        status_3xx,
                        status_4xx,
                        status_5xx,
                        quantiles
                    FROM (
                        SELECT
                            service_name,
                            endpoint,
                            method,
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            min(min_latency) AS min_latency,
                            max(max_latency) AS max_latency,
                            uniqExact(time_bucket) AS active_buckets,
                            sum(status_1xx) AS status_1xx,
                            sum(status_2xx) AS status_2xx,
                            sum(status_3xx) AS status_3xx,
                            sum(status_4xx) AS status_4xx,
                            sum(status_5xx) AS status_5xx,
                            [
                                quantileDDMerge(0.01, 0.50)(latency_dd),
                                quantileDDMerge(0.01, 0.75)(latency_dd),
                                quantileDDMerge(0.01, 0.90)(latency_dd),
                                quantileDDMerge(0.01, 0.95)(latency_dd),
                                quantileDDMerge(0.01, 0.99)(latency_dd)
                            ] AS quantiles
                        FROM endpoint_metrics_hourly
                        WHERE client_id = ?
                        GROUP BY service_name, endpoint, method
                    )
                    ORDER BY total_hits DESC, service_name, endpoint
                    LIMIT ? OFFSET ?
                    "#,
                )
                .bind(client_id)
                .bind(limit)
                .bind(offset)
                .fetch_all::<EndpointRollupRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let apdex_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name AS key_a,
                        endpoint     AS key_b,
                        method       AS key_c,
                        countIf(latency_ms <= ?) AS satisfied,
                        countIf(latency_ms > ? AND latency_ms <= ?) AS tolerating,
                        countIf(latency_ms > ?) AS frustrated
                    FROM raw_hits
                    WHERE client_id = ?
                    GROUP BY service_name, endpoint, method
                    "#,
                )
                .bind(t)
                .bind(t)
                .bind(t4)
                .bind(t4)
                .bind(client_id)
                .fetch_all::<KeyedApdexRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let (total, rows, apdex_rows) = tokio::try_join!(count_fut, page_fut, apdex_fut)?;

        let apdex_map: HashMap<(String, String, String), ApdexScore> = apdex_rows
            .into_iter()
            .map(|r| {
                (
                    (r.key_a, r.key_b, r.key_c),
                    ApdexScore::from_counts(
                        r.satisfied as i64,
                        r.tolerating as i64,
                        r.frustrated as i64,
                    ),
                )
            })
            .collect();

        let items = rows
            .into_iter()
            .map(|r| {
                let window_minutes = (r.active_buckets.max(1) as f64) * 60.0;
                let throughput_rpm = (r.total_hits as f64 / window_minutes * 100.0).round() / 100.0;
                let apdex = apdex_map
                    .get(&(r.service_name.clone(), r.endpoint.clone(), r.method.clone()))
                    .cloned()
                    .unwrap_or_else(|| ApdexScore::from_counts(0, 0, 0));

                ApiMetricsEntry {
                    service_name: r.service_name,
                    endpoint: r.endpoint,
                    method: r.method,
                    total_hits: r.total_hits as i64,
                    error_hits: r.error_hits as i64,
                    avg_latency: sanitize_f64(r.avg_latency),
                    min_latency: sanitize_f64(r.min_latency),
                    max_latency: sanitize_f64(r.max_latency),
                    metrics: EndpointMetrics {
                        percentiles: quantiles_to_percentiles(&r.quantiles),
                        status_distribution: StatusDistribution {
                            status_1xx: r.status_1xx as i64,
                            status_2xx: r.status_2xx as i64,
                            status_3xx: r.status_3xx as i64,
                            status_4xx: r.status_4xx as i64,
                            status_5xx: r.status_5xx as i64,
                        },
                        apdex,
                        throughput_rpm,
                    },
                }
            })
            .collect();

        Ok((items, total))
    }

    async fn get_endpoint_metrics(
        &self,
        client_id: &str,
        service_name: &str,
        endpoint: &str,
        method: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<EndpointMetrics, DomainError> {
        let start_s = truncate_to_hour(start_time).timestamp();
        let end_s = end_time.timestamp();
        let start_ms = start_time.timestamp_millis();
        let end_ms = end_time.timestamp_millis();
        let t = tenant_config.apdex_threshold_ms;
        let t4 = t * 4.0;

        let rollup_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        sum(total_hits) AS total_hits,
                        sum(status_1xx) AS status_1xx,
                        sum(status_2xx) AS status_2xx,
                        sum(status_3xx) AS status_3xx,
                        sum(status_4xx) AS status_4xx,
                        sum(status_5xx) AS status_5xx,
                        [
                                quantileDDMerge(0.01, 0.50)(latency_dd),
                                quantileDDMerge(0.01, 0.75)(latency_dd),
                                quantileDDMerge(0.01, 0.90)(latency_dd),
                                quantileDDMerge(0.01, 0.95)(latency_dd),
                                quantileDDMerge(0.01, 0.99)(latency_dd)
                            ] AS quantiles
                    FROM endpoint_metrics_hourly
                    WHERE client_id = ?
                      AND service_name = ?
                      AND endpoint = ?
                      AND method = ?
                      AND time_bucket >= fromUnixTimestamp(?)
                      AND time_bucket <= fromUnixTimestamp(?)
                    "#,
                )
                .bind(client_id)
                .bind(service_name)
                .bind(endpoint)
                .bind(method)
                .bind(start_s)
                .bind(end_s)
                .fetch_optional::<SingleEndpointRollupRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let apdex_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        countIf(latency_ms <= ?) AS satisfied,
                        countIf(latency_ms > ? AND latency_ms <= ?) AS tolerating,
                        countIf(latency_ms > ?) AS frustrated
                    FROM raw_hits
                    WHERE client_id = ?
                      AND service_name = ?
                      AND endpoint = ?
                      AND method = ?
                      AND timestamp >= fromUnixTimestamp64Milli(?)
                      AND timestamp <= fromUnixTimestamp64Milli(?)
                    "#,
                )
                .bind(t)
                .bind(t)
                .bind(t4)
                .bind(t4)
                .bind(client_id)
                .bind(service_name)
                .bind(endpoint)
                .bind(method)
                .bind(start_ms)
                .bind(end_ms)
                .fetch_optional::<ApdexCountsRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let (maybe_rollup, maybe_apdex) = tokio::try_join!(rollup_fut, apdex_fut)?;

        let Some(r) = maybe_rollup else {
            return Ok(EndpointMetrics::default());
        };
        if r.total_hits == 0 {
            return Ok(EndpointMetrics::default());
        }

        let window_minutes = ((end_time - start_time).num_seconds() as f64 / 60.0).max(1.0);
        let apdex = match maybe_apdex {
            Some(a) => ApdexScore::from_counts(
                a.satisfied as i64,
                a.tolerating as i64,
                a.frustrated as i64,
            ),
            None => ApdexScore::from_counts(0, 0, 0),
        };

        Ok(EndpointMetrics {
            percentiles: quantiles_to_percentiles(&r.quantiles),
            status_distribution: StatusDistribution {
                status_1xx: r.status_1xx as i64,
                status_2xx: r.status_2xx as i64,
                status_3xx: r.status_3xx as i64,
                status_4xx: r.status_4xx as i64,
                status_5xx: r.status_5xx as i64,
            },
            apdex,
            throughput_rpm: (r.total_hits as f64 / window_minutes * 100.0).round() / 100.0,
        })
    }

    async fn get_all_services_summary(
        &self,
        client_id: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Vec<ServiceSummary>, DomainError> {
        let start_s = truncate_to_hour(start_time).timestamp();
        let end_s = end_time.timestamp();
        let start_ms = start_time.timestamp_millis();
        let end_ms = end_time.timestamp_millis();
        let t = tenant_config.apdex_threshold_ms;
        let t4 = t * 4.0;

        let summary_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name,
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        min_latency,
                        max_latency,
                        endpoint_count,
                        status_1xx,
                        status_2xx,
                        status_3xx,
                        status_4xx,
                        status_5xx,
                        quantiles
                    FROM (
                        SELECT
                            service_name,
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            min(min_latency) AS min_latency,
                            max(max_latency) AS max_latency,
                            uniqExact((endpoint, method)) AS endpoint_count,
                            sum(status_1xx) AS status_1xx,
                            sum(status_2xx) AS status_2xx,
                            sum(status_3xx) AS status_3xx,
                            sum(status_4xx) AS status_4xx,
                            sum(status_5xx) AS status_5xx,
                            [
                                quantileDDMerge(0.01, 0.50)(latency_dd),
                                quantileDDMerge(0.01, 0.75)(latency_dd),
                                quantileDDMerge(0.01, 0.90)(latency_dd),
                                quantileDDMerge(0.01, 0.95)(latency_dd),
                                quantileDDMerge(0.01, 0.99)(latency_dd)
                            ] AS quantiles
                        FROM endpoint_metrics_hourly
                        WHERE client_id = ?
                          AND time_bucket >= fromUnixTimestamp(?)
                          AND time_bucket <= fromUnixTimestamp(?)
                        GROUP BY service_name
                    )
                    ORDER BY total_hits DESC
                    "#,
                )
                .bind(client_id)
                .bind(start_s)
                .bind(end_s)
                .fetch_all::<ServiceSummaryRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let apdex_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name,
                        countIf(latency_ms <= ?) AS satisfied,
                        countIf(latency_ms > ? AND latency_ms <= ?) AS tolerating,
                        countIf(latency_ms > ?) AS frustrated
                    FROM raw_hits
                    WHERE client_id = ?
                      AND timestamp >= fromUnixTimestamp64Milli(?)
                      AND timestamp <= fromUnixTimestamp64Milli(?)
                    GROUP BY service_name
                    "#,
                )
                .bind(t)
                .bind(t)
                .bind(t4)
                .bind(t4)
                .bind(client_id)
                .bind(start_ms)
                .bind(end_ms)
                .fetch_all::<ServiceApdexRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let (rows, apdex_rows) = tokio::try_join!(summary_fut, apdex_fut)?;

        let apdex_map: HashMap<String, ApdexScore> = apdex_rows
            .into_iter()
            .map(|r| {
                (
                    r.service_name,
                    ApdexScore::from_counts(
                        r.satisfied as i64,
                        r.tolerating as i64,
                        r.frustrated as i64,
                    ),
                )
            })
            .collect();

        Ok(rows
            .into_iter()
            .map(|r| ServiceSummary {
                apdex: apdex_map
                    .get(&r.service_name)
                    .cloned()
                    .unwrap_or_else(|| ApdexScore::from_counts(0, 0, 0)),
                service_name: r.service_name,
                total_hits: r.total_hits as i64,
                error_hits: r.error_hits as i64,
                avg_latency: sanitize_f64(r.avg_latency),
                min_latency: sanitize_f64(r.min_latency),
                max_latency: sanitize_f64(r.max_latency),
                endpoint_count: r.endpoint_count as i64,
                percentiles: quantiles_to_percentiles(&r.quantiles),
                status_distribution: StatusDistribution {
                    status_1xx: r.status_1xx as i64,
                    status_2xx: r.status_2xx as i64,
                    status_3xx: r.status_3xx as i64,
                    status_4xx: r.status_4xx as i64,
                    status_5xx: r.status_5xx as i64,
                },
            })
            .collect())
    }

    async fn get_service_summary(
        &self,
        client_id: &str,
        service_name: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Option<ServiceSummary>, DomainError> {
        let start_s = truncate_to_hour(start_time).timestamp();
        let end_s = end_time.timestamp();
        let start_ms = start_time.timestamp_millis();
        let end_ms = end_time.timestamp_millis();
        let t = tenant_config.apdex_threshold_ms;
        let t4 = t * 4.0;

        let summary_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name,
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        min_latency,
                        max_latency,
                        endpoint_count,
                        status_1xx,
                        status_2xx,
                        status_3xx,
                        status_4xx,
                        status_5xx,
                        quantiles
                    FROM (
                        SELECT
                            service_name,
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            min(min_latency) AS min_latency,
                            max(max_latency) AS max_latency,
                            uniqExact((endpoint, method)) AS endpoint_count,
                            sum(status_1xx) AS status_1xx,
                            sum(status_2xx) AS status_2xx,
                            sum(status_3xx) AS status_3xx,
                            sum(status_4xx) AS status_4xx,
                            sum(status_5xx) AS status_5xx,
                            [
                                quantileDDMerge(0.01, 0.50)(latency_dd),
                                quantileDDMerge(0.01, 0.75)(latency_dd),
                                quantileDDMerge(0.01, 0.90)(latency_dd),
                                quantileDDMerge(0.01, 0.95)(latency_dd),
                                quantileDDMerge(0.01, 0.99)(latency_dd)
                            ] AS quantiles
                        FROM endpoint_metrics_hourly
                        WHERE client_id = ?
                          AND service_name = ?
                          AND time_bucket >= fromUnixTimestamp(?)
                          AND time_bucket <= fromUnixTimestamp(?)
                        GROUP BY service_name
                    )
                    "#,
                )
                .bind(client_id)
                .bind(service_name)
                .bind(start_s)
                .bind(end_s)
                .fetch_optional::<ServiceSummaryRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let apdex_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        countIf(latency_ms <= ?) AS satisfied,
                        countIf(latency_ms > ? AND latency_ms <= ?) AS tolerating,
                        countIf(latency_ms > ?) AS frustrated
                    FROM raw_hits
                    WHERE client_id = ?
                      AND service_name = ?
                      AND timestamp >= fromUnixTimestamp64Milli(?)
                      AND timestamp <= fromUnixTimestamp64Milli(?)
                    "#,
                )
                .bind(t)
                .bind(t)
                .bind(t4)
                .bind(t4)
                .bind(client_id)
                .bind(service_name)
                .bind(start_ms)
                .bind(end_ms)
                .fetch_optional::<ApdexCountsRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let (maybe_row, maybe_apdex) = tokio::try_join!(summary_fut, apdex_fut)?;

        Ok(maybe_row.map(|r| {
            let apdex = maybe_apdex
                .map(|a| {
                    ApdexScore::from_counts(
                        a.satisfied as i64,
                        a.tolerating as i64,
                        a.frustrated as i64,
                    )
                })
                .unwrap_or_else(|| ApdexScore::from_counts(0, 0, 0));

            ServiceSummary {
                service_name: r.service_name,
                total_hits: r.total_hits as i64,
                error_hits: r.error_hits as i64,
                avg_latency: sanitize_f64(r.avg_latency),
                min_latency: sanitize_f64(r.min_latency),
                max_latency: sanitize_f64(r.max_latency),
                endpoint_count: r.endpoint_count as i64,
                percentiles: quantiles_to_percentiles(&r.quantiles),
                apdex,
                status_distribution: StatusDistribution {
                    status_1xx: r.status_1xx as i64,
                    status_2xx: r.status_2xx as i64,
                    status_3xx: r.status_3xx as i64,
                    status_4xx: r.status_4xx as i64,
                    status_5xx: r.status_5xx as i64,
                },
            }
        }))
    }

    async fn get_service_endpoints(
        &self,
        client_id: &str,
        service_name: &str,
        tenant_config: &TenantConfig,
        start_time: DateTime<Utc>,
        end_time: DateTime<Utc>,
    ) -> Result<Vec<ServiceEndpointStat>, DomainError> {
        let start_s = truncate_to_hour(start_time).timestamp();
        let end_s = end_time.timestamp();
        let start_ms = start_time.timestamp_millis();
        let end_ms = end_time.timestamp_millis();
        let t = tenant_config.apdex_threshold_ms;
        let t4 = t * 4.0;

        let endpoints_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        endpoint,
                        method,
                        total_hits,
                        error_hits,
                        if(total_hits > 0, sum_latency / total_hits, 0.0) AS avg_latency,
                        quantiles
                    FROM (
                        SELECT
                            endpoint,
                            method,
                            sum(total_hits) AS total_hits,
                            sum(error_hits) AS error_hits,
                            sum(sum_latency) AS sum_latency,
                            [
                                quantileDDMerge(0.01, 0.50)(latency_dd),
                                quantileDDMerge(0.01, 0.75)(latency_dd),
                                quantileDDMerge(0.01, 0.90)(latency_dd),
                                quantileDDMerge(0.01, 0.95)(latency_dd),
                                quantileDDMerge(0.01, 0.99)(latency_dd)
                            ] AS quantiles
                        FROM endpoint_metrics_hourly
                        WHERE client_id = ?
                          AND service_name = ?
                          AND time_bucket >= fromUnixTimestamp(?)
                          AND time_bucket <= fromUnixTimestamp(?)
                        GROUP BY endpoint, method
                    )
                    ORDER BY total_hits DESC
                    "#,
                )
                .bind(client_id)
                .bind(service_name)
                .bind(start_s)
                .bind(end_s)
                .fetch_all::<ServiceEndpointRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let apdex_fut = async {
            self.client
                .query(
                    r#"
                    SELECT
                        service_name AS key_a,
                        endpoint     AS key_b,
                        method       AS key_c,
                        countIf(latency_ms <= ?) AS satisfied,
                        countIf(latency_ms > ? AND latency_ms <= ?) AS tolerating,
                        countIf(latency_ms > ?) AS frustrated
                    FROM raw_hits
                    WHERE client_id = ?
                      AND service_name = ?
                      AND timestamp >= fromUnixTimestamp64Milli(?)
                      AND timestamp <= fromUnixTimestamp64Milli(?)
                    GROUP BY service_name, endpoint, method
                    "#,
                )
                .bind(t)
                .bind(t)
                .bind(t4)
                .bind(t4)
                .bind(client_id)
                .bind(service_name)
                .bind(start_ms)
                .bind(end_ms)
                .fetch_all::<KeyedApdexRow>()
                .await
                .map_err(|e| DomainError::storage(e.to_string()))
        };

        let (rows, apdex_rows) = tokio::try_join!(endpoints_fut, apdex_fut)?;

        let apdex_map: HashMap<(String, String), f64> = apdex_rows
            .into_iter()
            .map(|r| {
                let score = ApdexScore::from_counts(
                    r.satisfied as i64,
                    r.tolerating as i64,
                    r.frustrated as i64,
                )
                .score;
                ((r.key_b, r.key_c), score)
            })
            .collect();

        Ok(rows
            .into_iter()
            .map(|r| {
                let total_hits = r.total_hits as i64;
                let error_hits = r.error_hits as i64;
                let error_rate = if total_hits > 0 {
                    ((error_hits as f64 / total_hits as f64) * 10_000.0).round() / 100.0
                } else {
                    0.0
                };
                let p99 = quantiles_to_percentiles(&r.quantiles).p99;
                let apdex_score = apdex_map
                    .get(&(r.endpoint.clone(), r.method.clone()))
                    .copied()
                    .unwrap_or(1.0);

                ServiceEndpointStat {
                    endpoint: r.endpoint,
                    method: r.method,
                    total_hits,
                    error_hits,
                    avg_latency: sanitize_f64(r.avg_latency),
                    p99_latency: p99,
                    apdex_score,
                    error_rate,
                }
            })
            .collect())
    }
}
