use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use domain::api_key::{ApiKey, ApiKeyPermissions, ApiKeySecurity};
use domain::client::Client;
use domain::role::{self, Role};
use domain::tenant_config::TenantConfig;
use domain::updates::ApiKeyUpdate;
use domain::user::{User, UserPermissions};
use domain::DomainError;

use crate::dto::request::client::{
    CreateApiKeyRequest, CreateClientRequest, CreateClientUserRequest, RotateApiKeyRequest,
    UpdateApiKeyRequest,
};
use crate::dto::response::auth::UserResponse;
use crate::ports::cache::ApiKeyCachePort;
use crate::ports::control_plane::{ApiKeyRepository, ClientRepository, UserRepository};

pub struct ClientService {
    client_repository: Arc<dyn ClientRepository>,
    api_key_repository: Arc<dyn ApiKeyRepository>,
    user_repository: Arc<dyn UserRepository>,
    api_key_cache: Arc<dyn ApiKeyCachePort>,
}

impl ClientService {
    pub fn new(
        client_repository: Arc<dyn ClientRepository>,
        api_key_repository: Arc<dyn ApiKeyRepository>,
        user_repository: Arc<dyn UserRepository>,
        api_key_cache: Arc<dyn ApiKeyCachePort>,
    ) -> Self {
        Self {
            client_repository,
            api_key_repository,
            user_repository,
            api_key_cache,
        }
    }

    fn generate_slug(name: &str) -> String {
        name.to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<&str>>()
            .join("-")
    }

    fn generate_api_key() -> String {
        let mut bytes = [0u8; 20];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut bytes);
        format!("sm_key_{}", hex::encode(bytes))
    }

    fn can_user_access_client(
        user_role: &str,
        user_client_id: Option<&str>,
        client_id: &str,
    ) -> bool {
        if user_role == Role::SuperAdmin.as_str() {
            return true;
        }
        matches!(user_client_id, Some(ucid) if ucid == client_id)
    }

    async fn validate_api_key_access(
        &self,
        client_id: &str,
        key_id: &str,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<ApiKey, DomainError> {
        if !Self::can_user_access_client(user_role, user_client_id, client_id) {
            return Err(DomainError::forbidden("Access denied"));
        }

        if user_role != Role::SuperAdmin.as_str() && user_role != Role::ClientAdmin.as_str() {
            return Err(DomainError::forbidden(
                "Access denied - Insufficient permissions to manage API keys",
            ));
        }

        let api_key = self
            .api_key_repository
            .find_by_key_id(key_id)
            .await?
            .ok_or_else(|| DomainError::not_found("API key not found"))?;

        if api_key.client_id != client_id {
            return Err(DomainError::bad_request(
                "API key does not belong to this client",
            ));
        }

        Ok(api_key)
    }

    pub async fn create_client(
        &self,
        req: CreateClientRequest,
        admin_user_id: &str,
    ) -> Result<Client, DomainError> {
        let slug = Self::generate_slug(&req.name);

        if self.client_repository.find_by_slug(&slug).await?.is_some() {
            return Err(DomainError::bad_request(format!(
                "Client with slug {} already exists",
                slug
            )));
        }

        let client = Client {
            id: None,
            name: req.name,
            slug,
            email: req.email,
            description: req.description,
            website: req.website,
            is_active: true,
            created_by: Some(admin_user_id.to_string()),
            created_at: None,
            updated_at: None,
        };

        self.client_repository
            .create_with_default_config(client, TenantConfig::default())
            .await
    }

    pub async fn get_all_clients(&self, user_role: &str) -> Result<Vec<Client>, DomainError> {
        if user_role != Role::SuperAdmin.as_str() {
            return Err(DomainError::forbidden(
                "Access denied: Super admin access required",
            ));
        }
        self.client_repository.find_all().await
    }

    pub async fn create_client_user(
        &self,
        client_id: &str,
        req: CreateClientUserRequest,
        admin_role: &str,
        admin_client_id: Option<&str>,
    ) -> Result<UserResponse, DomainError> {
        self.client_repository
            .find_by_id(client_id)
            .await?
            .ok_or_else(|| DomainError::not_found("Client not found"))?;

        if !Self::can_user_access_client(admin_role, admin_client_id, client_id) {
            return Err(DomainError::forbidden("Access denied"));
        }

        let role_str = req.role.as_deref().unwrap_or(Role::ClientViewer.as_str());
        if !role::is_valid_client_role(role_str) {
            return Err(DomainError::bad_request("Invalid role for client user"));
        }

        let parsed_role: Role = role_str
            .parse()
            .map_err(|_| DomainError::bad_request("Invalid role"))?;

        let permissions = if parsed_role == Role::ClientAdmin {
            UserPermissions {
                can_create_api_keys: true,
                can_manage_users: true,
                can_view_analytics: true,
                can_export_data: true,
            }
        } else {
            UserPermissions::default()
        };

        let user = User {
            id: None,
            username: req.username,
            email: req.email,
            password: Some(req.password),
            role: parsed_role,
            client_id: Some(client_id.to_string()),
            permissions: Some(permissions),
            is_active: true,
            last_login: None,
            created_at: None,
            updated_at: None,
        };

        let created = self.user_repository.create(user).await?;
        Ok(created.into())
    }

    pub async fn get_client_users(
        &self,
        client_id: &str,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<Vec<UserResponse>, DomainError> {
        if !Self::can_user_access_client(user_role, user_client_id, client_id) {
            return Err(DomainError::forbidden(
                "Access denied - You can only view users for your own client organization",
            ));
        }

        self.client_repository
            .find_by_id(client_id)
            .await?
            .ok_or_else(|| DomainError::not_found("Client not found"))?;

        let users = self.user_repository.find_by_client_id(client_id).await?;
        Ok(users.into_iter().map(Into::into).collect())
    }

    pub async fn create_api_key(
        &self,
        client_id: &str,
        req: CreateApiKeyRequest,
        user_role: &str,
        user_client_id: Option<&str>,
        user_id: &str,
    ) -> Result<ApiKey, DomainError> {
        self.client_repository
            .find_by_id(client_id)
            .await?
            .ok_or_else(|| DomainError::not_found("Client not found"))?;

        if !Self::can_user_access_client(user_role, user_client_id, client_id) {
            return Err(DomainError::forbidden("Access denied"));
        }

        if user_role != Role::SuperAdmin.as_str() && user_role != Role::ClientAdmin.as_str() {
            return Err(DomainError::forbidden(
                "Access denied - Only Super Admin and Client Admin can create API keys",
            ));
        }

        let allowed_ips = if req.allowed_ips.is_empty() {
            vec!["*".to_string()]
        } else {
            req.allowed_ips
        };

        let allowed_origins = if req.allowed_origins.is_empty() {
            vec!["*".to_string()]
        } else {
            req.allowed_origins
        };

        let expires_at = if let Some(mins) = req.expires_in_minutes {
            if mins >= 5_256_000 {
                None
            } else {
                Some(Utc::now() + chrono::Duration::minutes(mins))
            }
        } else if let Some(dt) = req.expires_at {
            Some(dt)
        } else {
            Some(Utc::now() + chrono::Duration::days(30))
        };

        let api_key = ApiKey {
            id: None,
            key_id: Uuid::new_v4().to_string(),
            key_value: Self::generate_api_key(),
            client_id: client_id.to_string(),
            name: req.name,
            description: req.description,
            environment: req.environment.unwrap_or_else(|| "production".to_string()),
            permissions: ApiKeyPermissions {
                can_ingest: req.can_ingest,
                can_read_analytics: req.can_read,
                allowed_services: vec![],
            },
            security: ApiKeySecurity {
                allowed_i_ps: allowed_ips,
                allowed_origins,
                last_rotated: Some(Utc::now()),
                rotation_warning_days: req.rotation_warning_days.unwrap_or(30),
            },
            is_active: true,
            created_by: Some(user_id.to_string()),
            expires_at,
            created_at: None,
            updated_at: None,
        };

        self.api_key_repository.create(api_key).await
    }

    pub async fn get_client_api_keys(
        &self,
        client_id: &str,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<Vec<ApiKey>, DomainError> {
        if !Self::can_user_access_client(user_role, user_client_id, client_id) {
            return Err(DomainError::forbidden("Access denied to this client"));
        }
        let keys = self.api_key_repository.find_by_client_id(client_id).await?;
        Ok(keys.into_iter().map(|k| k.to_masked()).collect())
    }

    pub async fn get_client_by_api_key(
        &self,
        api_key_value: &str,
    ) -> Result<Option<(Client, ApiKey)>, DomainError> {
        let result = self
            .api_key_repository
            .find_by_key_value(api_key_value, false)
            .await?;

        Ok(result.map(|(key, client)| (client, key)))
    }

    pub async fn update_api_key(
        &self,
        client_id: &str,
        key_id: &str,
        req: UpdateApiKeyRequest,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<Option<ApiKey>, DomainError> {
        let existing = self
            .validate_api_key_access(client_id, key_id, user_role, user_client_id)
            .await?;

        let expires_at = if let Some(mins) = req.expires_in_minutes {
            if mins >= 5_256_000 {
                Some(None)
            } else {
                Some(Some(Utc::now() + chrono::Duration::minutes(mins)))
            }
        } else {
            req.expires_at.map(Some)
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
        self.api_key_cache.invalidate_by_key_id(&existing.key_id).await;
        self.api_key_cache
            .invalidate_by_raw_key(&existing.key_value)
            .await;

        Ok(updated.map(|k| k.to_masked()))
    }

    pub async fn delete_api_key(
        &self,
        client_id: &str,
        key_id: &str,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<bool, DomainError> {
        let existing = self
            .validate_api_key_access(client_id, key_id, user_role, user_client_id)
            .await?;
        let deleted = self
            .api_key_repository
            .delete_by_key_id(&existing.key_id)
            .await?;
        self.api_key_cache.invalidate_by_key_id(&existing.key_id).await;
        self.api_key_cache
            .invalidate_by_raw_key(&existing.key_value)
            .await;
        Ok(deleted)
    }

    pub async fn toggle_api_key_status(
        &self,
        client_id: &str,
        key_id: &str,
        is_active: bool,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<Option<ApiKey>, DomainError> {
        let existing = self
            .validate_api_key_access(client_id, key_id, user_role, user_client_id)
            .await?;
        let updates = ApiKeyUpdate {
            is_active: Some(is_active),
            ..Default::default()
        };
        let updated = self
            .api_key_repository
            .update_by_key_id(&existing.key_id, updates)
            .await?;
        self.api_key_cache.invalidate_by_key_id(&existing.key_id).await;
        self.api_key_cache
            .invalidate_by_raw_key(&existing.key_value)
            .await;
        Ok(updated.map(|k| k.to_masked()))
    }

    pub async fn rotate_api_key(
        &self,
        client_id: &str,
        key_id: &str,
        _req: RotateApiKeyRequest,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<Option<ApiKey>, DomainError> {
        let existing = self
            .validate_api_key_access(client_id, key_id, user_role, user_client_id)
            .await?;

        let new_key_value = Self::generate_api_key();
        let updates = ApiKeyUpdate {
            key_value: Some(new_key_value),
            last_rotated: Some(Utc::now()),
            ..Default::default()
        };

        let updated = self
            .api_key_repository
            .update_by_key_id(&existing.key_id, updates)
            .await?;
        self.api_key_cache.invalidate_by_key_id(&existing.key_id).await;
        self.api_key_cache
            .invalidate_by_raw_key(&existing.key_value)
            .await;
        Ok(updated)
    }

    pub async fn get_api_key_details(
        &self,
        client_id: &str,
        key_id: &str,
        user_role: &str,
        user_client_id: Option<&str>,
    ) -> Result<ApiKey, DomainError> {
        let key = self
            .validate_api_key_access(client_id, key_id, user_role, user_client_id)
            .await?;
        Ok(key.to_masked())
    }
}
