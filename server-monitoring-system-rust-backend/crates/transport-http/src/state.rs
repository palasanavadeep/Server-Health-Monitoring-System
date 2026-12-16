use std::sync::Arc;

use application::config::ApiServerConfig;
use application::ports::cache::{ApiKeyCachePort, QuotaTrackerPort};
use application::ports::health::HealthProbe;
use application::services::analytics::AnalyticsService;
use application::services::auth::AuthService;
use application::services::client::ClientService;
use application::services::ingest::IngestService;
use application::services::tenant_config::TenantConfigService;
use resilience::CircuitBreaker;

/// HTTP-layer dependency injection container.
///
/// Holds ONLY application services, cache ports, and abstract health probes —
/// zero concrete database or message-broker dependencies.
#[derive(Clone)]
pub struct HttpAppState {
    pub auth_service: Arc<AuthService>,
    pub client_service: Arc<ClientService>,
    pub analytics_service: Arc<AnalyticsService>,
    pub ingest_service: Arc<IngestService>,
    pub tenant_config_service: Arc<TenantConfigService>,
    pub api_key_cache: Arc<dyn ApiKeyCachePort>,
    pub quota_tracker: Arc<dyn QuotaTrackerPort>,
    pub health_probes: Vec<Arc<dyn HealthProbe>>,
    pub circuit_breaker: Arc<CircuitBreaker>,
    pub config: ApiServerConfig,
}
