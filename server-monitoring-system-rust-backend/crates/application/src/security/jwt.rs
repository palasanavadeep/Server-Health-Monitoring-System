use serde::{Deserialize, Serialize};

use domain::security::Role;
use domain::{ClientId, UserId};

/// JWT claims payload embedded in authentication tokens.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JwtClaims {
    pub user_id: UserId,
    pub email: String,
    pub username: String,
    pub role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<ClientId>,
    #[serde(default)]
    pub is_super_admin: bool,
    #[serde(default)]
    pub can_view_analytics: bool,
    pub iat: i64,
    pub exp: i64,
}
