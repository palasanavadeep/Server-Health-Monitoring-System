use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use application::repositories::ApiKeyRepository;
use domain::entities::{ApiKey, ApiKeyPermissions, ApiKeySecurity, ApiKeyUpdate, Client};
use domain::{ApiKeyHash, AuditMetadata, ClientId, DomainError, KeyId, UserId};

use crate::pg_helpers::{map_pg_err, parse_uuid};

#[derive(sqlx::FromRow)]
struct ApiKeyRow {
    id: Uuid,
    key_id: String,
    key_hash: String,
    key_value: String,
    client_id: Uuid,
    name: String,
    description: Option<String>,
    environment: String,
    permissions: sqlx::types::Json<ApiKeyPermissions>,
    security: sqlx::types::Json<ApiKeySecurity>,
    is_active: bool,
    created_by: Option<Uuid>,
    expires_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl ApiKeyRow {
    fn into_domain(self) -> ApiKey {
        ApiKey {
            id: Some(self.id.to_string()),
            key_id: KeyId::new(self.key_id),
            key_value: self.key_value,
            key_hash: ApiKeyHash::new(self.key_hash),
            client_id: ClientId::new(self.client_id.to_string()),
            name: self.name,
            description: self.description,
            environment: self.environment,
            permissions: self.permissions.0,
            security: self.security.0,
            is_active: self.is_active,
            expires_at: self.expires_at,
            audit: AuditMetadata::from_record(
                self.created_by.map(|u| UserId::new(u.to_string())),
                self.created_at,
                self.updated_at,
            ),
        }
    }
}

#[derive(sqlx::FromRow)]
struct JoinedClientRow {
    c_id: Uuid,
    c_name: String,
    c_slug: String,
    c_email: String,
    c_description: Option<String>,
    c_website: Option<String>,
    c_is_active: bool,
    c_created_by: Option<Uuid>,
    c_created_at: DateTime<Utc>,
    c_updated_at: DateTime<Utc>,
}

impl JoinedClientRow {
    fn into_domain(self) -> Client {
        Client {
            id: Some(ClientId::new(self.c_id.to_string())),
            name: self.c_name,
            slug: self.c_slug,
            email: self.c_email,
            description: self.c_description,
            website: self.c_website,
            is_active: self.c_is_active,
            audit: AuditMetadata::from_record(
                self.c_created_by.map(|u| UserId::new(u.to_string())),
                self.c_created_at,
                self.c_updated_at,
            ),
        }
    }
}

#[derive(sqlx::FromRow)]
struct ApiKeyWithClientRow {
    #[sqlx(flatten)]
    key: ApiKeyRow,
    #[sqlx(flatten)]
    client: JoinedClientRow,
}

pub struct PostgresApiKeyRepository {
    pool: PgPool,
}

impl PostgresApiKeyRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    fn map_err(e: sqlx::Error) -> DomainError {
        map_pg_err(e, "API key already exists", None)
    }
}

#[async_trait]
impl ApiKeyRepository for PostgresApiKeyRepository {
    async fn create(&self, api_key: ApiKey) -> Result<ApiKey, DomainError> {
        let client_uuid = parse_uuid(api_key.client_id.as_str(), "client")?;
        let created_by = api_key
            .audit
            .created_by
            .as_ref()
            .and_then(|id| Uuid::parse_str(id.as_str()).ok());

        let row: ApiKeyRow = sqlx::query_as(
            r#"
            INSERT INTO api_keys (
                key_id, key_hash, key_value, client_id, name, description, environment,
                permissions, security, is_active, created_by, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
            RETURNING id, key_id, key_hash, key_value, client_id, name, description, environment,
                      permissions, security, is_active, created_by, expires_at, created_at, updated_at
            "#,
        )
        .bind(api_key.key_id.as_str())
        .bind(api_key.key_hash.as_str())
        .bind(&api_key.key_value)
        .bind(client_uuid)
        .bind(&api_key.name)
        .bind(&api_key.description)
        .bind(&api_key.environment)
        .bind(sqlx::types::Json(&api_key.permissions))
        .bind(sqlx::types::Json(&api_key.security))
        .bind(api_key.is_active)
        .bind(created_by)
        .bind(api_key.expires_at)
        .fetch_one(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.into_domain())
    }

    async fn find_by_key_hash(
        &self,
        key_hash: &ApiKeyHash,
        include_inactive: bool,
    ) -> Result<Option<(ApiKey, Client)>, DomainError> {
        let row: Option<ApiKeyWithClientRow> = sqlx::query_as(
            r#"
            SELECT
                k.id, k.key_id, k.key_hash, k.key_value, k.client_id, k.name, k.description,
                k.environment, k.permissions, k.security, k.is_active, k.created_by,
                k.expires_at, k.created_at, k.updated_at,
                c.id          AS c_id,
                c.name        AS c_name,
                c.slug        AS c_slug,
                c.email       AS c_email,
                c.description AS c_description,
                c.website     AS c_website,
                c.is_active   AS c_is_active,
                c.created_by  AS c_created_by,
                c.created_at  AS c_created_at,
                c.updated_at  AS c_updated_at
            FROM api_keys k
            JOIN clients c ON c.id = k.client_id
            WHERE k.key_hash = $1
              AND ($2 OR k.is_active = TRUE)
            "#,
        )
        .bind(key_hash.as_str())
        .bind(include_inactive)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(|r| (r.key.into_domain(), r.client.into_domain())))
    }

    async fn find_by_client_id(&self, client_id: &ClientId) -> Result<Vec<ApiKey>, DomainError> {
        let cid = parse_uuid(client_id.as_str(), "client")?;

        let rows: Vec<ApiKeyRow> = sqlx::query_as(
            r#"
            SELECT id, key_id, key_hash, key_value, client_id, name, description, environment,
                   permissions, security, is_active, created_by, expires_at, created_at, updated_at
            FROM api_keys WHERE client_id = $1
            ORDER BY created_at DESC
            "#,
        )
        .bind(cid)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(rows.into_iter().map(ApiKeyRow::into_domain).collect())
    }

    async fn find_by_key_id(&self, key_id: &KeyId) -> Result<Option<ApiKey>, DomainError> {
        let maybe_uuid = Uuid::parse_str(key_id.as_str()).ok();
        let row: Option<ApiKeyRow> = sqlx::query_as(
            r#"
            SELECT id, key_id, key_hash, key_value, client_id, name, description, environment,
                   permissions, security, is_active, created_by, expires_at, created_at, updated_at
            FROM api_keys
            WHERE key_id = $1 OR ($2::uuid IS NOT NULL AND id = $2)
            "#,
        )
        .bind(key_id.as_str())
        .bind(maybe_uuid)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(ApiKeyRow::into_domain))
    }

    async fn update_by_key_id(
        &self,
        key_id: &KeyId,
        update_data: ApiKeyUpdate,
    ) -> Result<Option<ApiKey>, DomainError> {
        let maybe_uuid = Uuid::parse_str(key_id.as_str()).ok();
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| DomainError::storage(format!("Begin transaction: {e}")))?;

        let existing_row: Option<ApiKeyRow> = sqlx::query_as(
            r#"
            SELECT id, key_id, key_hash, key_value, client_id, name, description, environment,
                   permissions, security, is_active, created_by, expires_at, created_at, updated_at
            FROM api_keys
            WHERE key_id = $1 OR ($2::uuid IS NOT NULL AND id = $2)
            FOR UPDATE
            "#,
        )
        .bind(key_id.as_str())
        .bind(maybe_uuid)
        .fetch_optional(&mut *tx)
        .await
        .map_err(Self::map_err)?;

        let Some(row) = existing_row else {
            return Ok(None);
        };

        let mut domain_key = row.into_domain();
        domain_key.apply_update(&update_data);

        let updated_row: Option<ApiKeyRow> = sqlx::query_as(
            r#"
            UPDATE api_keys
            SET name        = $2,
                description = $3,
                environment = $4,
                key_value   = $5,
                key_hash    = $6,
                is_active   = $7,
                permissions = $8,
                security    = $9,
                expires_at  = $10,
                updated_at  = NOW()
            WHERE key_id = $1
            RETURNING id, key_id, key_hash, key_value, client_id, name, description, environment,
                      permissions, security, is_active, created_by, expires_at, created_at, updated_at
            "#,
        )
        .bind(domain_key.key_id.as_str())
        .bind(&domain_key.name)
        .bind(&domain_key.description)
        .bind(&domain_key.environment)
        .bind(&domain_key.key_value)
        .bind(domain_key.key_hash.as_str())
        .bind(domain_key.is_active)
        .bind(sqlx::types::Json(&domain_key.permissions))
        .bind(sqlx::types::Json(&domain_key.security))
        .bind(domain_key.expires_at)
        .fetch_optional(&mut *tx)
        .await
        .map_err(Self::map_err)?;

        tx.commit()
            .await
            .map_err(|e| DomainError::storage(format!("Commit transaction: {e}")))?;

        Ok(updated_row.map(ApiKeyRow::into_domain))
    }

    async fn delete_by_key_id(&self, key_id: &KeyId) -> Result<bool, DomainError> {
        let maybe_uuid = Uuid::parse_str(key_id.as_str()).ok();
        let res = sqlx::query(
            "DELETE FROM api_keys WHERE key_id = $1 OR ($2::uuid IS NOT NULL AND id = $2)",
        )
        .bind(key_id.as_str())
        .bind(maybe_uuid)
        .execute(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(res.rows_affected() > 0)
    }
}
