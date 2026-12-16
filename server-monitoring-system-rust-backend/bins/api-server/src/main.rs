use std::sync::Arc;

use actix_web::{web, App, HttpResponse, HttpServer};

use application::cache::in_memory::{
    InMemoryApiKeyCache, InMemoryQuotaTracker, InMemoryTenantConfigCache,
};
use application::config::ApiServerConfig;
use application::ports::analytics::AnalyticsQueryReader;
use application::ports::cache::{ApiKeyCachePort, QuotaTrackerPort, TenantConfigCachePort};
use application::ports::control_plane::{
    ApiKeyRepository, ClientRepository, TenantConfigRepository, UserRepository,
};
use application::ports::health::HealthProbe;
use application::ports::messaging::EventPublisher;
use application::services::analytics::AnalyticsService;
use application::services::auth::AuthService;
use application::services::client::ClientService;
use application::services::ingest::IngestService;
use application::services::resilient_publisher::ResilientEventPublisher;
use application::services::tenant_config::TenantConfigService;
use infra_clickhouse::{
    create_clickhouse_client, ClickHouseAnalyticsReader, ClickHouseHealthProbe,
};
use infra_kafka::{KafkaEventPublisher, KafkaHealthProbe};
use infra_postgres::{
    create_pg_pool, PostgresApiKeyRepository, PostgresClientRepository, PostgresHealthProbe,
    PostgresTenantConfigRepository, PostgresUserRepository,
};
use infra_redis::{
    RedisHandles, RedisHealthProbe, RedisQuotaTracker, RedisSyncedApiKeyCache,
    RedisSyncedTenantConfigCache,
};
use resilience::{CircuitBreaker, RetryStrategy};
use transport_http::middleware::request_logger::RequestLogger;
use transport_http::response::ResponseFormatter;
use transport_http::router;
use transport_http::HttpAppState;

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    dotenvy::dotenv().ok();

    let config = ApiServerConfig::from_env();
    observability::init_telemetry("api-server", &config.environment);

    tracing::info!(port = config.port, env = %config.environment, "Starting Server Monitoring API Server");

    // 1. Control Plane DB (PostgreSQL)
    let pg_pool = create_pg_pool(&config.postgres)
        .await
        .expect("Failed to connect to PostgreSQL Control Plane");

    // 2. Analytics OLAP DB (ClickHouse)
    let ch_client = create_clickhouse_client(&config.clickhouse);

    // 3. Message Broker (Kafka)
    let raw_kafka_publisher: Arc<dyn EventPublisher> =
        Arc::new(KafkaEventPublisher::new(&config.kafka).expect("Failed to create Kafka publisher"));

    // 4. Optional Distributed Cache & Quota Layer (Redis, falls back cleanly to in-memory)
    let redis_handles = RedisHandles::connect(&config.redis)
        .await
        .expect("Failed to initialize Redis");

    let local_api_key_cache = Arc::new(InMemoryApiKeyCache::new(
        config.cache.api_key_ttl_secs,
        config.cache.api_key_max_capacity,
    ));
    let local_tenant_cfg_cache = Arc::new(InMemoryTenantConfigCache::new(
        config.cache.tenant_config_ttl_secs,
        config.cache.tenant_config_max_capacity,
    ));

    let (api_key_cache, tenant_config_cache, quota_tracker): (
        Arc<dyn ApiKeyCachePort>,
        Arc<dyn TenantConfigCachePort>,
        Arc<dyn QuotaTrackerPort>,
    ) = if let Some(ref handles) = redis_handles {
        let synced_key_cache = Arc::new(RedisSyncedApiKeyCache::new(
            local_api_key_cache,
            handles.clone(),
        ));
        synced_key_cache.spawn_invalidation_listener();

        let synced_cfg_cache = Arc::new(RedisSyncedTenantConfigCache::new(
            local_tenant_cfg_cache,
            handles.clone(),
        ));
        synced_cfg_cache.spawn_invalidation_listener();

        let redis_quota = Arc::new(RedisQuotaTracker::new(handles));
        (synced_key_cache, synced_cfg_cache, redis_quota)
    } else {
        (
            local_api_key_cache,
            local_tenant_cfg_cache,
            Arc::new(InMemoryQuotaTracker::new()),
        )
    };

    // 5. Repositories (Ports & Adapters)
    let user_repo: Arc<dyn UserRepository> = Arc::new(PostgresUserRepository::new(pg_pool.clone()));
    let client_repo: Arc<dyn ClientRepository> =
        Arc::new(PostgresClientRepository::new(pg_pool.clone()));
    let api_key_repo: Arc<dyn ApiKeyRepository> =
        Arc::new(PostgresApiKeyRepository::new(pg_pool.clone()));
    let tenant_config_repo: Arc<dyn TenantConfigRepository> =
        Arc::new(PostgresTenantConfigRepository::new(pg_pool.clone()));
    let analytics_reader: Arc<dyn AnalyticsQueryReader> =
        Arc::new(ClickHouseAnalyticsReader::new(ch_client.clone()));

    // 6. Resilience Decorators
    let circuit_breaker = Arc::new(CircuitBreaker::new(
        config.resilience.cb_failure_threshold,
        config.resilience.cb_cooldown_ms,
        config.resilience.cb_half_open_attempts,
    ));
    let retry_strategy = Arc::new(RetryStrategy::new(
        config.kafka.retry_attempts,
        config.kafka.retry_delay_ms,
        config.resilience.retry_max_delay_ms,
        config.resilience.retry_jitter_factor,
    ));
    let resilient_publisher: Arc<dyn EventPublisher> = Arc::new(ResilientEventPublisher::new(
        raw_kafka_publisher,
        circuit_breaker.clone(),
        retry_strategy,
    ));

    // 7. Application Services
    let auth_service = Arc::new(AuthService::new(
        user_repo.clone(),
        config.jwt.clone(),
        config.password_policy.clone(),
    ));
    let client_service = Arc::new(ClientService::new(
        client_repo,
        api_key_repo,
        user_repo,
        api_key_cache.clone(),
    ));
    let analytics_service = Arc::new(AnalyticsService::new(analytics_reader));
    let tenant_config_service = Arc::new(TenantConfigService::new(
        tenant_config_repo,
        tenant_config_cache,
    ));
    let ingest_service = Arc::new(IngestService::new(
        resilient_publisher,
        quota_tracker.clone(),
    ));

    // 8. Health Probes
    let mut health_probes: Vec<Arc<dyn HealthProbe>> = vec![
        Arc::new(PostgresHealthProbe::new(pg_pool)),
        Arc::new(ClickHouseHealthProbe::new(ch_client)),
    ];
    if let Ok(kafka_probe) = KafkaHealthProbe::new(&config.kafka) {
        health_probes.push(Arc::new(kafka_probe));
    }
    if let Some(ref handles) = redis_handles {
        health_probes.push(Arc::new(RedisHealthProbe::new(handles.manager.clone())));
    }

    let app_state = web::Data::new(HttpAppState {
        auth_service,
        client_service,
        analytics_service,
        ingest_service,
        tenant_config_service,
        api_key_cache,
        quota_tracker: quota_tracker.clone(),
        health_probes,
        circuit_breaker,
        config: config.clone(),
    });

    // Background pruning for local/fallback quota tracker
    {
        let tracker_bg = quota_tracker.clone();
        tokio::spawn(async move {
            let interval = std::time::Duration::from_secs(10 * 60);
            loop {
                tokio::time::sleep(interval).await;
                tracker_bg.prune_stale_entries().await;
            }
        });
    }

    let port = config.port;
    let config_clone = config.clone();

    let server = HttpServer::new(move || {
        let cors = actix_cors::Cors::default()
            .allow_any_origin()
            .allow_any_method()
            .allow_any_header()
            .supports_credentials();

        App::new()
            .app_data(app_state.clone())
            .wrap(cors)
            .wrap(RequestLogger)
            .configure(|cfg| router::configure(cfg, &config_clone))
            .default_service(web::route().to(|| async {
                HttpResponse::NotFound().json(ResponseFormatter::not_found("Endpoint not found"))
            }))
    })
    .bind(format!("0.0.0.0:{port}"))?
    .shutdown_timeout(30)
    .run();

    let server_handle = server.handle();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::info!("Shutdown signal received — stopping api-server gracefully");
            server_handle.stop(true).await;
        }
    });

    server.await
}
