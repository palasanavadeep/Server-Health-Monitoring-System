use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use domain::config::TenantConfig;
use domain::entities::{ApiKey, ApiKeyPermissions, ApiKeySecurity, Client};
use domain::{ClientId, KeyId, UserId};

/// Flat JSON response DTO for a client organization (no `#[serde(flatten)]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientResponse {
    pub id: ClientId,
    pub name: String,
    pub slug: String,
    pub email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    pub is_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<UserId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
}

impl From<Client> for ClientResponse {
    fn from(client: Client) -> Self {
        Self {
            id: client.id.unwrap_or_default(),
            name: client.name,
            slug: client.slug,
            email: client.email,
            description: client.description,
            website: client.website,
            is_active: client.is_active,
            created_by: client.audit.created_by,
            created_at: client.audit.created_at,
            updated_at: client.audit.updated_at,
        }
    }
}

/// Flat JSON response DTO for an API key.
///
/// `key_hash` is intentionally absent from this type so secret digests can
/// never be serialized over HTTP.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub key_id: KeyId,
    pub key_value: String,
    pub client_id: ClientId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub environment: String,
    pub permissions: ApiKeyPermissions,
    pub security: ApiKeySecurity,
    pub is_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<UserId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
}

impl From<ApiKey> for ApiKeyResponse {
    fn from(key: ApiKey) -> Self {
        Self {
            id: key.id,
            key_id: key.key_id,
            key_value: key.key_value,
            client_id: key.client_id,
            name: key.name,
            description: key.description,
            environment: key.environment,
            permissions: key.permissions,
            security: key.security,
            is_active: key.is_active,
            expires_at: key.expires_at,
            created_by: key.audit.created_by,
            created_at: key.audit.created_at,
            updated_at: key.audit.updated_at,
        }
    }
}

/// JSON response DTO for per-tenant metric and quota settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantConfigResponse {
    pub client_id: ClientId,
    pub apdex_threshold_ms: f64,
    pub data_retention_days: i32,
    pub daily_ingest_quota: Option<i64>,
}

impl From<TenantConfig> for TenantConfigResponse {
    fn from(cfg: TenantConfig) -> Self {
        Self {
            client_id: cfg.client_id,
            apdex_threshold_ms: cfg.apdex_threshold_ms,
            data_retention_days: cfg.data_retention_days,
            daily_ingest_quota: cfg.daily_ingest_quota,
        }
    }
}

impl From<&TenantConfig> for TenantConfigResponse {
    fn from(cfg: &TenantConfig) -> Self {
        Self {
            client_id: cfg.client_id.clone(),
            apdex_threshold_ms: cfg.apdex_threshold_ms,
            data_retention_days: cfg.data_retention_days,
            daily_ingest_quota: cfg.daily_ingest_quota,
        }
    }
}
