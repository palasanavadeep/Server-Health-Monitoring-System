use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::security::ip_allow_list::IpAllowList;
use crate::shared::audit::{default_true, AuditMetadata};
use crate::shared::identifiers::{ApiKeyHash, ClientId, KeyId, UserId};

/// API key entity (stores masked preview + SHA-256 hash; plaintext secret is never persisted).
#[derive(Debug, Clone)]
pub struct ApiKey {
    pub id: Option<String>,
    pub key_id: KeyId,
    /// Masked key preview for read/list views (e.g., `sm_key_1234****abcd`),
    /// or the one-time raw secret strictly on creation/rotation responses.
    pub key_value: String,
    /// SHA-256 hex digest persisted in the database; never included in response DTOs.
    pub key_hash: ApiKeyHash,
    pub client_id: ClientId,
    pub name: String,
    pub description: Option<String>,
    pub environment: String,
    pub permissions: ApiKeyPermissions,
    pub security: ApiKeySecurity,
    pub is_active: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub audit: AuditMetadata,
}

/// Partial update patch applied cleanly via `ApiKey::apply_update`.
#[derive(Debug, Default, Clone)]
pub struct ApiKeyUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub key_value: Option<String>,
    pub key_hash: Option<ApiKeyHash>,
    pub is_active: Option<bool>,
    pub allowed_ips: Option<Vec<String>>,
    pub allowed_origins: Option<Vec<String>>,
    pub can_ingest: Option<bool>,
    pub can_read_analytics: Option<bool>,
    pub expires_at: Option<Option<DateTime<Utc>>>,
    pub rotation_warning_days: Option<u32>,
    pub last_rotated: Option<DateTime<Utc>>,
}

/// Lean projection used by the hot-path ingestion authenticator and cache.
#[derive(Debug, Clone)]
pub struct ApiKeyAccessRecord {
    pub client_id: ClientId,
    pub key_id: KeyId,
    pub key_hash: ApiKeyHash,
    pub permissions: ApiKeyPermissions,
    pub security: ApiKeySecurity,
    pub is_active: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub client_active: bool,
}

impl ApiKeyAccessRecord {
    /// Enforce all API key and tenant security policies before allowing ingestion.
    pub fn authorize_ingest(
        &self,
        client_ip: &str,
        origin: Option<&str>,
    ) -> Result<(), DomainError> {
        if !self.is_active {
            return Err(DomainError::unauthorized("API key is inactive"));
        }

        if let Some(expires_at) = self.expires_at {
            if Utc::now() > expires_at {
                return Err(DomainError::unauthorized("API key expired"));
            }
        }

        if !self.client_active {
            return Err(DomainError::forbidden("Client account is deactivated"));
        }

        if !IpAllowList::is_allowed(client_ip, &self.security.allowed_ips) {
            return Err(DomainError::forbidden("IP address not allowed"));
        }

        if let Some(origin_hdr) = origin {
            let allowed = &self.security.allowed_origins;
            if !allowed.iter().any(|o| o == "*" || o == origin_hdr) {
                return Err(DomainError::forbidden("Origin not allowed"));
            }
        }

        if !self.permissions.can_ingest {
            return Err(DomainError::forbidden(
                "API key does not have ingest permission",
            ));
        }

        Ok(())
    }
}

/// Permissions governing what an API key can do.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyPermissions {
    #[serde(default = "default_true")]
    pub can_ingest: bool,
    #[serde(default)]
    pub can_read_analytics: bool,
    #[serde(default)]
    pub allowed_services: Vec<String>,
}

/// Security constraints for an API key (IP/origin allow-lists, rotation).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeySecurity {
    #[serde(
        rename = "allowedIPs",
        alias = "allowedIps",
        default = "default_allowed_ips"
    )]
    pub allowed_ips: Vec<String>,
    #[serde(default = "default_allowed_origins")]
    pub allowed_origins: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_rotated: Option<DateTime<Utc>>,
    #[serde(default = "default_rotation_warning_days")]
    pub rotation_warning_days: u32,
}

fn default_environment() -> String {
    "production".to_string()
}

fn default_allowed_ips() -> Vec<String> {
    vec!["0.0.0.0/0".to_string()]
}

fn default_allowed_origins() -> Vec<String> {
    vec!["*".to_string()]
}

fn default_rotation_warning_days() -> u32 {
    30
}

/// Parameters required to issue a new `ApiKey` domain entity.
#[derive(Debug, Clone)]
pub struct IssueApiKeyParams {
    pub key_id: KeyId,
    pub masked_preview: String,
    pub key_hash: ApiKeyHash,
    pub client_id: ClientId,
    pub name: String,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub allowed_ips: Vec<String>,
    pub allowed_origins: Vec<String>,
    pub can_ingest: bool,
    pub can_read_analytics: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub rotation_warning_days: Option<u32>,
    pub created_by: UserId,
}

impl ApiKey {
    /// Issue a new active API key enforcing domain defaults for network allow-lists and rotation.
    pub fn issue(params: IssueApiKeyParams) -> Self {
        let allowed_ips = if params.allowed_ips.is_empty() {
            vec!["*".to_string()]
        } else {
            params.allowed_ips
        };
        let allowed_origins = if params.allowed_origins.is_empty() {
            vec!["*".to_string()]
        } else {
            params.allowed_origins
        };

        Self {
            id: None,
            key_id: params.key_id,
            key_value: params.masked_preview,
            key_hash: params.key_hash,
            client_id: params.client_id,
            name: params.name,
            description: params.description,
            environment: params.environment.unwrap_or_else(default_environment),
            permissions: ApiKeyPermissions {
                can_ingest: params.can_ingest,
                can_read_analytics: params.can_read_analytics,
                allowed_services: vec![],
            },
            security: ApiKeySecurity {
                allowed_ips,
                allowed_origins,
                last_rotated: Some(Utc::now()),
                rotation_warning_days: params
                    .rotation_warning_days
                    .unwrap_or_else(default_rotation_warning_days),
            },
            is_active: true,
            expires_at: params.expires_at,
            audit: AuditMetadata::created_by(params.created_by),
        }
    }

    /// Resolve an expiration timestamp from duration minutes (>=10 years means no expiry),
    /// explicit timestamp, or default 30-day validity.
    pub fn resolve_expiry(
        expires_in_minutes: Option<i64>,
        explicit_expires_at: Option<DateTime<Utc>>,
    ) -> Option<DateTime<Utc>> {
        if let Some(mins) = expires_in_minutes {
            if mins >= 5_256_000 {
                None
            } else {
                Some(Utc::now() + Duration::minutes(mins))
            }
        } else if let Some(dt) = explicit_expires_at {
            Some(dt)
        } else {
            Some(Utc::now() + Duration::days(30))
        }
    }

    /// Apply a partial update patch cleanly inside the domain aggregate.
    pub fn apply_update(&mut self, patch: &ApiKeyUpdate) {
        if let Some(ref name) = patch.name {
            self.name = name.clone();
        }
        if let Some(ref description) = patch.description {
            self.description = Some(description.clone());
        }
        if let Some(ref environment) = patch.environment {
            self.environment = environment.clone();
        }
        if let Some(ref key_value) = patch.key_value {
            self.key_value = key_value.clone();
        }
        if let Some(ref key_hash) = patch.key_hash {
            self.key_hash = key_hash.clone();
        }
        if let Some(is_active) = patch.is_active {
            self.is_active = is_active;
        }
        if let Some(can_ingest) = patch.can_ingest {
            self.permissions.can_ingest = can_ingest;
        }
        if let Some(can_read) = patch.can_read_analytics {
            self.permissions.can_read_analytics = can_read;
        }
        if let Some(ref ips) = patch.allowed_ips {
            self.security.allowed_ips = ips.clone();
        }
        if let Some(ref origins) = patch.allowed_origins {
            self.security.allowed_origins = origins.clone();
        }
        if let Some(rotated) = patch.last_rotated {
            self.security.last_rotated = Some(rotated);
        }
        if let Some(warn_days) = patch.rotation_warning_days {
            self.security.rotation_warning_days = warn_days;
        }
        if let Some(expires_opt) = patch.expires_at {
            self.expires_at = expires_opt;
        }
    }

    /// Rotate the key's secret hash and masked preview while recording the rotation timestamp.
    pub fn rotate(&mut self, new_masked_preview: String, new_hash: ApiKeyHash) {
        self.key_value = new_masked_preview;
        self.key_hash = new_hash;
        self.security.last_rotated = Some(Utc::now());
    }

    pub fn is_expired(&self) -> bool {
        match self.expires_at {
            Some(expires) => Utc::now() > expires,
            None => false,
        }
    }

    pub fn needs_rotation_warning(&self) -> bool {
        let Some(last_rotated) = self.security.last_rotated else {
            return false;
        };
        let warn_after = Duration::days(self.security.rotation_warning_days as i64);
        Utc::now() - last_rotated >= warn_after
    }

    pub fn belongs_to(&self, client_id: &ClientId) -> bool {
        &self.client_id == client_id
    }

    pub fn mask_key_value(&self) -> String {
        Self::mask_str(&self.key_value)
    }

    pub fn mask_str(key: &str) -> String {
        if let Some(prefix_rest) = key.strip_prefix("sm_key_") {
            if prefix_rest.len() >= 8 {
                let first4 = &prefix_rest[..4];
                let last4 = &prefix_rest[prefix_rest.len() - 4..];
                let mask_len = prefix_rest.len().saturating_sub(8);
                return format!("sm_key_{}{}{}", first4, "*".repeat(mask_len), last4);
            }
        }

        if key.len() > 8 {
            let start = &key[..4];
            let end = &key[key.len() - 4..];
            let mask_len = key.len().saturating_sub(8);
            format!("{}{}{}", start, "*".repeat(mask_len), end)
        } else {
            "sm_key_********************".to_string()
        }
    }

    pub fn to_masked(mut self) -> Self {
        self.key_value = self.mask_key_value();
        self
    }

    pub fn with_plaintext_secret(mut self, raw_secret: String) -> Self {
        self.key_value = raw_secret;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_api_key(expires_at: Option<DateTime<Utc>>) -> ApiKey {
        ApiKey {
            id: None,
            key_id: KeyId::new("test_key_1"),
            key_value: "sm_key_1234****************1234".to_string(),
            key_hash: ApiKeyHash::new("hash"),
            client_id: ClientId::new("client_1"),
            name: "Test Key".to_string(),
            description: None,
            environment: "development".to_string(),
            permissions: ApiKeyPermissions::default(),
            security: ApiKeySecurity::default(),
            is_active: true,
            expires_at,
            audit: AuditMetadata::default(),
        }
    }

    #[test]
    fn test_api_key_not_expired_when_expires_at_is_none() {
        let key = sample_api_key(None);
        assert!(!key.is_expired());
    }

    #[test]
    fn test_api_key_not_expired_when_expires_at_in_future() {
        let future_time = Utc::now() + Duration::hours(24);
        let key = sample_api_key(Some(future_time));
        assert!(!key.is_expired());
    }

    #[test]
    fn test_api_key_is_expired_when_expires_at_in_past() {
        let past_time = Utc::now() - Duration::hours(1);
        let key = sample_api_key(Some(past_time));
        assert!(key.is_expired());
    }

    #[test]
    fn authorize_ingest_enforces_ip_and_active_flags() {
        let mut record = ApiKeyAccessRecord {
            client_id: ClientId::new("c1"),
            key_id: KeyId::new("k1"),
            key_hash: ApiKeyHash::new("h1"),
            permissions: ApiKeyPermissions {
                can_ingest: true,
                ..Default::default()
            },
            security: ApiKeySecurity {
                allowed_ips: vec!["192.168.1.0/24".into()],
                allowed_origins: vec!["https://app.example.com".into()],
                ..Default::default()
            },
            is_active: true,
            expires_at: None,
            client_active: true,
        };

        assert!(record
            .authorize_ingest("192.168.1.42", Some("https://app.example.com"))
            .is_ok());
        assert!(record
            .authorize_ingest("10.0.0.1", Some("https://app.example.com"))
            .is_err());
        assert!(record
            .authorize_ingest("192.168.1.42", Some("https://evil.com"))
            .is_err());

        record.is_active = false;
        assert!(record.authorize_ingest("192.168.1.42", None).is_err());
    }

    #[test]
    fn issue_apply_update_and_rotate_encapsulate_lifecycle() {
        let mut key = ApiKey::issue(IssueApiKeyParams {
            key_id: KeyId::new("kid-1"),
            masked_preview: "sm_key_aaaa****bbbb".into(),
            key_hash: ApiKeyHash::new("hash-1"),
            client_id: ClientId::new("client-1"),
            name: "Initial".into(),
            description: None,
            environment: None,
            allowed_ips: vec![],
            allowed_origins: vec![],
            can_ingest: true,
            can_read_analytics: false,
            expires_at: None,
            rotation_warning_days: None,
            created_by: UserId::new("user-1"),
        });

        assert_eq!(key.environment, "production");
        assert_eq!(key.security.allowed_ips, vec!["*"]);
        assert_eq!(key.security.allowed_origins, vec!["*"]);
        assert!(key.is_active);
        assert_eq!(key.audit.created_by, Some(UserId::new("user-1")));

        let patch = ApiKeyUpdate {
            name: Some("Updated".into()),
            can_read_analytics: Some(true),
            is_active: Some(false),
            ..Default::default()
        };
        key.apply_update(&patch);
        assert_eq!(key.name, "Updated");
        assert!(key.permissions.can_read_analytics);
        assert!(!key.is_active);

        key.rotate("sm_key_cccc****dddd".into(), ApiKeyHash::new("hash-2"));
        assert_eq!(key.key_value, "sm_key_cccc****dddd");
        assert_eq!(key.key_hash, ApiKeyHash::new("hash-2"));
    }
}
