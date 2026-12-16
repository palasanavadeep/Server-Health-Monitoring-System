use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiResponse<T: Serialize> {
    pub success: bool,
    pub message: String,
    pub data: T,
    pub status_code: u16,
    pub timestamp: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorResponse {
    pub success: bool,
    pub message: String,
    pub error: Option<Value>,
    pub status_code: u16,
    pub timestamp: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiPagedResponse<T: Serialize> {
    pub success: bool,
    pub data: Vec<T>,
    pub pagination: PaginationMeta,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaginationMeta {
    pub page: i64,
    pub limit: i64,
    pub total: i64,
    pub total_pages: i64,
}

pub struct ResponseFormatter;

impl ResponseFormatter {
    fn timestamp() -> String {
        Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }

    pub fn ok<T: Serialize>(data: T, message: &str) -> ApiResponse<T> {
        Self::success(data, message, 200)
    }

    pub fn created<T: Serialize>(data: T, message: &str) -> ApiResponse<T> {
        Self::success(data, message, 201)
    }

    pub fn success<T: Serialize>(data: T, message: &str, status_code: u16) -> ApiResponse<T> {
        ApiResponse {
            success: true,
            message: message.to_string(),
            data,
            status_code,
            timestamp: Self::timestamp(),
        }
    }

    pub fn paged<T: Serialize>(
        data: Vec<T>,
        page: i64,
        limit: i64,
        total: i64,
    ) -> ApiPagedResponse<T> {
        let total_pages = if limit > 0 {
            (total as f64 / limit as f64).ceil() as i64
        } else {
            0
        };

        ApiPagedResponse {
            success: true,
            data,
            pagination: PaginationMeta {
                page,
                limit,
                total,
                total_pages,
            },
            timestamp: Self::timestamp(),
        }
    }

    pub fn error(message: &str, status_code: u16, error: Option<Value>) -> ApiErrorResponse {
        ApiErrorResponse {
            success: false,
            message: message.to_string(),
            error,
            status_code,
            timestamp: Self::timestamp(),
        }
    }

    pub fn bad_request(message: &str, error: Option<Value>) -> ApiErrorResponse {
        Self::error(message, 400, error)
    }

    pub fn unauthorized(message: &str) -> ApiErrorResponse {
        Self::error(message, 401, None)
    }

    pub fn forbidden(message: &str) -> ApiErrorResponse {
        Self::error(message, 403, None)
    }

    pub fn not_found(message: &str) -> ApiErrorResponse {
        Self::error(message, 404, None)
    }

    pub fn validation_error(error: Option<Value>) -> ApiErrorResponse {
        Self::error("Validation failed", 400, error)
    }
}
