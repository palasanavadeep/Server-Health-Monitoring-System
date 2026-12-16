//! Cross-cutting resilience primitives (circuit breaker, exponential backoff retry).

pub mod circuit_breaker;
pub mod retry;

pub use circuit_breaker::{CircuitBreaker, CircuitState};
pub use retry::{is_retryable, RetryStrategy};
