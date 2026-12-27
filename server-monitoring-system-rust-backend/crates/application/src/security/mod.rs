pub mod jwt;
pub mod password;

pub use jwt::JwtClaims;

use async_trait::async_trait;
use domain::{DomainError, PasswordHash};

/// Asynchronous password hashing and verification contract.
#[async_trait]
pub trait PasswordHasher: Send + Sync {
    async fn hash_password(&self, plaintext: &str) -> Result<PasswordHash, DomainError>;
    async fn verify_password(&self, plaintext: &str, hash: &PasswordHash) -> Result<bool, DomainError>;
}

/// Bcrypt implementation running CPU-intensive work on Tokio's blocking thread pool.
pub struct BcryptPasswordHasher {
    cost: u32,
}

impl BcryptPasswordHasher {
    pub fn new(cost: u32) -> Self {
        Self { cost }
    }
}

impl Default for BcryptPasswordHasher {
    fn default() -> Self {
        Self::new(10)
    }
}

#[async_trait]
impl PasswordHasher for BcryptPasswordHasher {
    async fn hash_password(&self, plaintext: &str) -> Result<PasswordHash, DomainError> {
        let raw = plaintext.to_string();
        let cost = self.cost;
        let hashed = tokio::task::spawn_blocking(move || bcrypt::hash(raw, cost))
            .await
            .map_err(|e| DomainError::internal(format!("Password hash task failed: {e}")))?
            .map_err(|e| DomainError::internal(format!("Password hashing failed: {e}")))?;

        Ok(PasswordHash::from_stored(hashed))
    }

    async fn verify_password(
        &self,
        plaintext: &str,
        hash: &PasswordHash,
    ) -> Result<bool, DomainError> {
        let raw = plaintext.to_string();
        let stored = hash.as_str().to_string();
        tokio::task::spawn_blocking(move || bcrypt::verify(raw, &stored))
            .await
            .map_err(|e| DomainError::internal(format!("Password verify task failed: {e}")))?
            .map_err(|e| DomainError::internal(format!("Password verification failed: {e}")))
    }
}
