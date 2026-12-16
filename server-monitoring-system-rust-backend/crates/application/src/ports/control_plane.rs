use async_trait::async_trait;
use domain::api_key::ApiKey;
use domain::client::Client;
use domain::tenant_config::{TenantConfig, TenantConfigUpdate};
use domain::updates::{ApiKeyUpdate, UserProfileUpdate};
use domain::user::User;
use domain::DomainError;

#[async_trait]
pub trait UserRepository: Send + Sync {
    async fn create(&self, user: User) -> Result<User, DomainError>;
    async fn find_by_email(&self, email: &str) -> Result<Option<User>, DomainError>;
    async fn find_by_id(&self, user_id: &str) -> Result<Option<User>, DomainError>;
    async fn find_by_username(&self, username: &str) -> Result<Option<User>, DomainError>;
    async fn find_by_client_id(&self, client_id: &str) -> Result<Vec<User>, DomainError>;
    async fn update_profile(
        &self,
        user_id: &str,
        updates: UserProfileUpdate,
    ) -> Result<Option<User>, DomainError>;
    async fn deactivate(&self, user_id: &str) -> Result<Option<User>, DomainError>;
    async fn activate(&self, user_id: &str) -> Result<Option<User>, DomainError>;
    async fn update_last_login(&self, user_id: &str) -> Result<(), DomainError>;
    async fn count_all(&self) -> Result<u64, DomainError>;
}

#[async_trait]
pub trait ClientRepository: Send + Sync {
    /// Create a client and atomically provision its default `TenantConfig`.
    async fn create_with_default_config(
        &self,
        client: Client,
        default_config: TenantConfig,
    ) -> Result<Client, DomainError>;
    async fn find_by_id(&self, client_id: &str) -> Result<Option<Client>, DomainError>;
    async fn find_by_slug(&self, slug: &str) -> Result<Option<Client>, DomainError>;
    async fn find_all(&self) -> Result<Vec<Client>, DomainError>;
}

#[async_trait]
pub trait ApiKeyRepository: Send + Sync {
    async fn create(&self, api_key: ApiKey) -> Result<ApiKey, DomainError>;
    async fn find_by_key_value(
        &self,
        key_value: &str,
        include_inactive: bool,
    ) -> Result<Option<(ApiKey, Client)>, DomainError>;
    async fn find_by_client_id(&self, client_id: &str) -> Result<Vec<ApiKey>, DomainError>;
    async fn find_by_key_id(&self, key_id: &str) -> Result<Option<ApiKey>, DomainError>;
    async fn update_by_key_id(
        &self,
        key_id: &str,
        update_data: ApiKeyUpdate,
    ) -> Result<Option<ApiKey>, DomainError>;
    async fn delete_by_key_id(&self, key_id: &str) -> Result<bool, DomainError>;
}

#[async_trait]
pub trait TenantConfigRepository: Send + Sync {
    async fn get(&self, client_id: &str) -> Result<Option<TenantConfig>, DomainError>;
    async fn upsert(&self, config: &TenantConfig) -> Result<(), DomainError>;
    async fn update(
        &self,
        client_id: &str,
        update: &TenantConfigUpdate,
    ) -> Result<(), DomainError>;
}
