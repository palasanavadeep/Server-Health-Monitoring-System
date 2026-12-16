use resilience::{is_retryable, RetryStrategy};

#[test]
fn should_retry_within_max_retries() {
    let strategy = RetryStrategy::new(3, 1000, 30000, 0.3);
    assert!(strategy.should_retry(0));
    assert!(strategy.should_retry(1));
    assert!(strategy.should_retry(2));
    assert!(!strategy.should_retry(3));
    assert!(!strategy.should_retry(10));
}

#[test]
fn delay_increases_exponentially() {
    let strategy = RetryStrategy::new(5, 1000, 60000, 0.0);
    assert_eq!(strategy.delay(0), 1000);
    assert_eq!(strategy.delay(1), 2000);
    assert_eq!(strategy.delay(2), 4000);
}

#[test]
fn delay_capped_at_max() {
    let strategy = RetryStrategy::new(10, 1000, 5000, 0.0);
    assert_eq!(strategy.delay(5), 5000);
}

#[test]
fn delay_includes_jitter() {
    let strategy = RetryStrategy::new(5, 1000, 60000, 0.5);
    let d0 = strategy.delay(0);
    assert!(d0 >= 1000 && d0 <= 1500);
}

#[test]
fn is_retryable_matches_known_patterns() {
    assert!(is_retryable("connection closed by peer"));
    assert!(is_retryable("ECONNRESET"));
    assert!(is_retryable("Broker transport failure"));
    assert!(is_retryable("operation timed out"));
    assert!(is_retryable("ETIMEDOUT after 30s"));
}

#[test]
fn is_retryable_case_insensitive() {
    assert!(is_retryable("CHANNEL CLOSED"));
    assert!(is_retryable("Connection Lost"));
}

#[test]
fn is_retryable_rejects_non_retryable() {
    assert!(!is_retryable("invalid JSON payload"));
    assert!(!is_retryable("authentication failed"));
    assert!(!is_retryable("not found"));
}
