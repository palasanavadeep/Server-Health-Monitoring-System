use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Circuit breaker states following the standard Closed -> Open -> HalfOpen state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

struct BreakerInner {
    state: CircuitState,
    failure_count: u32,
    success_count: u32,
    half_open_admitted: u32,
    opened_at: Option<Instant>,
}

/// Thread-safe, monotonic-clock circuit breaker resilient to mutex poisoning.
pub struct CircuitBreaker {
    inner: Mutex<BreakerInner>,
    failure_threshold: u32,
    cooldown: Duration,
    half_open_max_attempts: u32,
}

impl CircuitBreaker {
    pub fn new(failure_threshold: u32, cooldown_ms: u64, half_open_max_attempts: u32) -> Self {
        Self {
            inner: Mutex::new(BreakerInner {
                state: CircuitState::Closed,
                failure_count: 0,
                success_count: 0,
                half_open_admitted: 0,
                opened_at: None,
            }),
            failure_threshold: failure_threshold.max(1),
            cooldown: Duration::from_millis(cooldown_ms),
            half_open_max_attempts: half_open_max_attempts.max(1),
        }
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, BreakerInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn allow_request(&self) -> bool {
        let mut inner = self.lock_inner();

        match inner.state {
            CircuitState::Closed => true,
            CircuitState::Open => {
                let elapsed = inner
                    .opened_at
                    .map(|t| t.elapsed())
                    .unwrap_or(self.cooldown);

                if elapsed >= self.cooldown {
                    inner.state = CircuitState::HalfOpen;
                    inner.success_count = 0;
                    inner.half_open_admitted = 1;
                    tracing::info!("Circuit breaker: OPEN -> HALF_OPEN");
                    true
                } else {
                    false
                }
            }
            CircuitState::HalfOpen => {
                if inner.half_open_admitted < self.half_open_max_attempts {
                    inner.half_open_admitted += 1;
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn on_success(&self) {
        let mut inner = self.lock_inner();

        match inner.state {
            CircuitState::HalfOpen => {
                inner.success_count += 1;
                if inner.success_count >= self.half_open_max_attempts {
                    inner.state = CircuitState::Closed;
                    inner.failure_count = 0;
                    inner.success_count = 0;
                    inner.half_open_admitted = 0;
                    inner.opened_at = None;
                    tracing::info!("Circuit breaker: HALF_OPEN -> CLOSED");
                }
            }
            CircuitState::Closed => {
                inner.failure_count = 0;
            }
            CircuitState::Open => {}
        }
    }

    pub fn on_failure(&self) {
        let mut inner = self.lock_inner();

        match inner.state {
            CircuitState::Closed => {
                inner.failure_count += 1;
                if inner.failure_count >= self.failure_threshold {
                    inner.state = CircuitState::Open;
                    inner.opened_at = Some(Instant::now());
                    tracing::warn!(
                        failures = inner.failure_count,
                        "Circuit breaker: CLOSED -> OPEN"
                    );
                }
            }
            CircuitState::HalfOpen => {
                inner.state = CircuitState::Open;
                inner.success_count = 0;
                inner.half_open_admitted = 0;
                inner.opened_at = Some(Instant::now());
                tracing::warn!("Circuit breaker: HALF_OPEN -> OPEN");
            }
            CircuitState::Open => {
                inner.opened_at = Some(Instant::now());
            }
        }
    }

    pub fn get_state(&self) -> CircuitState {
        self.lock_inner().state
    }

    pub fn get_stats(&self) -> (CircuitState, u32, u32) {
        let inner = self.lock_inner();
        (inner.state, inner.failure_count, inner.success_count)
    }
}
