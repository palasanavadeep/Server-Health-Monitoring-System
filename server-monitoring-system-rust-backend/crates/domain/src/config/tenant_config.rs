//! Per-tenant configuration domain models (separated from business entities).

use crate::shared::identifiers::ClientId;

/// Per-tenant metric configuration stored in the Control Plane (PostgreSQL).
#[derive(Debug, Clone)]
pub struct TenantConfig {
    pub client_id: ClientId,
    /// Apdex T threshold in milliseconds. Requests <= T are Satisfied.
    pub apdex_threshold_ms: f64,
    /// Retention window in days for analytics data.
    pub data_retention_days: i32,
    /// Daily ingest quota. `None` = unlimited.
    pub daily_ingest_quota: Option<i64>,
}

impl TenantConfig {
    pub fn default_for(client_id: ClientId) -> Self {
        Self {
            client_id,
            ..Self::default()
        }
    }

    pub fn apply_patch(&mut self, patch: &TenantConfigUpdate) {
        if let Some(t) = patch.apdex_threshold_ms {
            self.apdex_threshold_ms = t;
        }
        if let Some(ret) = patch.data_retention_days {
            self.data_retention_days = ret;
        }
        if let Some(quota) = patch.daily_ingest_quota {
            self.daily_ingest_quota = quota;
        }
    }
}

impl Default for TenantConfig {
    fn default() -> Self {
        Self {
            client_id: ClientId::default(),
            apdex_threshold_ms: 500.0,
            data_retention_days: 90,
            daily_ingest_quota: None,
        }
    }
}

/// Partial update patch for tenant configuration.
///
/// `daily_ingest_quota` uses `Option<Option<i64>>` so callers can distinguish
/// omitting the field (`None`) from explicitly resetting to unlimited (`Some(None)`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TenantConfigUpdate {
    pub apdex_threshold_ms: Option<f64>,
    pub data_retention_days: Option<i32>,
    pub daily_ingest_quota: Option<Option<i64>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_patch_preserves_and_clears_quota_explicitly() {
        let mut cfg = TenantConfig {
            client_id: ClientId::new("c1"),
            apdex_threshold_ms: 500.0,
            data_retention_days: 90,
            daily_ingest_quota: Some(100_000),
        };

        // Omitting quota preserves existing value
        cfg.apply_patch(&TenantConfigUpdate {
            apdex_threshold_ms: Some(250.0),
            ..Default::default()
        });
        assert_eq!(cfg.apdex_threshold_ms, 250.0);
        assert_eq!(cfg.daily_ingest_quota, Some(100_000));

        // Explicit `Some(None)` resets quota to unlimited
        cfg.apply_patch(&TenantConfigUpdate {
            daily_ingest_quota: Some(None),
            ..Default::default()
        });
        assert_eq!(cfg.daily_ingest_quota, None);
    }
}
