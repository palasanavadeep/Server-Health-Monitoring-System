use std::sync::Arc;

use domain::config::{TenantConfig, TenantConfigUpdate};
use domain::{AuthPrincipal, ClientId, DomainError};

use crate::cache::TenantConfigCache;
use crate::dto::request::client::UpdateTenantConfigRequest;
use crate::dto::response::client::TenantConfigResponse;
use crate::repositories::TenantConfigRepository;

pub struct TenantConfigService {
    repository: Arc<dyn TenantConfigRepository>,
    cache: Arc<dyn TenantConfigCache>,
}

impl TenantConfigService {
    pub fn new(
        repository: Arc<dyn TenantConfigRepository>,
        cache: Arc<dyn TenantConfigCache>,
    ) -> Self {
        Self { repository, cache }
    }

    pub async fn get_config(&self, client_id: &ClientId) -> Result<Arc<TenantConfig>, DomainError> {
        let repo = self.repository.clone();
        let cid = client_id.clone();

        self.cache
            .get_or_load(
                client_id,
                Box::new(move || {
                    Box::pin(async move {
                        match repo.get(&cid).await? {
                            Some(cfg) => Ok(cfg),
                            None => Ok(TenantConfig::default_for(cid)),
                        }
                    })
                }),
            )
            .await
    }

    pub async fn get_config_for_principal(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
    ) -> Result<TenantConfigResponse, DomainError> {
        principal.require_client_access(client_id)?;
        let cfg = self.get_config(client_id).await?;
        Ok(cfg.as_ref().into())
    }

    pub async fn upsert_config(&self, config: &TenantConfig) -> Result<(), DomainError> {
        self.repository.upsert(config).await?;
        self.cache.invalidate(&config.client_id).await;
        Ok(())
    }

    pub async fn update_config_for_principal(
        &self,
        principal: &AuthPrincipal,
        client_id: &ClientId,
        req: UpdateTenantConfigRequest,
    ) -> Result<TenantConfigResponse, DomainError> {
        principal.require_client_admin(client_id)?;
        let patch: TenantConfigUpdate = req.into();
        self.update_config(client_id, &patch).await?;
        let cfg = self.get_config(client_id).await?;
        Ok(cfg.as_ref().into())
    }

    pub async fn update_config(
        &self,
        client_id: &ClientId,
        patch: &TenantConfigUpdate,
    ) -> Result<(), DomainError> {
        if self.repository.get(client_id).await?.is_none() {
            let mut cfg = TenantConfig::default_for(client_id.clone());
            cfg.apply_patch(patch);
            self.upsert_config(&cfg).await?;
        } else {
            self.repository.update(client_id, patch).await?;
            self.cache.invalidate(client_id).await;
        }
        Ok(())
    }
}
