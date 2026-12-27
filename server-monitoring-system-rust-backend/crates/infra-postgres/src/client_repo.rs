use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use application::repositories::ClientRepository;
use domain::config::TenantConfig;
use domain::entities::Client;
use domain::{AuditMetadata, ClientId, DomainError, UserId};

use crate::pg_helpers::{map_pg_err, parse_uuid};

#[derive(sqlx::FromRow)]
pub(crate) struct ClientRow {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) slug: String,
    pub(crate) email: String,
    pub(crate) description: Option<String>,
    pub(crate) website: Option<String>,
    pub(crate) is_active: bool,
    pub(crate) created_by: Option<Uuid>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
}

impl ClientRow {
    pub(crate) fn into_domain(self) -> Client {
        Client {
            id: Some(ClientId::new(self.id.to_string())),
            name: self.name,
            slug: self.slug,
            email: self.email,
            description: self.description,
            website: self.website,
            is_active: self.is_active,
            audit: AuditMetadata::from_record(
                self.created_by.map(|u| UserId::new(u.to_string())),
                self.created_at,
                self.updated_at,
            ),
        }
    }
}

pub struct PostgresClientRepository {
    pool: PgPool,
}

impl PostgresClientRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    fn map_err(e: sqlx::Error) -> DomainError {
        map_pg_err(e, "Client already exists", None)
    }
}

#[async_trait]
impl ClientRepository for PostgresClientRepository {
    async fn create_with_default_config(
        &self,
        client: Client,
        default_config: TenantConfig,
    ) -> Result<Client, DomainError> {
        let created_by = client
            .audit
            .created_by
            .as_ref()
            .and_then(|id| Uuid::parse_str(id.as_str()).ok());

        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| DomainError::storage(format!("Begin transaction: {e}")))?;

        let row: ClientRow = sqlx::query_as(
            r#"
            INSERT INTO clients (name, slug, email, description, website, is_active, created_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, name, slug, email, description, website, is_active,
                      created_by, created_at, updated_at
            "#,
        )
        .bind(&client.name)
        .bind(&client.slug)
        .bind(&client.email)
        .bind(&client.description)
        .bind(&client.website)
        .bind(client.is_active)
        .bind(created_by)
        .fetch_one(&mut *tx)
        .await
        .map_err(Self::map_err)?;

        sqlx::query(
            r#"
            INSERT INTO client_metric_config
                (client_id, apdex_threshold_ms, data_retention_days, daily_ingest_quota)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (client_id) DO NOTHING
            "#,
        )
        .bind(row.id)
        .bind(default_config.apdex_threshold_ms)
        .bind(default_config.data_retention_days)
        .bind(default_config.daily_ingest_quota)
        .execute(&mut *tx)
        .await
        .map_err(Self::map_err)?;

        tx.commit()
            .await
            .map_err(|e| DomainError::storage(format!("Commit transaction: {e}")))?;

        tracing::info!(client_id = %row.id, slug = %row.slug, "Client + default config created atomically");
        Ok(row.into_domain())
    }

    async fn find_by_id(&self, client_id: &ClientId) -> Result<Option<Client>, DomainError> {
        let cid = parse_uuid(client_id.as_str(), "client")?;
        let row: Option<ClientRow> = sqlx::query_as(
            r#"
            SELECT id, name, slug, email, description, website, is_active,
                   created_by, created_at, updated_at
            FROM clients WHERE id = $1
            "#,
        )
        .bind(cid)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(ClientRow::into_domain))
    }

    async fn find_by_slug(&self, slug: &str) -> Result<Option<Client>, DomainError> {
        let row: Option<ClientRow> = sqlx::query_as(
            r#"
            SELECT id, name, slug, email, description, website, is_active,
                   created_by, created_at, updated_at
            FROM clients WHERE slug = $1
            "#,
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(ClientRow::into_domain))
    }

    async fn find_all(&self) -> Result<Vec<Client>, DomainError> {
        let rows: Vec<ClientRow> = sqlx::query_as(
            r#"
            SELECT id, name, slug, email, description, website, is_active,
                   created_by, created_at, updated_at
            FROM clients ORDER BY created_at DESC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(rows.into_iter().map(ClientRow::into_domain).collect())
    }
}
