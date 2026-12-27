# Project Guide: Server Monitoring System (Rust Workspace v2.0)

## Quick Start

```bash
# 1. Copy environment variables
cp .env.sample .env

# 2. Start infrastructure (PostgreSQL, ClickHouse, Kafka, Redis)
docker-compose up -d postgres clickhouse kafka redis

# 3. Run the API server
cargo run --bin api-server

# 4. Run the Kafka -> ClickHouse ingestor worker (separate terminal)
cargo run --bin ingestor-worker

# 5. Run all workspace unit & integration tests
cargo test --workspace

# 6. Build standalone production images independently
./scripts/build-api-server.ps1       # or ./scripts/build-api-server.sh
./scripts/build-ingestor-worker.ps1  # or ./scripts/build-ingestor-worker.sh

# 7. Run horizontally scaled stack (Nginx -> api-server replicas, Kafka -> ingestor-worker replicas)
docker-compose -f docker-compose.scale.yml up -d --build
```

---

## Workspace Structure at a Glance

| Crate / Binary | Layer | Purpose |
|---|---|---|
| `crates/domain` | Domain | Rich domain entities, typed IDs, `AuthPrincipal`, `IpAllowList`, `DomainError` |
| `crates/resilience` | Resilience | Monotonic `CircuitBreaker`, `RetryStrategy`, transient error detection |
| `crates/application` | Application | Business services, contracts (`repositories`, `messaging`, `cache`, `security`, `health`), DTOs, `BatchIngestWorker` |
| `crates/observability` | Observability | Structured tracing & daily-rotating log appenders |
| `crates/infra-postgres` | PostgreSQL Persistence | Control plane repositories (`sqlx`) |
| `crates/infra-clickhouse` | ClickHouse Analytics | `ClickHouseAnalyticsWriter` (RowBinary) & `ClickHouseAnalyticsReader` (DDSketch + Apdex) |
| `crates/infra-kafka` | Kafka Messaging | `KafkaEventPublisher` & `KafkaBatchConsumer` (`rdkafka`) |
| `crates/infra-redis` | Redis Cache & Quotas | Distributed `RedisQuotaTracker` & SHA-256 Pub/Sub L1 cache invalidation |
| `crates/transport-http` | HTTP API | Actix-Web handlers, `CurrentPrincipal` extractors, router, `DomainError -> HttpResponse` |
| `bins/api-server` | Server Binary | Wires HTTP + Kafka producer + PG Control Plane + ClickHouse reader + Redis |
| `bins/ingestor-worker` | Worker Binary | Wires Kafka batch consumer + ClickHouse RowBinary writer |

---

## How to Swap or Add Infrastructure Tech

1. **Keep business logic untouched:** Implement the relevant contract trait in `crates/application/src/{repositories,messaging,cache,security,health}/`.
2. **Add a new integration crate:** Create `crates/infra-<tech>/` implementing the required contract(s) (plus `HealthCheck`).
3. **Wire it in the binary:** Swap the `Arc<dyn Trait>` construction in `bins/api-server/src/main.rs` or `bins/ingestor-worker/src/main.rs`.
