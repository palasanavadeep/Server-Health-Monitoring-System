use std::sync::Arc;

use domain::config::TenantConfig;
use domain::entities::{Client, User};
use domain::security::{is_valid_client_role, Role};
use domain::{AuthPrincipal, ClientId, DomainError};

use crate::dto::request::client::{CreateClientRequest, CreateClientUserRequest};
use crate::dto::response::auth::UserResponse;
use crate::dto::response::client::ClientResponse;
use crate::repositories::{ClientRepository, UserRepository};
use crate::security::PasswordHasher;

/// Manages client tenant organizations and tenant-scoped user provisioning.
pub struct OrganizationService {
    client_repository: Arc<dyn ClientRepository>,
    user_repository: Arc<dyn UserRepository>,
    password_hasher: Arc<dyn PasswordHasher>,
}

impl OrganizationService {
    pub fn new(
        client_repository: Arc<dyn ClientRepository>,
        user_repository: Arc<dyn UserRepository>,
        password_hasher: Arc<dyn PasswordHasher>,
    ) -> Self {
        Self {
            client_repository,
            user_repository,
            password_hasher,
        }
    }

    pub async fn create_client(
        &self,
        principal: &AuthPrincipal,
        req: CreateClientRequest,
    ) -> Result<ClientResponse, DomainError> {
        principal.require_super_admin()?;

        let client = Client::register(
            req.name,
            req.email,
            req.description,
            req.website,
            principal.user_id.clone(),
        );

        if self.client_repository.find_by_slug(&client.slug).await?.is_some() {
            return Err(DomainError::bad_request(format!(
                "Client with slug {} already exists",
                client.slug
            )));
        }

        let created = self
            .client_repository
            .create_with_default_config(client, TenantConfig::default())
            .await?;
        Ok(created.into())
    }

    pub async fn get_all_clients(
        &self,
        principal: &AuthPrincipal,
    ) -> Result<Vec<ClientResponse>, DomainError> {
        principal.require_super_admin()?;
        let clients = self.client_repository.find_all().await?;
        Ok(clients.into_iter().map(Into::into).collect())
    }

    pub async fn create_client_user(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        req: CreateClientUserRequest,
    ) -> Result<UserResponse, DomainError> {
        self.client_repository
            .find_by_id(client_id)
            .await?
            .ok_or_else(|| DomainError::not_found("Client not found"))?;

        principal.require_client_access(client_id)?;

        let role_str = req.role.as_deref().unwrap_or(Role::ClientViewer.as_str());
        if !is_valid_client_role(role_str) {
            return Err(DomainError::bad_request("Invalid role for client user"));
        }

        let parsed_role: Role = role_str
            .parse()
            .map_err(|_| DomainError::bad_request("Invalid role"))?;

        let password_hash = self.password_hasher.hash_password(&req.password).await?;
        let user = User::new(
            req.username,
            req.email,
            password_hash,
            parsed_role,
            Some(client_id.clone()),
        );

        let created = self.user_repository.create(user).await?;
        Ok(created.into())
    }

    pub async fn get_client_users(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
    ) -> Result<Vec<UserResponse>, DomainError> {
        principal.require_client_access(client_id)?;

        self.client_repository
            .find_by_id(client_id)
            .await?
            .ok_or_else(|| DomainError::not_found("Client not found"))?;

        let users = self.user_repository.find_by_client_id(client_id).await?;
        Ok(users.into_iter().map(Into::into).collect())
    }
}
