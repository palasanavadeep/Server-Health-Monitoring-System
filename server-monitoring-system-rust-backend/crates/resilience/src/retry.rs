use rand::Rng;

/// Retry strategy with exponential backoff and jitter.
#[derive(Debug, Clone)]
pub struct RetryStrategy {
    pub max_retries: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
    pub jitter_factor: f64,
}

impl RetryStrategy {
    pub fn new(
        max_retries: u32,
        base_delay_ms: u64,
        max_delay_ms: u64,
        jitter_factor: f64,
    ) -> Self {
        Self {
            max_retries,
            base_delay_ms,
            max_delay_ms,
            jitter_factor,
        }
    }

    pub fn delay(&self, attempt: u32) -> u64 {
        let shift = attempt.min(30);
        let exp_delay = self.base_delay_ms.saturating_mul(1u64 << shift);
        let mut rng = rand::thread_rng();
        let jitter = (rng.gen::<f64>() * self.jitter_factor * self.base_delay_ms as f64) as u64;
        exp_delay.saturating_add(jitter).min(self.max_delay_ms)
    }

    pub fn should_retry(&self, attempt: u32) -> bool {
        attempt < self.max_retries
    }

    pub async fn wait(&self, attempt: u32) {
        let delay = self.delay(attempt);
        tokio::time::sleep(tokio::time::Duration::from_millis(delay)).await;
    }
}

/// Known transient/retryable error patterns across brokers and storage engines.
const RETRYABLE_PATTERNS: &[&str] = &[
    "channel closed",
    "connection closed",
    "connection reset",
    "connection lost",
    "broken pipe",
    "econnreset",
    "econnrefused",
    "etimedout",
    "epipe",
    "timed out",
    "timeout",
    "buffer full",
    "queue full",
    "broker transport failure",
    "leader not available",
    "not leader",
    "try again",
    "temporarily unavailable",
    "stream error",
    "502",
    "503",
];

pub fn is_retryable(error_message: &str) -> bool {
    let lower = error_message.to_lowercase();
    RETRYABLE_PATTERNS.iter().any(|p| lower.contains(p))
}
