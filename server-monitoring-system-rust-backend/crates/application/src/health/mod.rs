use async_trait::async_trait;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct HealthStatus {
    pub name: String,
    pub healthy: bool,
    pub status: String,
}

#[async_trait]
pub trait HealthCheck: Send + Sync {
    fn component_name(&self) -> &'static str;
    async fn check(&self) -> HealthStatus;
}
