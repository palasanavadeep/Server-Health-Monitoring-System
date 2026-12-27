use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use domain::entities::{ApiKey, ApiKeyUpdate, IssueApiKeyParams};
use domain::{AuthPrincipal, ClientId, DomainError, KeyId};

use crate::cache::in_memory::hash_api_key;
use crate::cache::ApiKeyCache;
use crate::dto::request::client::{CreateApiKeyRequest, RotateApiKeyRequest, UpdateApiKeyRequest};
use crate::dto::response::client::ApiKeyResponse;
use crate::repositories::{ApiKeyRepository, ClientRepository};

/// Manages API key issuance, rotation, updates, revocation, and distributed cache eviction.
pub struct ApiKeyService {
    client_repository: Arc<dyn ClientRepository>,
    api_key_repository: Arc<dyn ApiKeyRepository>,
    api_key_cache: Arc<dyn ApiKeyCache>,
}

impl ApiKeyService {
    pub fn new(
        client_repository: Arc<dyn ClientRepository>,
        api_key_repository: Arc<dyn ApiKeyRepository>,
        api_key_cache: Arc<dyn ApiKeyCache>,
    ) -> Self {
        Self {
            client_repository,
            api_key_repository,
            api_key_cache,
        }
    }

    fn generate_secret_key() -> String {
        let mut bytes = [0u8; 20];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut bytes);
        format!("sm_key_{}", hex::encode(bytes))
    }

    async fn invalidate_key_cache(&self, key: &ApiKey) {
        self.api_key_cache.invalidate_by_key_id(&key.key_id).await;
        if !key.key_hash.is_empty() {
            self.api_key_cache
                .invalidate_by_key_hash(&key.key_hash)
                .await;
        }
    }

    async fn require_managed_key(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        key_id: &KeyId,
    ) -> Result<ApiKey, DomainError> {
        principal.require_client_admin(client_id)?;

        let api_key = self
            .api_key_repository
            .find_by_key_id(key_id)
            .await?
            .ok_or_else(|| DomainError::not_found("API key not found"))?;

        if !api_key.belongs_to(client_id) {
            return Err(DomainError::bad_request(
                "API key does not belong to this client",
            ));
        }

        Ok(api_key)
    }

    pub async fn create_api_key(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        req: CreateApiKeyRequest,
    ) -> Result<ApiKeyResponse, DomainError> {
        self.client_repository
            .find_by_id(client_id)
            .await?
            .ok_or_else(|| DomainError::not_found("Client not found"))?;

        principal.require_client_admin(client_id)?;

        let raw_secret = Self::generate_secret_key();
        let key_hash = hash_api_key(&raw_secret);
        let masked_preview = ApiKey::mask_str(&raw_secret);
        let expires_at = ApiKey::resolve_expiry(req.expires_in_minutes, req.expires_at);

        let api_key = ApiKey::issue(IssueApiKeyParams {
            key_id: KeyId::new(Uuid::new_v4().to_string()),
            masked_preview,
            key_hash,
            client_id: client_id.clone(),
            name: req.name,
            description: req.description,
            environment: req.environment,
            allowed_ips: req.allowed_ips,
            allowed_origins: req.allowed_origins,
            can_ingest: req.can_ingest,
            can_read_analytics: req.can_read,
            expires_at,
            rotation_warning_days: req.rotation_warning_days,
            created_by: principal.user_id.clone(),
        });

        let stored = self.api_key_repository.create(api_key).await?;
        Ok(stored.with_plaintext_secret(raw_secret).into())
    }

    pub async fn get_client_api_keys(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
    ) -> Result<Vec<ApiKeyResponse>, DomainError> {
        principal.require_client_access(client_id)?;
        let keys = self.api_key_repository.find_by_client_id(client_id).await?;
        Ok(keys.into_iter().map(|k| k.to_masked().into()).collect())
    }

    pub async fn update_api_key(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        key_id: &KeyId,
        req: UpdateApiKeyRequest,
    ) -> Result<Option<ApiKeyResponse>, DomainError> {
        let existing = self
            .require_managed_key(principal, client_id, key_id)
            .await?;

        let expires_at = if req.expires_in_minutes.is_some() || req.expires_at.is_some() {
            Some(ApiKey::resolve_expiry(
                req.expires_in_minutes,
                req.expires_at,
            ))
        } else {
            None
        };

        let updates = ApiKeyUpdate {
            name: req.name,
            description: req.description,
            environment: req.environment,
            allowed_ips: req.allowed_ips,
            allowed_origins: req.allowed_origins,
            can_ingest: req.can_ingest,
            can_read_analytics: req.can_read,
            expires_at,
            rotation_warning_days: req.rotation_warning_days,
            ..Default::default()
        };

        let updated = self
            .api_key_repository
            .update_by_key_id(&existing.key_id, updates)
            .await?;
        self.invalidate_key_cache(&existing).await;

        Ok(updated.map(|k| k.to_masked().into()))
    }

    pub async fn delete_api_key(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        key_id: &KeyId,
    ) -> Result<bool, DomainError> {
        let existing = self
            .require_managed_key(principal, client_id, key_id)
            .await?;
        let deleted = self
            .api_key_repository
            .delete_by_key_id(&existing.key_id)
            .await?;
        self.invalidate_key_cache(&existing).await;
        Ok(deleted)
    }

    pub async fn toggle_api_key_status(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        key_id: &KeyId,
        is_active: bool,
    ) -> Result<Option<ApiKeyResponse>, DomainError> {
        let existing = self
            .require_managed_key(principal, client_id, key_id)
            .await?;
        let updates = ApiKeyUpdate {
            is_active: Some(is_active),
            ..Default::default()
        };
        let updated = self
            .api_key_repository
            .update_by_key_id(&existing.key_id, updates)
            .await?;
        self.invalidate_key_cache(&existing).await;
        Ok(updated.map(|k| k.to_masked().into()))
    }

    pub async fn rotate_api_key(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        key_id: &KeyId,
        _req: RotateApiKeyRequest,
    ) -> Result<Option<ApiKeyResponse>, DomainError> {
        let existing = self
            .require_managed_key(principal, client_id, key_id)
            .await?;

        let raw_secret = Self::generate_secret_key();
        let new_hash = hash_api_key(&raw_secret);
        let masked_preview = ApiKey::mask_str(&raw_secret);

        let updates = ApiKeyUpdate {
            key_value: Some(masked_preview),
            key_hash: Some(new_hash),
            last_rotated: Some(Utc::now()),
            ..Default::default()
        };

        let updated = self
            .api_key_repository
            .update_by_key_id(&existing.key_id, updates)
            .await?;
        self.invalidate_key_cache(&existing).await;

        Ok(updated.map(|k| k.with_plaintext_secret(raw_secret).into()))
    }

    pub async fn get_api_key_details(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        key_id: &KeyId,
    ) -> Result<ApiKeyResponse, DomainError> {
        let key = self
            .require_managed_key(principal, client_id, key_id)
            .await?;
        Ok(key.to_masked().into())
    }
}
