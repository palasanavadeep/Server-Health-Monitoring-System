use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

use application::config::PostgresConfig;
use application::ports::health::{HealthComponentStatus, HealthProbe};
use domain::DomainError;

pub async fn create_pg_pool(cfg: &PostgresConfig) -> Result<PgPool, DomainError> {
    let url = cfg.connection_string();
    let pool = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .min_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .idle_timeout(Duration::from_secs(30))
        .connect(&url)
        .await
        .map_err(|e| DomainError::storage(format!("PostgreSQL connect failed: {e}")))?;

    sqlx::query("SELECT 1")
        .execute(&pool)
        .await
        .map_err(|e| DomainError::storage(format!("PostgreSQL ping failed: {e}")))?;

    tracing::info!(host = %cfg.host, port = cfg.port, db = %cfg.database, "PostgreSQL pool connected");
    Ok(pool)
}

pub struct PostgresHealthProbe {
    pool: PgPool,
}

impl PostgresHealthProbe {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl HealthProbe for PostgresHealthProbe {
    fn component_name(&self) -> &'static str {
        "postgres"
    }

    async fn check(&self) -> HealthComponentStatus {
        let healthy = sqlx::query("SELECT 1").execute(&self.pool).await.is_ok();
        HealthComponentStatus {
            name: "postgres".to_string(),
            healthy,
            status: if healthy { "up" } else { "down" }.to_string(),
        }
    }
}
