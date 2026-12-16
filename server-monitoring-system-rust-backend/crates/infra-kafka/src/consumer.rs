use std::collections::HashMap;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use rdkafka::config::ClientConfig;
use rdkafka::consumer::{CommitMode, Consumer, StreamConsumer};
use rdkafka::message::Headers;
use rdkafka::{Message, Offset, TopicPartitionList};

use application::config::KafkaConfig;
use application::ports::messaging::{ConsumedMessage, EventBatchConsumer};
use domain::DomainError;

pub struct KafkaBatchConsumer {
    consumer: StreamConsumer,
}

impl KafkaBatchConsumer {
    pub fn new(cfg: &KafkaConfig) -> Result<Self, DomainError> {
        let consumer: StreamConsumer = ClientConfig::new()
            .set("bootstrap.servers", &cfg.brokers)
            .set("group.id", &cfg.consumer_group)
            .set("enable.auto.commit", "false")
            .set("auto.offset.reset", "earliest")
            .set("session.timeout.ms", "30000")
            .set("max.poll.interval.ms", "300000")
            .create()
            .map_err(|e| DomainError::messaging(format!("Kafka consumer init failed: {e}")))?;

        consumer
            .subscribe(&[cfg.raw_hits_topic.as_str()])
            .map_err(|e| DomainError::messaging(format!("Kafka subscribe failed: {e}")))?;

        tracing::info!(
            brokers = %cfg.brokers,
            group = %cfg.consumer_group,
            topic = %cfg.raw_hits_topic,
            "Kafka StreamConsumer subscribed"
        );

        Ok(Self { consumer })
    }
}

#[async_trait]
impl EventBatchConsumer for KafkaBatchConsumer {
    async fn poll_batch(
        &mut self,
        max_messages: usize,
        max_wait: Duration,
    ) -> Result<Vec<ConsumedMessage>, DomainError> {
        let mut batch = Vec::with_capacity(max_messages.min(4_096));
        let deadline = Instant::now() + max_wait;

        while batch.len() < max_messages {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }

            match tokio::time::timeout(remaining, self.consumer.recv()).await {
                Ok(Ok(msg)) => {
                    let mut headers_map = HashMap::new();
                    if let Some(hdrs) = msg.headers() {
                        for h in hdrs.iter() {
                            if let Some(val) = h.value {
                                headers_map.insert(
                                    h.key.to_string(),
                                    String::from_utf8_lossy(val).to_string(),
                                );
                            }
                        }
                    }

                    let key = msg
                        .key()
                        .map(|k| String::from_utf8_lossy(k).to_string());
                    let payload = msg.payload().unwrap_or_default().to_vec();

                    batch.push(ConsumedMessage {
                        topic: msg.topic().to_string(),
                        partition: msg.partition(),
                        offset: msg.offset(),
                        key,
                        payload,
                        headers: headers_map,
                    });
                }
                Ok(Err(e)) => {
                    if batch.is_empty() {
                        return Err(DomainError::messaging(format!("Kafka recv error: {e}")));
                    }
                    tracing::warn!(error = %e, "Kafka recv error mid-batch — flushing collected messages");
                    break;
                }
                Err(_) => break, // flush window expired
            }
        }

        Ok(batch)
    }

    async fn commit_batch(&mut self, messages: &[ConsumedMessage]) -> Result<(), DomainError> {
        if messages.is_empty() {
            return Ok(());
        }

        let mut latest_offsets: HashMap<(String, i32), i64> = HashMap::new();
        for m in messages {
            let entry = latest_offsets
                .entry((m.topic.clone(), m.partition))
                .or_insert(m.offset);
            if m.offset > *entry {
                *entry = m.offset;
            }
        }

        let mut tpl = TopicPartitionList::new();
        for ((topic, partition), offset) in latest_offsets {
            tpl.add_partition_offset(&topic, partition, Offset::Offset(offset + 1))
                .map_err(|e| DomainError::messaging(format!("TopicPartitionList error: {e}")))?;
        }

        self.consumer
            .commit(&tpl, CommitMode::Sync)
            .map_err(|e| DomainError::messaging(format!("Kafka commit failed: {e}")))?;

        Ok(())
    }
}
