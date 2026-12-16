use std::sync::Arc;

use domain::tenant_config::{TenantConfig, TenantConfigUpdate};
use domain::DomainError;

use crate::ports::cache::TenantConfigCachePort;
use crate::ports::control_plane::TenantConfigRepository;

pub struct TenantConfigService {
    repo: Arc<dyn TenantConfigRepository>,
    cache: Arc<dyn TenantConfigCachePort>,
}

impl TenantConfigService {
    pub fn new(
        repo: Arc<dyn TenantConfigRepository>,
        cache: Arc<dyn TenantConfigCachePort>,
    ) -> Self {
        Self { repo, cache }
    }

    pub async fn get_config(&self, client_id: &str) -> Result<Arc<TenantConfig>, DomainError> {
        let repo = self.repo.clone();
        let cid = client_id.to_string();

        self.cache
            .get_or_load(
                client_id,
                Box::new(move || {
                    Box::pin(async move {
                        match repo.get(&cid).await? {
                            Some(cfg) => Ok(cfg),
                            None => {
                                let mut cfg = TenantConfig::default();
                                cfg.client_id = cid;
                                Ok(cfg)
                            }
                        }
                    })
                }),
            )
            .await
    }

    pub async fn upsert_config(&self, config: &TenantConfig) -> Result<(), DomainError> {
        self.repo.upsert(config).await?;
        self.cache.invalidate(&config.client_id).await;
        Ok(())
    }

    pub async fn update_config(
        &self,
        client_id: &str,
        update: &TenantConfigUpdate,
    ) -> Result<(), DomainError> {
        if self.repo.get(client_id).await?.is_none() {
            let mut cfg = TenantConfig::default();
            cfg.client_id = client_id.to_string();
            if let Some(t) = update.apdex_threshold_ms {
                cfg.apdex_threshold_ms = t;
            }
            if let Some(ret) = update.data_retention_days {
                cfg.data_retention_days = ret;
            }
            if let Some(quota) = update.daily_ingest_quota {
                cfg.daily_ingest_quota = quota;
            }
            self.upsert_config(&cfg).await?;
        } else {
            self.repo.update(client_id, update).await?;
            self.cache.invalidate(client_id).await;
        }
        Ok(())
    }
}
