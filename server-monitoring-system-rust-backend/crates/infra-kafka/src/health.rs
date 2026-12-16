use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use rdkafka::config::ClientConfig;
use rdkafka::producer::{BaseProducer, Producer};

use application::config::KafkaConfig;
use application::ports::health::{HealthComponentStatus, HealthProbe};

pub struct KafkaHealthProbe {
    producer: Arc<BaseProducer>,
    topic: String,
}

impl KafkaHealthProbe {
    pub fn new(cfg: &KafkaConfig) -> Result<Self, String> {
        let producer: BaseProducer = ClientConfig::new()
            .set("bootstrap.servers", &cfg.brokers)
            .create()
            .map_err(|e| format!("Kafka health probe init failed: {e}"))?;

        Ok(Self {
            producer: Arc::new(producer),
            topic: cfg.raw_hits_topic.clone(),
        })
    }
}

#[async_trait]
impl HealthProbe for KafkaHealthProbe {
    fn component_name(&self) -> &'static str {
        "kafka"
    }

    async fn check(&self) -> HealthComponentStatus {
        let producer = self.producer.clone();
        let topic = self.topic.clone();

        let healthy = tokio::task::spawn_blocking(move || {
            producer
                .client()
                .fetch_metadata(Some(&topic), Duration::from_secs(2))
                .is_ok()
        })
        .await
        .unwrap_or(false);

        HealthComponentStatus {
            name: "kafka".to_string(),
            healthy,
            status: if healthy { "up" } else { "down" }.to_string(),
        }
    }
}
