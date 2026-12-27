use std::env;

/// Modular configuration blocks — each binary validates only the blocks it uses.

#[derive(Debug, Clone)]
pub struct PostgresConfig {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    pub password: String,
    pub max_connections: u32,
}

impl PostgresConfig {
    pub fn from_env() -> Self {
        Self {
            host: env_or("PG_HOST", "localhost"),
            port: parse_env("PG_PORT", 5432),
            database: env_or("PG_DATABASE", "server_monitoring"),
            user: env_or("PG_USER", "postgres"),
            password: env::var("PG_PASSWORD").unwrap_or_default(),
            max_connections: parse_env("PG_MAX_CONNECTIONS", 20),
        }
    }

    pub fn validate(&self, missing: &mut Vec<&'static str>) {
        if self.password.is_empty() {
            missing.push("PG_PASSWORD");
        }
    }

    pub fn connection_string(&self) -> String {
        format!(
            "postgres://{}:{}@{}:{}/{}",
            self.user, self.password, self.host, self.port, self.database
        )
    }
}

#[derive(Debug, Clone)]
pub struct ClickHouseConfig {
    pub url: String,
    pub database: String,
    pub user: String,
    pub password: String,
}

impl ClickHouseConfig {
    pub fn from_env() -> Self {
        Self {
            url: env_or("CLICKHOUSE_URL", "http://localhost:8123"),
            database: env_or("CLICKHOUSE_DB", "server_monitoring"),
            user: env_or("CLICKHOUSE_USER", "default"),
            password: env::var("CLICKHOUSE_PASSWORD").unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct KafkaConfig {
    pub brokers: String,
    pub raw_hits_topic: String,
    pub dlq_topic: String,
    pub consumer_group: String,
    pub request_timeout_ms: u64,
    pub acks: String,
    pub retry_attempts: u32,
    pub retry_delay_ms: u64,
}

impl KafkaConfig {
    pub fn from_env() -> Self {
        let raw_topic = env_or("KAFKA_RAW_HITS_TOPIC", "api.hits.raw");
        let dlq_topic = env_or("KAFKA_DLQ_TOPIC", &format!("{raw_topic}.dlq"));
        Self {
            brokers: env_or("KAFKA_BROKERS", "localhost:9092"),
            raw_hits_topic: raw_topic,
            dlq_topic,
            consumer_group: env_or("KAFKA_CONSUMER_GROUP", "clickhouse-analytics-ingestor"),
            request_timeout_ms: parse_env("KAFKA_REQUEST_TIMEOUT_MS", 5_000),
            acks: env_or("KAFKA_ACKS", "all"),
            retry_attempts: parse_env("KAFKA_RETRY_ATTEMPTS", 3),
            retry_delay_ms: parse_env("KAFKA_RETRY_DELAY_MS", 500),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RedisConfig {
    pub url: Option<String>,
    pub key_prefix: String,
}

impl RedisConfig {
    pub fn from_env() -> Self {
        let url = env::var("REDIS_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            url,
            key_prefix: env_or("REDIS_KEY_PREFIX", "sm"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct JwtConfig {
    pub secret: String,
    pub expires_in: String,
}

impl JwtConfig {
    pub fn from_env() -> Self {
        Self {
            secret: env::var("JWT_SECRET").unwrap_or_default(),
            expires_in: env_or("JWT_EXPIRES_IN", "24h"),
        }
    }

    pub fn validate(&self, missing: &mut Vec<&'static str>) {
        if self.secret.is_empty() {
            missing.push("JWT_SECRET");
        }
    }
}

#[derive(Debug, Clone)]
pub struct RateLimitConfig {
    pub window_ms: u64,
    pub max_requests: u64,
}

#[derive(Debug, Clone)]
pub struct CookieConfig {
    pub http_only: bool,
    pub secure: bool,
    pub same_site_lax: bool,
    pub expires_in_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ResilienceConfig {
    pub cb_failure_threshold: u32,
    pub cb_cooldown_ms: u64,
    pub cb_half_open_attempts: u32,
    pub retry_max_delay_ms: u64,
    pub retry_jitter_factor: f64,
}

impl ResilienceConfig {
    pub fn from_env() -> Self {
        Self {
            cb_failure_threshold: parse_env("RESILIENCE_CB_FAILURE_THRESHOLD", 5),
            cb_cooldown_ms: parse_env("RESILIENCE_CB_COOLDOWN_MS", 30_000),
            cb_half_open_attempts: parse_env("RESILIENCE_CB_HALF_OPEN_ATTEMPTS", 3),
            retry_max_delay_ms: parse_env("RESILIENCE_RETRY_MAX_DELAY_MS", 30_000),
            retry_jitter_factor: parse_env_f64("RESILIENCE_RETRY_JITTER_FACTOR", 0.3),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PasswordPolicyConfig {
    pub min_length: usize,
    pub require_uppercase: bool,
    pub require_lowercase: bool,
    pub require_numbers: bool,
    pub require_symbols: bool,
}

impl PasswordPolicyConfig {
    pub fn from_env() -> Self {
        Self {
            min_length: parse_env("PASSWORD_MIN_LENGTH", 8),
            require_uppercase: env_flag_or("PASSWORD_REQUIRE_UPPERCASE", true),
            require_lowercase: env_flag_or("PASSWORD_REQUIRE_LOWERCASE", true),
            require_numbers: env_flag_or("PASSWORD_REQUIRE_NUMBERS", true),
            require_symbols: env_flag_or("PASSWORD_REQUIRE_SYMBOLS", true),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CacheConfig {
    pub api_key_ttl_secs: u64,
    pub api_key_max_capacity: u64,
    pub tenant_config_ttl_secs: u64,
    pub tenant_config_max_capacity: u64,
}

impl CacheConfig {
    pub fn from_env() -> Self {
        Self {
            api_key_ttl_secs: parse_env("API_KEY_CACHE_TTL_SECS", 60),
            api_key_max_capacity: parse_env("API_KEY_CACHE_MAX_CAPACITY", 10_000),
            tenant_config_ttl_secs: parse_env("TENANT_CONFIG_CACHE_TTL_SECS", 60),
            tenant_config_max_capacity: parse_env("TENANT_CONFIG_CACHE_MAX_CAPACITY", 5_000),
        }
    }
}

#[derive(Debug, Clone)]
pub struct IngestWorkerConfig {
    pub environment: String,
    pub kafka: KafkaConfig,
    pub clickhouse: ClickHouseConfig,
    pub resilience: ResilienceConfig,
    pub batch_max_size: usize,
    pub batch_flush_interval_ms: u64,
    pub graceful_shutdown_secs: u64,
    pub startup_max_retries: u32,
    pub startup_base_delay_ms: u64,
}

impl IngestWorkerConfig {
    pub fn from_env() -> Self {
        Self {
            environment: env_or("NODE_ENV", "development"),
            kafka: KafkaConfig::from_env(),
            clickhouse: ClickHouseConfig::from_env(),
            resilience: ResilienceConfig::from_env(),
            batch_max_size: parse_env("WORKER_BATCH_MAX_SIZE", 2_000),
            batch_flush_interval_ms: parse_env("WORKER_BATCH_FLUSH_INTERVAL_MS", 500),
            graceful_shutdown_secs: parse_env("CONSUMER_GRACEFUL_SHUTDOWN_SECS", 10),
            startup_max_retries: parse_env("CONSUMER_STARTUP_MAX_RETRIES", 5),
            startup_base_delay_ms: parse_env("CONSUMER_STARTUP_BASE_DELAY_MS", 5_000),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CorsConfig {
    pub allowed_origins: Vec<String>,
}

impl CorsConfig {
    pub fn from_env() -> Self {
        let raw = env_or(
            "CORS_ALLOWED_ORIGINS",
            "http://localhost:3000,http://127.0.0.1:3000",
        );
        let allowed_origins = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        Self { allowed_origins }
    }
}

#[derive(Debug, Clone)]
pub struct ApiServerConfig {
    pub environment: String,
    pub port: u16,
    pub postgres: PostgresConfig,
    pub clickhouse: ClickHouseConfig,
    pub kafka: KafkaConfig,
    pub redis: RedisConfig,
    pub jwt: JwtConfig,
    pub rate_limit: RateLimitConfig,
    pub cookie: CookieConfig,
    pub cors: CorsConfig,
    pub resilience: ResilienceConfig,
    pub password_policy: PasswordPolicyConfig,
    pub cache: CacheConfig,
    pub batch_max_events: usize,
}

impl ApiServerConfig {
    pub fn from_env() -> Self {
        let environment = env_or("NODE_ENV", "development");
        let is_production = environment == "production";

        let cfg = Self {
            environment,
            port: parse_env("PORT", 5000),
            postgres: PostgresConfig::from_env(),
            clickhouse: ClickHouseConfig::from_env(),
            kafka: KafkaConfig::from_env(),
            redis: RedisConfig::from_env(),
            jwt: JwtConfig::from_env(),
            rate_limit: RateLimitConfig {
                window_ms: parse_env("RATE_LIMIT_WINDOW_MS", 60_000),
                max_requests: parse_env("RATE_LIMIT_MAX_REQUESTS", 100),
            },
            cookie: CookieConfig {
                http_only: true,
                secure: env_flag_or("COOKIE_SECURE", is_production),
                same_site_lax: true,
                expires_in_ms: parse_env("COOKIE_EXPIRES_IN_MS", 24 * 60 * 60 * 1_000),
            },
            cors: CorsConfig::from_env(),
            resilience: ResilienceConfig::from_env(),
            password_policy: PasswordPolicyConfig::from_env(),
            cache: CacheConfig::from_env(),
            batch_max_events: parse_env("BATCH_INGEST_MAX_EVENTS", 500),
        };

        let mut missing = Vec::new();
        cfg.postgres.validate(&mut missing);
        cfg.jwt.validate(&mut missing);

        if !missing.is_empty() {
            panic!(
                "\n\n[CONFIG ERROR] Required environment variables are not set:\n{}\n",
                missing
                    .iter()
                    .map(|k| format!("  - {k}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }

        cfg
    }

    pub fn is_production(&self) -> bool {
        self.environment == "production"
    }
}

fn parse_env<T: std::str::FromStr>(key: &str, default: T) -> T {
    env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn parse_env_f64(key: &str, default: f64) -> f64 {
    env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_flag_or(key: &str, default: bool) -> bool {
    match env::var(key) {
        Ok(v) => v.to_lowercase() == "true",
        Err(_) => default,
    }
}
