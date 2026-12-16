use chrono::{DateTime, Utc};

/// Fields that can be updated on a user profile.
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

/// Fields that can be updated on an API key.
#[derive(Debug, Default, Clone)]
pub struct ApiKeyUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub key_value: Option<String>,
    pub is_active: Option<bool>,
    pub allowed_ips: Option<Vec<String>>,
    pub allowed_origins: Option<Vec<String>>,
    pub can_ingest: Option<bool>,
    pub can_read_analytics: Option<bool>,
    pub expires_at: Option<Option<DateTime<Utc>>>,
    pub rotation_warning_days: Option<u32>,
    pub last_rotated: Option<DateTime<Utc>>,
}
