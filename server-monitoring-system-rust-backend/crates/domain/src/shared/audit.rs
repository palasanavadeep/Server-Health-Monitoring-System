use chrono::{DateTime, Utc};

use crate::shared::identifiers::UserId;

pub fn default_true() -> bool {
    true
}

/// Shared audit metadata composed into control-plane domain entities
/// (`User`, `Client`, `ApiKey`) with zero memory or serialization overhead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditMetadata {
    pub created_by: Option<UserId>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

impl AuditMetadata {
    pub fn created_by(user_id: UserId) -> Self {
        Self {
            created_by: Some(user_id),
            created_at: None,
            updated_at: None,
        }
    }

    pub fn from_record(
        created_by: Option<UserId>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    ) -> Self {
        Self {
            created_by,
            created_at: Some(created_at),
            updated_at: Some(updated_at),
        }
    }
}
