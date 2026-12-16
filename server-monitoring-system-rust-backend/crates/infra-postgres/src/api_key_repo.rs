use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use application::ports::control_plane::ApiKeyRepository;
use domain::api_key::{ApiKey, ApiKeyPermissions, ApiKeySecurity};
use domain::client::Client;
use domain::updates::ApiKeyUpdate;
use domain::DomainError;

#[derive(sqlx::FromRow)]
struct ApiKeyRow {
    id: Uuid,
    key_id: String,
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
            key_id: self.key_id,
            key_value: self.key_value,
            client_id: self.client_id.to_string(),
            name: self.name,
            description: self.description,
            environment: self.environment,
            permissions: self.permissions.0,
            security: self.security.0,
            is_active: self.is_active,
            created_by: self.created_by.map(|u| u.to_string()),
            expires_at: self.expires_at,
            created_at: Some(self.created_at),
            updated_at: Some(self.updated_at),
        }
    }
}

#[derive(sqlx::FromRow)]
struct ApiKeyWithClientRow {
    // ApiKey fields
    k_id: Uuid,
    k_key_id: String,
    k_key_value: String,
    k_client_id: Uuid,
    k_name: String,
    k_description: Option<String>,
    k_environment: String,
    k_permissions: sqlx::types::Json<ApiKeyPermissions>,
    k_security: sqlx::types::Json<ApiKeySecurity>,
    k_is_active: bool,
    k_created_by: Option<Uuid>,
    k_expires_at: Option<DateTime<Utc>>,
    k_created_at: DateTime<Utc>,
    k_updated_at: DateTime<Utc>,
    // Client fields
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

pub struct PostgresApiKeyRepository {
    pool: PgPool,
}

impl PostgresApiKeyRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    fn map_err(e: sqlx::Error) -> DomainError {
        if let Some(db_err) = e.as_database_error() {
            if db_err.code().as_deref() == Some("23505") {
                return DomainError::conflict("API key already exists");
            }
        }
        DomainError::storage(e.to_string())
    }
}

#[async_trait]
impl ApiKeyRepository for PostgresApiKeyRepository {
    async fn create(&self, api_key: ApiKey) -> Result<ApiKey, DomainError> {
        let client_uuid = Uuid::parse_str(&api_key.client_id)
            .map_err(|_| DomainError::bad_request("Invalid client ID format"))?;
        let created_by = api_key
            .created_by
            .as_deref()
            .and_then(|id| Uuid::parse_str(id).ok());

        let row: ApiKeyRow = sqlx::query_as(
            r#"
            INSERT INTO api_keys (
                key_id, key_value, client_id, name, description, environment,
                permissions, security, is_active, created_by, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING id, key_id, key_value, client_id, name, description, environment,
                      permissions, security, is_active, created_by, expires_at, created_at, updated_at
            "#,
        )
        .bind(&api_key.key_id)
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

    async fn find_by_key_value(
        &self,
        key_value: &str,
        include_inactive: bool,
    ) -> Result<Option<(ApiKey, Client)>, DomainError> {
        let row: Option<ApiKeyWithClientRow> = sqlx::query_as(
            r#"
            SELECT
                k.id          AS k_id,
                k.key_id      AS k_key_id,
                k.key_value   AS k_key_value,
                k.client_id   AS k_client_id,
                k.name        AS k_name,
                k.description AS k_description,
                k.environment AS k_environment,
                k.permissions AS k_permissions,
                k.security    AS k_security,
                k.is_active   AS k_is_active,
                k.created_by  AS k_created_by,
                k.expires_at  AS k_expires_at,
                k.created_at  AS k_created_at,
                k.updated_at  AS k_updated_at,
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
            WHERE k.key_value = $1
              AND ($2 OR k.is_active = TRUE)
            "#,
        )
        .bind(key_value)
        .bind(include_inactive)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(|r| {
            let key = ApiKey {
                id: Some(r.k_id.to_string()),
                key_id: r.k_key_id,
                key_value: r.k_key_value,
                client_id: r.k_client_id.to_string(),
                name: r.k_name,
                description: r.k_description,
                environment: r.k_environment,
                permissions: r.k_permissions.0,
                security: r.k_security.0,
                is_active: r.k_is_active,
                created_by: r.k_created_by.map(|u| u.to_string()),
                expires_at: r.k_expires_at,
                created_at: Some(r.k_created_at),
                updated_at: Some(r.k_updated_at),
            };
            let client = Client {
                id: Some(r.c_id.to_string()),
                name: r.c_name,
                slug: r.c_slug,
                email: r.c_email,
                description: r.c_description,
                website: r.c_website,
                is_active: r.c_is_active,
                created_by: r.c_created_by.map(|u| u.to_string()),
                created_at: Some(r.c_created_at),
                updated_at: Some(r.c_updated_at),
            };
            (key, client)
        }))
    }

    async fn find_by_client_id(&self, client_id: &str) -> Result<Vec<ApiKey>, DomainError> {
        let cid = Uuid::parse_str(client_id)
            .map_err(|_| DomainError::bad_request("Invalid client ID format"))?;

        let rows: Vec<ApiKeyRow> = sqlx::query_as(
            r#"
            SELECT id, key_id, key_value, client_id, name, description, environment,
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

    async fn find_by_key_id(&self, key_id: &str) -> Result<Option<ApiKey>, DomainError> {
        let maybe_uuid = Uuid::parse_str(key_id).ok();
        let row: Option<ApiKeyRow> = sqlx::query_as(
            r#"
            SELECT id, key_id, key_value, client_id, name, description, environment,
                   permissions, security, is_active, created_by, expires_at, created_at, updated_at
            FROM api_keys
            WHERE key_id = $1 OR ($2::uuid IS NOT NULL AND id = $2)
            "#,
        )
        .bind(key_id)
        .bind(maybe_uuid)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(ApiKeyRow::into_domain))
    }

    async fn update_by_key_id(
        &self,
        key_id: &str,
        update_data: ApiKeyUpdate,
    ) -> Result<Option<ApiKey>, DomainError> {
        let existing = match self.find_by_key_id(key_id).await? {
            Some(k) => k,
            None => return Ok(None),
        };

        let mut permissions = existing.permissions;
        if let Some(can_ingest) = update_data.can_ingest {
            permissions.can_ingest = can_ingest;
        }
        if let Some(can_read) = update_data.can_read_analytics {
            permissions.can_read_analytics = can_read;
        }

        let mut security = existing.security;
        if let Some(ips) = update_data.allowed_ips {
            security.allowed_i_ps = ips;
        }
        if let Some(origins) = update_data.allowed_origins {
            security.allowed_origins = origins;
        }
        if let Some(rotated) = update_data.last_rotated {
            security.last_rotated = Some(rotated);
        }
        if let Some(warn) = update_data.rotation_warning_days {
            security.rotation_warning_days = warn;
        }

        let expires_at = match update_data.expires_at {
            Some(opt) => opt,
            None => existing.expires_at,
        };

        let row: Option<ApiKeyRow> = sqlx::query_as(
            r#"
            UPDATE api_keys
            SET name        = $2,
                description = $3,
                environment = $4,
                key_value   = $5,
                is_active   = $6,
                permissions = $7,
                security    = $8,
                expires_at  = $9,
                updated_at  = NOW()
            WHERE key_id = $1
            RETURNING id, key_id, key_value, client_id, name, description, environment,
                      permissions, security, is_active, created_by, expires_at, created_at, updated_at
            "#,
        )
        .bind(&existing.key_id)
        .bind(update_data.name.unwrap_or(existing.name))
        .bind(update_data.description.or(existing.description))
        .bind(update_data.environment.unwrap_or(existing.environment))
        .bind(update_data.key_value.unwrap_or(existing.key_value))
        .bind(update_data.is_active.unwrap_or(existing.is_active))
        .bind(sqlx::types::Json(permissions))
        .bind(sqlx::types::Json(security))
        .bind(expires_at)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(ApiKeyRow::into_domain))
    }

    async fn delete_by_key_id(&self, key_id: &str) -> Result<bool, DomainError> {
        let maybe_uuid = Uuid::parse_str(key_id).ok();
        let res = sqlx::query(
            "DELETE FROM api_keys WHERE key_id = $1 OR ($2::uuid IS NOT NULL AND id = $2)",
        )
        .bind(key_id)
        .bind(maybe_uuid)
        .execute(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(res.rows_affected() > 0)
    }
}
