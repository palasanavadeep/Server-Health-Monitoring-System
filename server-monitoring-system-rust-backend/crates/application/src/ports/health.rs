use async_trait::async_trait;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct HealthComponentStatus {
    pub name: String,
    pub healthy: bool,
    pub status: String,
}

#[async_trait]
pub trait HealthProbe: Send + Sync {
    fn component_name(&self) -> &'static str;
    async fn check(&self) -> HealthComponentStatus;
}
