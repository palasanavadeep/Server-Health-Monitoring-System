use crate::entities::user::User;
use crate::error::DomainError;
use crate::security::role::Role;
use crate::shared::identifiers::{ClientId, UserId};

/// Authenticated security principal encapsulating RBAC and tenant-isolation rules.
#[derive(Debug, Clone)]
pub struct AuthPrincipal {
    pub user_id: UserId,
    pub email: String,
    pub username: String,
    pub role: Role,
    pub client_id: Option<ClientId>,
    pub can_view_analytics: bool,
}

impl AuthPrincipal {
    pub fn is_super_admin(&self) -> bool {
        self.role.is_super_admin()
    }

    pub fn require_super_admin(&self) -> Result<(), DomainError> {
        if self.is_super_admin() {
            Ok(())
        } else {
            Err(DomainError::forbidden(
                "Access denied: Super admin access required",
            ))
        }
    }

    pub fn can_access_client(&self, target_client_id: &ClientId) -> bool {
        self.is_super_admin()
            || self
                .client_id
                .as_ref()
                .map_or(false, |cid| cid == target_client_id)
    }

    pub fn require_client_access(&self, target_client_id: &ClientId) -> Result<(), DomainError> {
        if self.can_access_client(target_client_id) {
            Ok(())
        } else {
            Err(DomainError::forbidden("Access denied"))
        }
    }

    pub fn require_client_admin(&self, target_client_id: &ClientId) -> Result<(), DomainError> {
        self.require_client_access(target_client_id)?;
        if matches!(self.role, Role::SuperAdmin | Role::ClientAdmin) {
            Ok(())
        } else {
            Err(DomainError::forbidden(
                "Only super admins and client admins can perform this action",
            ))
        }
    }

    pub fn require_own_client_id(&self) -> Result<&ClientId, DomainError> {
        self.client_id.as_ref().ok_or_else(|| {
            DomainError::forbidden("Logged-in user is not associated with any client organization")
        })
    }

    pub fn can_manage_user(&self, target: &User) -> bool {
        if self.is_super_admin() {
            return true;
        }
        if target.id.as_ref().map_or(false, |id| id == &self.user_id) {
            return true;
        }
        if self.role == Role::ClientAdmin && target.role != Role::SuperAdmin {
            if let (Some(caller_cid), Some(target_cid)) = (&self.client_id, &target.client_id) {
                return caller_cid == target_cid;
            }
        }
        false
    }

    /// Resolve which tenant an analytics query may inspect.
    pub fn resolve_analytics_scope(
        &self,
        requested_client_id: Option<&ClientId>,
    ) -> Result<Option<ClientId>, DomainError> {
        if !self.is_super_admin() && !self.can_view_analytics {
            return Err(DomainError::forbidden(
                "Insufficient permissions to view analytics",
            ));
        }

        if self.is_super_admin() {
            Ok(requested_client_id.filter(|c| !c.is_empty()).cloned())
        } else {
            let own = self
                .client_id
                .clone()
                .ok_or_else(|| DomainError::forbidden("Access denied: no client association"))?;
            Ok(Some(own))
        }
    }
}
