use serde::{Deserialize, Serialize};
use validator::Validate;

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct IngestHitRequest {
    #[validate(length(min = 1, message = "serviceName is required"))]
    pub service_name: String,

    #[validate(length(min = 1, message = "endpoint is required"))]
    pub endpoint: String,

    #[validate(length(min = 1, message = "method is required"))]
    pub method: String,

    pub status_code: u16,
    pub latency_ms: f64,

    #[serde(skip_deserializing, default)]
    pub client_id: String,

    #[serde(skip_deserializing, default)]
    pub api_key_id: Option<String>,

    #[serde(skip_deserializing, default)]
    pub ip: Option<String>,

    #[serde(skip_deserializing, default)]
    pub user_agent: Option<String>,
}
