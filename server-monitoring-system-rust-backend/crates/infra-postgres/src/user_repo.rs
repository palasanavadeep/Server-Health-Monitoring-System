use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use application::repositories::UserRepository;
use domain::entities::{User, UserPermissions, UserProfileUpdate};
use domain::security::Role;
use domain::{AuditMetadata, ClientId, DomainError, PasswordHash, UserId};

use crate::pg_helpers::{map_pg_err, parse_uuid};

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    email: String,
    password_hash: String,
    role: String,
    client_id: Option<Uuid>,
    permissions: Option<sqlx::types::Json<UserPermissions>>,
    is_active: bool,
    last_login: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl UserRow {
    fn into_domain(self) -> User {
        User {
            id: Some(UserId::new(self.id.to_string())),
            username: self.username,
            email: self.email,
            password_hash: Some(PasswordHash::from_stored(self.password_hash)),
            role: self.role.parse().unwrap_or(Role::ClientViewer),
            client_id: self.client_id.map(|u| ClientId::new(u.to_string())),
            permissions: self.permissions.map(|p| p.0),
            is_active: self.is_active,
            last_login: self.last_login,
            audit: AuditMetadata::from_record(None, self.created_at, self.updated_at),
        }
    }
}

pub struct PostgresUserRepository {
    pool: PgPool,
}

impl PostgresUserRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    fn parse_uuid(id: &str, label: &str) -> Result<Uuid, DomainError> {
        parse_uuid(id, label)
    }

    fn map_err(e: sqlx::Error) -> DomainError {
        map_pg_err(e, "User already exists", Some("Super admin already exists"))
    }
}

#[async_trait]
impl UserRepository for PostgresUserRepository {
    async fn create(&self, user: User) -> Result<User, DomainError> {
        let password_hash = user
            .password_hash
            .as_ref()
            .ok_or_else(|| DomainError::bad_request("Password hash is required"))?;

        let client_uuid = match user.client_id.as_ref() {
            Some(cid) => Some(Self::parse_uuid(cid.as_str(), "client")?),
            None => None,
        };
        let perms_json = user.permissions.map(sqlx::types::Json);

        let row: UserRow = sqlx::query_as(
            r#"
            INSERT INTO users (username, email, password_hash, role, client_id, permissions, is_active)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, username, email, password_hash, role, client_id, permissions,
                      is_active, last_login, created_at, updated_at
            "#,
        )
        .bind(&user.username)
        .bind(&user.email)
        .bind(password_hash.as_str())
        .bind(user.role.as_str())
        .bind(client_uuid)
        .bind(perms_json)
        .bind(user.is_active)
        .fetch_one(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.into_domain())
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<User>, DomainError> {
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            SELECT id, username, email, password_hash, role, client_id, permissions,
                   is_active, last_login, created_at, updated_at
            FROM users WHERE email = $1
            "#,
        )
        .bind(email)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(UserRow::into_domain))
    }

    async fn find_by_id(&self, user_id: &UserId) -> Result<Option<User>, DomainError> {
        let uid = Self::parse_uuid(user_id.as_str(), "user")?;
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            SELECT id, username, email, password_hash, role, client_id, permissions,
                   is_active, last_login, created_at, updated_at
            FROM users WHERE id = $1
            "#,
        )
        .bind(uid)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(UserRow::into_domain))
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<User>, DomainError> {
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            SELECT id, username, email, password_hash, role, client_id, permissions,
                   is_active, last_login, created_at, updated_at
            FROM users WHERE username = $1
            "#,
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(UserRow::into_domain))
    }

    async fn find_by_client_id(&self, client_id: &ClientId) -> Result<Vec<User>, DomainError> {
        let cid = Self::parse_uuid(client_id.as_str(), "client")?;
        let rows: Vec<UserRow> = sqlx::query_as(
            r#"
            SELECT id, username, email, password_hash, role, client_id, permissions,
                   is_active, last_login, created_at, updated_at
            FROM users WHERE client_id = $1
            ORDER BY created_at DESC
            "#,
        )
        .bind(cid)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(rows.into_iter().map(UserRow::into_domain).collect())
    }

    async fn update_profile(
        &self,
        user_id: &UserId,
        updates: UserProfileUpdate,
    ) -> Result<Option<User>, DomainError> {
        let uid = Self::parse_uuid(user_id.as_str(), "user")?;
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            UPDATE users
            SET username = COALESCE($2, username),
                email    = COALESCE($3, email),
                updated_at = NOW()
            WHERE id = $1
            RETURNING id, username, email, password_hash, role, client_id, permissions,
                      is_active, last_login, created_at, updated_at
            "#,
        )
        .bind(uid)
        .bind(updates.username)
        .bind(updates.email)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(UserRow::into_domain))
    }

    async fn deactivate(&self, user_id: &UserId) -> Result<Option<User>, DomainError> {
        let uid = Self::parse_uuid(user_id.as_str(), "user")?;
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            UPDATE users SET is_active = FALSE, updated_at = NOW()
            WHERE id = $1
            RETURNING id, username, email, password_hash, role, client_id, permissions,
                      is_active, last_login, created_at, updated_at
            "#,
        )
        .bind(uid)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(UserRow::into_domain))
    }

    async fn activate(&self, user_id: &UserId) -> Result<Option<User>, DomainError> {
        let uid = Self::parse_uuid(user_id.as_str(), "user")?;
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            UPDATE users SET is_active = TRUE, updated_at = NOW()
            WHERE id = $1
            RETURNING id, username, email, password_hash, role, client_id, permissions,
                      is_active, last_login, created_at, updated_at
            "#,
        )
        .bind(uid)
        .fetch_optional(&self.pool)
        .await
        .map_err(Self::map_err)?;

        Ok(row.map(UserRow::into_domain))
    }

    async fn update_last_login(&self, user_id: &UserId) -> Result<(), DomainError> {
        let uid = Self::parse_uuid(user_id.as_str(), "user")?;
        sqlx::query("UPDATE users SET last_login = NOW() WHERE id = $1")
            .bind(uid)
            .execute(&self.pool)
            .await
            .map_err(Self::map_err)?;
        Ok(())
    }

    async fn count_all(&self) -> Result<u64, DomainError> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(Self::map_err)?;
        Ok(count.max(0) as u64)
    }
}
