use async_trait::async_trait;
use clickhouse::Client;

use application::config::ClickHouseConfig;
use application::ports::health::{HealthComponentStatus, HealthProbe};

pub fn create_clickhouse_client(cfg: &ClickHouseConfig) -> Client {
    let mut client = Client::default()
        .with_url(&cfg.url)
        .with_database(&cfg.database)
        .with_user(&cfg.user);

    if !cfg.password.is_empty() {
        client = client.with_password(&cfg.password);
    }

    tracing::info!(url = %cfg.url, db = %cfg.database, "ClickHouse client initialized");
    client
}

pub struct ClickHouseHealthProbe {
    client: Client,
}

impl ClickHouseHealthProbe {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

#[async_trait]
impl HealthProbe for ClickHouseHealthProbe {
    fn component_name(&self) -> &'static str {
        "clickhouse"
    }

    async fn check(&self) -> HealthComponentStatus {
        let healthy = self.client.query("SELECT 1").execute().await.is_ok();
        HealthComponentStatus {
            name: "clickhouse".to_string(),
            healthy,
            status: if healthy { "up" } else { "down" }.to_string(),
        }
    }
}
