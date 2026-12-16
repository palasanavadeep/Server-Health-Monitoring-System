use serde::{Deserialize, Serialize};
use std::fmt;

/// Application roles as a strict enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    #[serde(rename = "super_admin")]
    SuperAdmin,

    #[serde(rename = "client_admin")]
    ClientAdmin,

    #[serde(rename = "client_viewer")]
    ClientViewer,
}

impl Role {
    pub const ALL: &'static [Role] = &[Role::SuperAdmin, Role::ClientAdmin, Role::ClientViewer];
    pub const CLIENT_ROLES: &'static [Role] = &[Role::ClientAdmin, Role::ClientViewer];

    pub fn is_client_role(&self) -> bool {
        Self::CLIENT_ROLES.contains(self)
    }

    pub fn is_super_admin(&self) -> bool {
        *self == Role::SuperAdmin
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Role::SuperAdmin => "super_admin",
            Role::ClientAdmin => "client_admin",
            Role::ClientViewer => "client_viewer",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::str::FromStr for Role {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "super_admin" => Ok(Role::SuperAdmin),
            "client_admin" => Ok(Role::ClientAdmin),
            "client_viewer" => Ok(Role::ClientViewer),
            _ => Err(format!("Invalid role: '{}'", s)),
        }
    }
}

impl Default for Role {
    fn default() -> Self {
        Role::ClientViewer
    }
}

pub fn is_valid_client_role(role: &str) -> bool {
    role.parse::<Role>()
        .map(|r| r.is_client_role())
        .unwrap_or(false)
}

pub fn is_valid_role(role: &str) -> bool {
    role.parse::<Role>().is_ok()
}
