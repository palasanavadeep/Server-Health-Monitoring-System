use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::security::role::Role;
use crate::shared::audit::{default_true, AuditMetadata};
use crate::shared::identifiers::{ClientId, PasswordHash, UserId};

/// Pure domain User entity.
#[derive(Debug, Clone)]
pub struct User {
    pub id: Option<UserId>,
    pub username: String,
    pub email: String,
    /// Cryptographic password hash; never exposed outside the auth service/repositories.
    pub password_hash: Option<PasswordHash>,
    pub role: Role,
    pub client_id: Option<ClientId>,
    pub permissions: Option<UserPermissions>,
    pub is_active: bool,
    pub last_login: Option<DateTime<Utc>>,
    pub audit: AuditMetadata,
}

/// Partial update fields for a user's profile.
#[derive(Debug, Default, Clone)]
pub struct UserProfileUpdate {
    pub username: Option<String>,
    pub email: Option<String>,
}

impl UserProfileUpdate {
    pub fn is_empty(&self) -> bool {
        self.username.is_none() && self.email.is_none()
    }
}

impl User {
    pub fn new(
        username: impl Into<String>,
        email: impl Into<String>,
        password_hash: PasswordHash,
        role: Role,
        client_id: Option<ClientId>,
    ) -> Self {
        let permissions = if role.is_client_role() {
            Some(UserPermissions::for_role(role))
        } else {
            None
        };

        Self {
            id: None,
            username: username.into(),
            email: email.into(),
            password_hash: Some(password_hash),
            role,
            client_id,
            permissions,
            is_active: true,
            last_login: None,
            audit: AuditMetadata::default(),
        }
    }

    pub fn verify_active(&self) -> Result<(), DomainError> {
        if self.is_active {
            Ok(())
        } else {
            Err(DomainError::forbidden("Account is deactivated"))
        }
    }

    pub fn can_view_analytics(&self) -> bool {
        self.role.is_super_admin()
            || self
                .permissions
                .as_ref()
                .map_or(false, |p| p.can_view_analytics)
    }
}

/// Granular permissions for client-scoped users.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPermissions {
    #[serde(default)]
    pub can_create_api_keys: bool,
    #[serde(default)]
    pub can_manage_users: bool,
    #[serde(default = "default_true")]
    pub can_view_analytics: bool,
    #[serde(default)]
    pub can_export_data: bool,
}

impl UserPermissions {
    pub fn for_role(role: Role) -> Self {
        match role {
            Role::SuperAdmin | Role::ClientAdmin => Self {
                can_create_api_keys: true,
                can_manage_users: true,
                can_view_analytics: true,
                can_export_data: true,
            },
            Role::ClientViewer => Self::default(),
        }
    }
}

impl Default for UserPermissions {
    fn default() -> Self {
        Self {
            can_create_api_keys: false,
            can_manage_users: false,
            can_view_analytics: true,
            can_export_data: false,
        }
    }
}
