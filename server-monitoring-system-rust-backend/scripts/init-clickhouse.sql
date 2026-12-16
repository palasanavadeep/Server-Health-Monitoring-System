-- Analytics OLAP Schema (ClickHouse 24+)
-- Replaces MongoDB apihits + PostgreSQL endpoint_metrics / processed_metric_events.
-- Uses DDSketch (quantileDD(0.01)) for bounded-error percentiles across all latency scales
-- and raw_hits for exact per-tenant dynamic Apdex threshold calculation.

CREATE DATABASE IF NOT EXISTS server_monitoring;

-- ── 1. Raw Hit Event Log ─────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS server_monitoring.raw_hits
(
    event_id     String,
    client_id    LowCardinality(String),
    api_key_id   String,
    service_name LowCardinality(String),
    endpoint     String,
    method       LowCardinality(String),
    status_code  UInt16,
    latency_ms   Float64,
    ip           String,
    user_agent   String,
    timestamp    DateTime64(3, 'UTC')
)
ENGINE = MergeTree()
PARTITION BY toYYYYMM(timestamp)
ORDER BY (client_id, service_name, endpoint, method, toStartOfHour(timestamp), timestamp, event_id)
TTL toDateTime(timestamp) + INTERVAL 90 DAY
SETTINGS index_granularity = 8192;

-- ── 2. Hourly Aggregated Metrics (AggregatingMergeTree) ──────────────────────

CREATE TABLE IF NOT EXISTS server_monitoring.endpoint_metrics_hourly
(
    client_id    LowCardinality(String),
    service_name LowCardinality(String),
    endpoint     String,
    method       LowCardinality(String),
    time_bucket  DateTime('UTC'),

    total_hits   SimpleAggregateFunction(sum, UInt64),
    error_hits   SimpleAggregateFunction(sum, UInt64),
    sum_latency  SimpleAggregateFunction(sum, Float64),
    min_latency  SimpleAggregateFunction(min, Float64),
    max_latency  SimpleAggregateFunction(max, Float64),

    status_1xx   SimpleAggregateFunction(sum, UInt64),
    status_2xx   SimpleAggregateFunction(sum, UInt64),
    status_3xx   SimpleAggregateFunction(sum, UInt64),
    status_4xx   SimpleAggregateFunction(sum, UInt64),
    status_5xx   SimpleAggregateFunction(sum, UInt64),

    latency_dd   AggregateFunction(quantileDD(0.01), Float64)
)
ENGINE = AggregatingMergeTree()
PARTITION BY toYYYYMM(time_bucket)
ORDER BY (client_id, service_name, endpoint, method, time_bucket)
TTL time_bucket + INTERVAL 365 DAY
SETTINGS index_granularity = 8192;

-- ── 3. Real-time Materialized View (raw_hits -> endpoint_metrics_hourly) ─────

CREATE MATERIALIZED VIEW IF NOT EXISTS server_monitoring.mv_raw_hits_to_hourly
TO server_monitoring.endpoint_metrics_hourly
AS
SELECT
    client_id,
    service_name,
    endpoint,
    method,
    toStartOfHour(timestamp) AS time_bucket,

    count()                                              AS total_hits,
    countIf(status_code >= 400)                          AS error_hits,
    sum(latency_ms)                                      AS sum_latency,
    min(latency_ms)                                      AS min_latency,
    max(latency_ms)                                      AS max_latency,

    countIf(status_code >= 100 AND status_code < 200)    AS status_1xx,
    countIf(status_code >= 200 AND status_code < 300)    AS status_2xx,
    countIf(status_code >= 300 AND status_code < 400)    AS status_3xx,
    countIf(status_code >= 400 AND status_code < 500)    AS status_4xx,
    countIf(status_code >= 500)                          AS status_5xx,

    quantileDDState(0.01)(latency_ms)                    AS latency_dd
FROM server_monitoring.raw_hits
GROUP BY
    client_id,
    service_name,
    endpoint,
    method,
    time_bucket;
