use chrono::{DateTime, Utc};
use domain::config::TenantConfigUpdate;
use serde::{Deserialize, Serialize};
use validator::Validate;

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct CreateClientRequest {
    #[validate(length(min = 2, message = "Name must be at least 2 characters"))]
    pub name: String,

    #[validate(email(message = "Invalid email address"))]
    pub email: String,

    pub description: Option<String>,
    pub website: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct CreateClientUserRequest {
    #[validate(length(min = 3, message = "Username must be at least 3 characters"))]
    pub username: String,

    #[validate(email(message = "Invalid email address"))]
    pub email: String,

    #[validate(length(min = 8, message = "Password must be at least 8 characters"))]
    pub password: String,

    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct CreateApiKeyRequest {
    #[validate(length(min = 1, message = "Name is required"))]
    pub name: String,

    pub description: Option<String>,
    pub environment: Option<String>,

    #[serde(default)]
    pub allowed_ips: Vec<String>,

    #[serde(default)]
    pub allowed_origins: Vec<String>,

    #[serde(default)]
    pub can_ingest: bool,

    #[serde(default = "default_true")]
    pub can_read: bool,

    pub expires_at: Option<DateTime<Utc>>,

    #[serde(alias = "expiresIn", alias = "expiresInMinutes")]
    pub expires_in_minutes: Option<i64>,

    #[serde(alias = "rotationWarningDays")]
    pub rotation_warning_days: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct UpdateApiKeyRequest {
    #[validate(length(min = 1, message = "Name cannot be empty"))]
    pub name: Option<String>,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub allowed_ips: Option<Vec<String>>,
    pub allowed_origins: Option<Vec<String>>,
    pub can_ingest: Option<bool>,
    pub can_read: Option<bool>,
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(alias = "expiresIn", alias = "expiresInMinutes")]
    pub expires_in_minutes: Option<i64>,
    #[serde(alias = "rotationWarningDays")]
    pub rotation_warning_days: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct RotateApiKeyRequest {
    pub reason: Option<String>,
}

fn deserialize_double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// Validated partial update request for per-tenant metric and quota settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTenantConfigRequest {
    #[serde(default)]
    #[validate(range(min = 10.0, max = 60000.0, message = "apdexThresholdMs must be between 10 and 60000 ms"))]
    pub apdex_threshold_ms: Option<f64>,

    #[serde(default)]
    #[validate(range(min = 1, max = 3650, message = "dataRetentionDays must be between 1 and 3650 days"))]
    pub data_retention_days: Option<i32>,

    #[serde(default, deserialize_with = "deserialize_double_option")]
    #[validate(range(min = 0, message = "dailyIngestQuota cannot be negative"))]
    pub daily_ingest_quota: Option<Option<i64>>,
}

impl From<UpdateTenantConfigRequest> for TenantConfigUpdate {
    fn from(req: UpdateTenantConfigRequest) -> Self {
        Self {
            apdex_threshold_ms: req.apdex_threshold_ms,
            data_retention_days: req.data_retention_days,
            daily_ingest_quota: req.daily_ingest_quota,
        }
    }
}

fn default_true() -> bool {
    true
}
