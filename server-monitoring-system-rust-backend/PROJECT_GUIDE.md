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
```

---

## Workspace Structure at a Glance

| Crate / Binary | Layer | Purpose |
|---|---|---|
| `crates/domain` | Domain | Pure entities, value objects, `DomainError` (zero infra deps) |
| `crates/resilience` | Cross-cutting | `CircuitBreaker`, `RetryStrategy`, transient error detection |
| `crates/application` | Application | Use-cases, CQRS **Ports** (traits), DTOs, `BatchIngestWorker` |
| `crates/observability` | Observability | Structured tracing & log appenders |
| `crates/infra-postgres` | Adapter (OLTP) | Control plane repositories (`sqlx`) |
| `crates/infra-clickhouse` | Adapter (OLAP) | `ClickHouseAnalyticsWriter` (RowBinary) & `ClickHouseAnalyticsReader` (DDSketch + Apdex) |
| `crates/infra-kafka` | Adapter (Broker) | `KafkaEventPublisher` & `KafkaBatchConsumer` (`rdkafka`) |
| `crates/infra-redis` | Adapter (Cache) | Distributed `RedisQuotaTracker` & Pub/Sub L1 cache invalidation |
| `crates/transport-http` | Adapter (HTTP) | Actix-Web handlers, middleware, router, `DomainError -> HttpResponse` |
| `bins/api-server` | Composition Root | Wires HTTP + Kafka producer + PG Control Plane + ClickHouse reader + Redis |
| `bins/ingestor-worker` | Composition Root | Wires Kafka batch consumer + ClickHouse RowBinary writer |

---

## How to Swap or Add Infrastructure Tech

1. **Keep business logic untouched:** Define or reuse a port trait in `crates/application/src/ports/`.
2. **Add a new adapter crate:** Create `crates/infra-<tech>/` implementing the trait(s) (plus `HealthProbe`).
3. **Wire it in the binary composition root:** Swap the `Arc<dyn Trait>` construction in `bins/api-server/src/main.rs` or `bins/ingestor-worker/src/main.rs`.
