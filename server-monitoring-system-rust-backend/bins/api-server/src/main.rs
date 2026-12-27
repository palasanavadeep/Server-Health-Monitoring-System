use std::sync::Arc;

use actix_web::{web, App, HttpResponse, HttpServer};

use application::cache::in_memory::{
    InMemoryApiKeyCache, InMemoryQuotaTracker, InMemoryRateLimiter, InMemoryTenantConfigCache,
};
use application::cache::{ApiKeyCache, QuotaTracker, RateLimiter, TenantConfigCache};
use application::config::ApiServerConfig;
use application::health::HealthCheck;
use application::messaging::HitEventPublisher;
use application::repositories::{
    AnalyticsReader, ApiKeyRepository, ClientRepository, TenantConfigRepository, UserRepository,
};
use application::security::{BcryptPasswordHasher, PasswordHasher};
use application::services::analytics::AnalyticsService;
use application::services::api_key::ApiKeyService;
use application::services::api_key_auth::ApiKeyAuthenticator;
use application::services::auth::AuthService;
use application::services::ingest::IngestService;
use application::services::organization::OrganizationService;
use application::services::resilient_publisher::ResilientHitPublisher;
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
    RedisHandles, RedisHealthProbe, RedisQuotaTracker, RedisRateLimiter, RedisSyncedApiKeyCache,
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
    let raw_kafka_publisher: Arc<dyn HitEventPublisher> =
        Arc::new(KafkaEventPublisher::new(&config.kafka).expect("Failed to create Kafka publisher"));

    // 4. Distributed Cache, Quotas & Rate Limiting (Redis with in-process L1 caches and fail-open fallback)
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

    let fallback_quota_pruner: Arc<dyn Fn() + Send + Sync>;

    let (api_key_cache, tenant_config_cache, quota_tracker, rate_limiter): (
        Arc<dyn ApiKeyCache>,
        Arc<dyn TenantConfigCache>,
        Arc<dyn QuotaTracker>,
        Arc<dyn RateLimiter>,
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
        let rq_bg = redis_quota.clone();
        fallback_quota_pruner = Arc::new(move || rq_bg.prune_fallback());

        let redis_rl = Arc::new(RedisRateLimiter::new(handles));

        (synced_key_cache, synced_cfg_cache, redis_quota, redis_rl)
    } else {
        let local_quota = Arc::new(InMemoryQuotaTracker::new());
        let lq_bg = local_quota.clone();
        fallback_quota_pruner = Arc::new(move || lq_bg.prune_stale_entries());

        let local_rl = Arc::new(InMemoryRateLimiter::new());

        (
            local_api_key_cache,
            local_tenant_cfg_cache,
            local_quota,
            local_rl,
        )
    };

    // 5. Repositories
    let user_repo: Arc<dyn UserRepository> = Arc::new(PostgresUserRepository::new(pg_pool.clone()));
    let client_repo: Arc<dyn ClientRepository> =
        Arc::new(PostgresClientRepository::new(pg_pool.clone()));
    let api_key_repo: Arc<dyn ApiKeyRepository> =
        Arc::new(PostgresApiKeyRepository::new(pg_pool.clone()));
    let tenant_config_repo: Arc<dyn TenantConfigRepository> =
        Arc::new(PostgresTenantConfigRepository::new(pg_pool.clone()));
    let analytics_reader: Arc<dyn AnalyticsReader> =
        Arc::new(ClickHouseAnalyticsReader::new(ch_client.clone()));

    // 6. Security & Resilience Policies
    let password_hasher: Arc<dyn PasswordHasher> = Arc::new(BcryptPasswordHasher::default());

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
    let resilient_publisher: Arc<dyn HitEventPublisher> = Arc::new(ResilientHitPublisher::new(
        raw_kafka_publisher,
        circuit_breaker.clone(),
        retry_strategy,
    ));

    // 7. Application Services
    let auth_service = Arc::new(AuthService::new(
        user_repo.clone(),
        password_hasher.clone(),
        config.jwt.clone(),
        config.password_policy.clone(),
    ));
    let organization_service = Arc::new(OrganizationService::new(
        client_repo.clone(),
        user_repo,
        password_hasher,
    ));
    let api_key_service = Arc::new(ApiKeyService::new(
        client_repo,
        api_key_repo.clone(),
        api_key_cache.clone(),
    ));
    let api_key_authenticator = Arc::new(ApiKeyAuthenticator::new(api_key_repo, api_key_cache));
    let analytics_service = Arc::new(AnalyticsService::new(analytics_reader));
    let tenant_config_service = Arc::new(TenantConfigService::new(
        tenant_config_repo,
        tenant_config_cache,
    ));
    let ingest_service = Arc::new(IngestService::new(resilient_publisher, quota_tracker));

    // 8. Component Health Checks
    let mut health_checks: Vec<Arc<dyn HealthCheck>> = vec![
        Arc::new(PostgresHealthProbe::new(pg_pool)),
        Arc::new(ClickHouseHealthProbe::new(ch_client)),
    ];
    if let Ok(kafka_probe) = KafkaHealthProbe::new(&config.kafka) {
        health_checks.push(Arc::new(kafka_probe));
    }
    if let Some(ref handles) = redis_handles {
        health_checks.push(Arc::new(RedisHealthProbe::new(handles.manager.clone())));
    }

    let app_state = web::Data::new(HttpAppState {
        auth_service,
        organization_service,
        api_key_service,
        analytics_service,
        ingest_service,
        tenant_config_service,
        api_key_authenticator,
        rate_limiter,
        health_checks,
        circuit_breaker,
        config: config.clone(),
    });

    tokio::spawn(async move {
        let interval = std::time::Duration::from_secs(10 * 60);
        loop {
            tokio::time::sleep(interval).await;
            fallback_quota_pruner();
        }
    });

    let port = config.port;
    let config_clone = config.clone();

    let server = HttpServer::new(move || {
        let mut cors = actix_cors::Cors::default()
            .allow_any_method()
            .allow_any_header()
            .supports_credentials();

        if config_clone
            .cors
            .allowed_origins
            .iter()
            .any(|o| o == "*")
        {
            cors = cors.allow_any_origin();
        } else {
            for origin in &config_clone.cors.allowed_origins {
                cors = cors.allowed_origin(origin);
            }
        }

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
        application::shutdown::wait_for_signal().await;
        tracing::info!("Shutdown signal received — stopping api-server gracefully");
        server_handle.stop(true).await;
    });

    server.await
}
