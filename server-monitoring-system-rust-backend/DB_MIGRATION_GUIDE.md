# Database Setup & Migration Guide (v2.0)

> **Control Plane (OLTP):** PostgreSQL 15+ (`scripts/init-postgres.sql`)
> **Analytics Engine (OLAP):** ClickHouse 24+ (`scripts/init-clickhouse.sql`)

---

## 1. Fresh Installation

### PostgreSQL (Control Plane)
Creates `clients`, `users`, `api_keys`, and `client_metric_config`:

```bash
docker exec -i server-monitoring-postgres \
  psql -U postgres -d server_monitoring \
  < scripts/init-postgres.sql
```

### ClickHouse (Analytics)
Creates `raw_hits` (`MergeTree`, 90-day TTL), `endpoint_metrics_hourly` (`AggregatingMergeTree` with `quantileDD(0.01)` DDSketch, 365-day TTL), and the automatic Materialized View `mv_raw_hits_to_hourly`:

```bash
docker exec -i server-monitoring-clickhouse \
  clickhouse-client --multiquery \
  < scripts/init-clickhouse.sql
```

---

## 2. Legacy v1/v2 Notes

- MongoDB (`users`, `clients`, `apikeys`, `apihits`) and RabbitMQ (`server_hits`, `server_hits.metrics`) are retired in v2.0.
- `histogram_profiles` and the 23 `latency_le_*` PostgreSQL columns are replaced by ClickHouse `quantileDD(0.01)` DDSketch states and dynamic per-tenant `apdex_threshold_ms` evaluation on `raw_hits`.
- Legacy PostgreSQL v1 -> v2 SQL scripts remain archived in `scripts/migrate-*.sql` for historical reference.
