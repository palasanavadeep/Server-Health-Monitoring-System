# Architecture — Server Monitoring System (Rust Backend v2.0)

> **Architecture:** Layered Modular Monolith & Event-Driven Workers (Clean Architecture, CQRS)
> **Infrastructure:** PostgreSQL (Control Plane OLTP) · Apache Kafka (Event Backbone) · ClickHouse (Analytics OLAP) · Redis (Distributed Quotas & Cache Invalidation)

---

## 1. System Overview

```text
SDK / Agent
    │ POST /api/hit  |  POST /api/hits  (X-API-Key)
    ▼
┌──────────────────────────────────────────────────────────────────────┐
│                         api-server (Actix-Web)                       │
│  • Validates API key (L1 moka + Redis Pub/Sub cross-node eviction)   │
│  • Enforces per-tenant daily quota (Redis atomic INCRBY / fallback)  │
│  • Publishes HitEvent -> Kafka topic `api.hits.raw` (key=client_id)  │
│  • Control Plane CRUD (PostgreSQL via sqlx)                          │
│  • Analytics Queries (ClickHouse: endpoint_metrics_hourly + raw_hits)│
└──────────────────────────────────────────────────────────────────────┘
                          │ Kafka topic: api.hits.raw
                          ▼
┌──────────────────────────────────────────────────────────────────────┐
│                   ingestor-worker (Rust Consumer Group)              │
│  • Polls micro-batches (default 2,000 events / 500 ms flush window)  │
│  • Deserializes & validates; routes poison payloads to DLQ topic     │
│  • Batch RowBinary INSERT -> ClickHouse `raw_hits`                   │
│  • Commits Kafka offsets ONLY after ClickHouse confirms write        │
└──────────────────────────────────────────────────────────────────────┘
                          │ ClickHouse Materialized View
                          ▼
┌──────────────────────────────────────────────────────────────────────┐
│             ClickHouse (`raw_hits` -> `endpoint_metrics_hourly`)     │
│  • `raw_hits` (MergeTree, 90d TTL): exact dynamic-T Apdex queries    │
│  • `endpoint_metrics_hourly` (AggregatingMergeTree, 365d TTL):       │
│    quantileDD(0.01) DDSketch percentiles + status/latency counters   │
└──────────────────────────────────────────────────────────────────────┘
```

---

## 2. Cargo Workspace Layout

```text
server-monitoring-system-rust-backend/
├── Cargo.toml                  ← Workspace root
├── crates/
│   ├── domain/                 ← Rich domain entities, typed IDs, principal & key policies (0 infra deps)
│   ├── resilience/             ← Monotonic CircuitBreaker & RetryStrategy primitives
│   ├── application/            ← Business services, repositories/messaging/cache contracts, DTOs, BatchIngestWorker
│   ├── observability/          ← Tracing & daily-rotating structured logging setup
│   ├── infra-postgres/         ← Control Plane OLTP persistence (sqlx)
│   ├── infra-clickhouse/       ← Analytics OLAP store (RowBinary batch writer + DDSketch reader)
│   ├── infra-kafka/            ← Messaging backend (rdkafka FutureProducer + StreamConsumer)
│   ├── infra-redis/            ← Distributed QuotaTracker + SHA-256 Redis Pub/Sub cache invalidation
│   └── transport-http/         ← Actix-Web handlers, CurrentPrincipal extractors, router, DomainError -> HTTP
└── bins/
    ├── api-server/             ← Composition root for HTTP + Query + Control Plane
    └── ingestor-worker/        ← Composition root for Kafka -> ClickHouse batch ingestion
```

### Dependency Rule (DIP)
`domain` <- `application` <- (`infra-*`, `transport-http`) <- `bins/*`.
Domain and application services never import `sqlx`, `clickhouse`, `rdkafka`, `redis`, or `actix-web`. Swapping any external database, broker, or HTTP framework requires implementing the contracts in `crates/application/src/{repositories,messaging,cache,security,health}/`.

---

## 3. Storage Responsibilities

| Store | Role | Data |
| :--- | :--- | :--- |
| **PostgreSQL** | Control Plane (OLTP) | `clients`, `users`, `api_keys`, `client_metric_config` |
| **ClickHouse** | Analytics Engine (OLAP) | `raw_hits` (`MergeTree`), `endpoint_metrics_hourly` (`AggregatingMergeTree`), `mv_raw_hits_to_hourly` |
| **Apache Kafka** | Event Backbone | `api.hits.raw` (partitioned by `client_id`), `api.hits.raw.dlq` |
| **Redis** | Ephemeral Distributed State | Daily ingest quota counters (`INCRBY` + TTL) & L1 cache invalidation Pub/Sub |

---

## 4. Analytics & Quantiles (ClickHouse DDSketch + Exact Apdex)

- **Percentiles (`p50`, `p75`, `p90`, `p95`, `p99`):** Computed in ClickHouse via `quantileDDState(0.01)(latency_ms)` in `endpoint_metrics_hourly` (`AggregatingMergeTree`) and merged at query time with `quantileDDMerge(0.01, q)(latency_dd)`. Provides <=1% relative error across all latency scales without fixed 23-column bucket schemas or `histogram_profiles`.
- **Apdex (`satisfied`, `tolerating`, `frustrated`):** Evaluated against `raw_hits` using the tenant's live `apdex_threshold_ms` (`T`), supporting retroactive changes to `T` with exact counts.
- **Retention:** Enforced automatically by ClickHouse table `TTL` rules (`90 DAY` on `raw_hits`, `365 DAY` on `endpoint_metrics_hourly`).
