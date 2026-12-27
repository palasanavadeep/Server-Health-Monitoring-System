use std::sync::Arc;

use application::cache::RateLimiter;
use application::config::ApiServerConfig;
use application::health::HealthCheck;
use application::services::analytics::AnalyticsService;
use application::services::api_key::ApiKeyService;
use application::services::api_key_auth::ApiKeyAuthenticator;
use application::services::auth::AuthService;
use application::services::ingest::IngestService;
use application::services::organization::OrganizationService;
use application::services::tenant_config::TenantConfigService;
use resilience::CircuitBreaker;

/// HTTP-layer dependency container holding application services, rate limiter, health checks, and config.
#[derive(Clone)]
pub struct HttpAppState {
    pub auth_service: Arc<AuthService>,
    pub organization_service: Arc<OrganizationService>,
    pub api_key_service: Arc<ApiKeyService>,
    pub analytics_service: Arc<AnalyticsService>,
    pub ingest_service: Arc<IngestService>,
    pub tenant_config_service: Arc<TenantConfigService>,
    pub api_key_authenticator: Arc<ApiKeyAuthenticator>,
    pub rate_limiter: Arc<dyn RateLimiter>,
    pub health_checks: Vec<Arc<dyn HealthCheck>>,
    pub circuit_breaker: Arc<CircuitBreaker>,
    pub config: ApiServerConfig,
}
