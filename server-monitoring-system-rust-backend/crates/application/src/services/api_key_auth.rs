use std::sync::Arc;

use domain::entities::ApiKeyAccessRecord;
use domain::DomainError;

use crate::cache::in_memory::hash_api_key;
use crate::cache::ApiKeyCache;
use crate::repositories::ApiKeyRepository;

/// Authenticates incoming API keys for telemetry ingestion using SHA-256 digests,
/// L1 caching, and domain security policy enforcement.
pub struct ApiKeyAuthenticator {
    api_key_repository: Arc<dyn ApiKeyRepository>,
    api_key_cache: Arc<dyn ApiKeyCache>,
}

impl ApiKeyAuthenticator {
    pub fn new(
        api_key_repository: Arc<dyn ApiKeyRepository>,
        api_key_cache: Arc<dyn ApiKeyCache>,
    ) -> Self {
        Self {
            api_key_repository,
            api_key_cache,
        }
    }

    pub async fn authenticate_for_ingest(
        &self,
        raw_api_key: &str,
        client_ip: &str,
        origin: Option<&str>,
    ) -> Result<Arc<ApiKeyAccessRecord>, DomainError> {
        if raw_api_key.is_empty() {
            return Err(DomainError::unauthorized("API key is required"));
        }

        let key_hash = hash_api_key(raw_api_key);
        let repo = self.api_key_repository.clone();
        let hash_for_load = key_hash.clone();

        let maybe_record = self
            .api_key_cache
            .get_or_load(
                &key_hash,
                Box::new(move || {
                    Box::pin(async move {
                        let res = repo.find_by_key_hash(&hash_for_load, false).await?;
                        Ok(res.map(|(api_key, client)| ApiKeyAccessRecord {
                            client_id: client.id.unwrap_or(api_key.client_id),
                            key_id: api_key.key_id,
                            key_hash: api_key.key_hash,
                            permissions: api_key.permissions,
                            security: api_key.security,
                            is_active: api_key.is_active,
                            expires_at: api_key.expires_at,
                            client_active: client.is_active,
                        }))
                    })
                }),
            )
            .await?;

        let record = maybe_record.ok_or_else(|| DomainError::unauthorized("Invalid API key"))?;
        record.authorize_ingest(client_ip, origin)?;
        Ok(record)
    }
}
