use crate::shared::audit::AuditMetadata;
use crate::shared::identifiers::{ClientId, UserId};

/// Client organisation entity (pure domain model).
#[derive(Debug, Clone)]
pub struct Client {
    pub id: Option<ClientId>,
    pub name: String,
    pub slug: String,
    pub email: String,
    pub description: Option<String>,
    pub website: Option<String>,
    pub is_active: bool,
    pub audit: AuditMetadata,
}

impl Client {
    pub fn register(
        name: String,
        email: String,
        description: Option<String>,
        website: Option<String>,
        created_by: UserId,
    ) -> Self {
        let slug = Self::slugify(&name);
        Self {
            id: None,
            name,
            slug,
            email,
            description,
            website,
            is_active: true,
            audit: AuditMetadata::created_by(created_by),
        }
    }

    pub fn slugify(name: &str) -> String {
        name.to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<&str>>()
            .join("-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_slugifies_name_and_sets_audit_creator() {
        let client = Client::register(
            "Acme Corp & Co.".into(),
            "ops@acme.com".into(),
            Some("Observability".into()),
            None,
            UserId::new("u1"),
        );

        assert_eq!(client.slug, "acme-corp-co");
        assert!(client.is_active);
        assert_eq!(client.audit.created_by, Some(UserId::new("u1")));
        assert!(client.audit.created_at.is_none());
    }
}
