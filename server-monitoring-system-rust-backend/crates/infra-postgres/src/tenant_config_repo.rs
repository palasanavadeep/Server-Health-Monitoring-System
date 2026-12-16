use async_trait::async_trait;
use sqlx::{PgPool, Postgres, QueryBuilder};
use uuid::Uuid;

use application::ports::control_plane::TenantConfigRepository;
use domain::tenant_config::{TenantConfig, TenantConfigUpdate};
use domain::DomainError;

#[derive(sqlx::FromRow)]
struct TenantConfigRow {
    client_id: Uuid,
    apdex_threshold_ms: f64,
    data_retention_days: i32,
    daily_ingest_quota: Option<i64>,
}

pub struct PostgresTenantConfigRepository {
    pool: PgPool,
}

impl PostgresTenantConfigRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl TenantConfigRepository for PostgresTenantConfigRepository {
    async fn get(&self, client_id: &str) -> Result<Option<TenantConfig>, DomainError> {
        let cid = Uuid::parse_str(client_id)
            .map_err(|_| DomainError::bad_request("Invalid client ID format"))?;

        let row: Option<TenantConfigRow> = sqlx::query_as(
            r#"
            SELECT client_id, apdex_threshold_ms, data_retention_days, daily_ingest_quota
            FROM client_metric_config
            WHERE client_id = $1
            "#,
        )
        .bind(cid)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| DomainError::storage(e.to_string()))?;

        Ok(row.map(|r| TenantConfig {
            client_id: r.client_id.to_string(),
            apdex_threshold_ms: r.apdex_threshold_ms,
            data_retention_days: r.data_retention_days,
            daily_ingest_quota: r.daily_ingest_quota,
        }))
    }

    async fn upsert(&self, config: &TenantConfig) -> Result<(), DomainError> {
        let cid = Uuid::parse_str(&config.client_id)
            .map_err(|_| DomainError::bad_request("Invalid client ID format"))?;

        sqlx::query(
            r#"
            INSERT INTO client_metric_config
                (client_id, apdex_threshold_ms, data_retention_days, daily_ingest_quota)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (client_id) DO UPDATE SET
                apdex_threshold_ms  = EXCLUDED.apdex_threshold_ms,
                data_retention_days = EXCLUDED.data_retention_days,
                daily_ingest_quota  = EXCLUDED.daily_ingest_quota,
                updated_at          = NOW()
            "#,
        )
        .bind(cid)
        .bind(config.apdex_threshold_ms)
        .bind(config.data_retention_days)
        .bind(config.daily_ingest_quota)
        .execute(&self.pool)
        .await
        .map_err(|e| DomainError::storage(format!("Tenant config upsert: {e}")))?;

        Ok(())
    }

    async fn update(
        &self,
        client_id: &str,
        patch: &TenantConfigUpdate,
    ) -> Result<(), DomainError> {
        let cid = Uuid::parse_str(client_id)
            .map_err(|_| DomainError::bad_request("Invalid client ID format"))?;

        let mut qb: QueryBuilder<Postgres> =
            QueryBuilder::new("UPDATE client_metric_config SET updated_at = NOW()");

        if let Some(threshold) = patch.apdex_threshold_ms {
            qb.push(", apdex_threshold_ms = ").push_bind(threshold);
        }
        if let Some(retention) = patch.data_retention_days {
            qb.push(", data_retention_days = ").push_bind(retention);
        }
        if let Some(quota) = patch.daily_ingest_quota {
            qb.push(", daily_ingest_quota = ").push_bind(quota);
        }

        qb.push(" WHERE client_id = ").push_bind(cid);

        qb.build()
            .execute(&self.pool)
            .await
            .map_err(|e| DomainError::storage(format!("Tenant config update: {e}")))?;

        Ok(())
    }
}
