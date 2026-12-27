use std::sync::Arc;

use chrono::{Duration, Utc};
use jsonwebtoken::{encode, EncodingKey, Header};

use domain::entities::{User, UserProfileUpdate};
use domain::security::Role;
use domain::{AuthPrincipal, DomainError, UserId};

use crate::config::{JwtConfig, PasswordPolicyConfig};
use crate::dto::response::auth::UserResponse;
use crate::repositories::UserRepository;
use crate::security::password::PasswordPolicyValidator;
use crate::security::{JwtClaims, PasswordHasher};

pub struct AuthService {
    user_repository: Arc<dyn UserRepository>,
    password_hasher: Arc<dyn PasswordHasher>,
    jwt_config: JwtConfig,
    password_policy: PasswordPolicyConfig,
}

impl AuthService {
    pub fn new(
        user_repository: Arc<dyn UserRepository>,
        password_hasher: Arc<dyn PasswordHasher>,
        jwt_config: JwtConfig,
        password_policy: PasswordPolicyConfig,
    ) -> Self {
        Self {
            user_repository,
            password_hasher,
            jwt_config,
            password_policy,
        }
    }

    #[tracing::instrument(skip(self, password), fields(email = %email))]
    pub async fn onboard_super_admin(
        &self,
        username: &str,
        email: &str,
        password: &str,
    ) -> Result<UserResponse, DomainError> {
        let count = self.user_repository.count_all().await?;
        if count > 0 {
            return Err(DomainError::bad_request("Super admin already exists"));
        }

        let validation = PasswordPolicyValidator::validate(password, &self.password_policy);
        if !validation.success {
            return Err(DomainError::bad_request(validation.errors.join(", ")));
        }

        let password_hash = self.password_hasher.hash_password(password).await?;
        let user = User::new(username, email, password_hash, Role::SuperAdmin, None);
        let created = self.user_repository.create(user).await?;
        Ok(created.into())
    }

    #[tracing::instrument(skip(self, password), fields(email = %email, role = %role))]
    pub async fn register(
        &self,
        principal: &AuthPrincipal,
        username: &str,
        email: &str,
        password: &str,
        role: &str,
    ) -> Result<UserResponse, DomainError> {
        principal.require_super_admin()?;

        let validation = PasswordPolicyValidator::validate(password, &self.password_policy);
        if !validation.success {
            return Err(DomainError::bad_request(validation.errors.join(", ")));
        }

        if self.user_repository.find_by_email(email).await?.is_some() {
            return Err(DomainError::conflict("User with this email already exists"));
        }

        let parsed_role: Role = role
            .parse()
            .map_err(|_| DomainError::bad_request("Invalid role"))?;

        let password_hash = self.password_hasher.hash_password(password).await?;
        let user = User::new(username, email, password_hash, parsed_role, None);
        let created = self.user_repository.create(user).await?;
        Ok(created.into())
    }

    #[tracing::instrument(skip(self, password), fields(email = %email))]
    pub async fn login(
        &self,
        email: &str,
        password: &str,
    ) -> Result<(UserResponse, String), DomainError> {
        let user = self
            .user_repository
            .find_by_email(email)
            .await?
            .ok_or_else(|| DomainError::unauthorized("Invalid credentials"))?;

        user.verify_active()?;

        let stored_hash = user
            .password_hash
            .as_ref()
            .ok_or_else(|| DomainError::internal("No password hash stored"))?;

        let is_valid = self
            .password_hasher
            .verify_password(password, stored_hash)
            .await?;

        if !is_valid {
            return Err(DomainError::unauthorized("Invalid credentials"));
        }

        let user_id = user.id.clone().unwrap_or_default();
        self.user_repository.update_last_login(&user_id).await?;

        let token = self.generate_token(&user)?;
        Ok((user.into(), token))
    }

    pub async fn get_profile(&self, user_id: &UserId) -> Result<UserResponse, DomainError> {
        let user = self
            .user_repository
            .find_by_id(user_id)
            .await?
            .ok_or_else(|| DomainError::not_found("User not found"))?;
        Ok(user.into())
    }

    pub async fn update_profile(
        &self,
        user_id: &UserId,
        updates: UserProfileUpdate,
    ) -> Result<UserResponse, DomainError> {
        if updates.is_empty() {
            return Err(DomainError::bad_request("No valid fields to update"));
        }

        let user = self
            .user_repository
            .update_profile(user_id, updates)
            .await?
            .ok_or_else(|| DomainError::not_found("User not found"))?;

        Ok(user.into())
    }

    pub async fn deactivate_user(
        &self,
        principal: &AuthPrincipal,
        target_user_id: &UserId,
    ) -> Result<UserResponse, DomainError> {
        let target_user = self
            .user_repository
            .find_by_id(target_user_id)
            .await?
            .ok_or_else(|| DomainError::not_found("User not found"))?;

        if !principal.can_manage_user(&target_user) {
            return Err(DomainError::forbidden(
                "Access denied - Only super_admin, client_admin of the organization, or the user themselves can deactivate this account",
            ));
        }

        let updated = self
            .user_repository
            .deactivate(target_user_id)
            .await?
            .ok_or_else(|| DomainError::not_found("User not found"))?;

        Ok(updated.into())
    }

    pub async fn activate_user(
        &self,
        principal: &AuthPrincipal,
        target_user_id: &UserId,
    ) -> Result<UserResponse, DomainError> {
        let target_user = self
            .user_repository
            .find_by_id(target_user_id)
            .await?
            .ok_or_else(|| DomainError::not_found("User not found"))?;

        if !principal.can_manage_user(&target_user) {
            return Err(DomainError::forbidden(
                "Access denied - Only super_admin, client_admin of the organization, or the user themselves can activate this account",
            ));
        }

        let updated = self
            .user_repository
            .activate(target_user_id)
            .await?
            .ok_or_else(|| DomainError::not_found("User not found"))?;

        Ok(updated.into())
    }

    fn generate_token(&self, user: &User) -> Result<String, DomainError> {
        let user_id = user.id.clone().unwrap_or_default();
        let now = Utc::now();
        let expires_in = Self::parse_expires_in(&self.jwt_config.expires_in);
        let exp = now + expires_in;

        let claims = JwtClaims {
            user_id,
            email: user.email.clone(),
            username: user.username.clone(),
            role: user.role,
            client_id: user.client_id.clone(),
            is_super_admin: user.role.is_super_admin(),
            can_view_analytics: user.can_view_analytics(),
            iat: now.timestamp(),
            exp: exp.timestamp(),
        };

        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.jwt_config.secret.as_bytes()),
        )
        .map_err(|e| DomainError::internal(format!("JWT encode failed: {e}")))
    }

    fn parse_expires_in(expires_in: &str) -> Duration {
        if let Some(hours) = expires_in.strip_suffix('h').and_then(|v| v.parse::<i64>().ok()) {
            return Duration::hours(hours);
        }
        if let Some(days) = expires_in.strip_suffix('d').and_then(|v| v.parse::<i64>().ok()) {
            return Duration::days(days);
        }
        if let Some(mins) = expires_in.strip_suffix('m').and_then(|v| v.parse::<i64>().ok()) {
            return Duration::minutes(mins);
        }
        tracing::warn!(value = %expires_in, "Invalid JWT_EXPIRES_IN format; defaulting to 24h");
        Duration::hours(24)
    }
}
