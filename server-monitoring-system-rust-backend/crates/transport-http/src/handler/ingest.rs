use actix_web::{web, HttpRequest, HttpResponse};
use serde::Deserialize;
use validator::Validate;

use application::dto::request::ingest::IngestHitRequest;
use application::dto::response::ingest::IngestStatus;

use crate::error::domain_error_to_response;
use crate::extractors::ValidatedJson;
use crate::middleware::validate_api_key;
use crate::response::ResponseFormatter;
use crate::state::HttpAppState;

pub async fn ingest_hit(
    state: web::Data<HttpAppState>,
    req: HttpRequest,
    ValidatedJson(body): ValidatedJson<IngestHitRequest>,
) -> HttpResponse {
    let context = match validate_api_key::extract_ingest_context(&req, &state).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let tenant_config = match state.tenant_config_service.get_config(&context.client_id).await {
        Ok(c) => c,
        Err(e) => return domain_error_to_response(&e),
    };

    match state
        .ingest_service
        .ingest_hit(body, &context, &tenant_config)
        .await
    {
        Ok(result) => {
            if result.status == IngestStatus::Rejected {
                if result
                    .reason
                    .as_deref()
                    .map_or(false, |r| r.starts_with("daily_quota_exceeded"))
                {
                    return HttpResponse::TooManyRequests().json(ResponseFormatter::error(
                        "Daily ingest quota exceeded",
                        429,
                        result
                            .reason
                            .as_ref()
                            .map(|r| serde_json::json!({ "detail": r })),
                    ));
                }
                HttpResponse::ServiceUnavailable().json(ResponseFormatter::error(
                    "Service temporarily unavailable",
                    503,
                    Some(serde_json::json!({
                        "eventId": result.event_id,
                        "reason": result.reason,
                        "retryAfter": "30 seconds"
                    })),
                ))
            } else {
                HttpResponse::Accepted().json(ResponseFormatter::success(
                    result,
                    "API hit queued for processing",
                    202,
                ))
            }
        }
        Err(e) => domain_error_to_response(&e),
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct BatchIngestRequestBody {
    #[validate(length(min = 1, message = "Batch must contain at least one event"))]
    pub events: Vec<IngestHitRequest>,
}

pub async fn ingest_batch(
    state: web::Data<HttpAppState>,
    req: HttpRequest,
    ValidatedJson(body): ValidatedJson<BatchIngestRequestBody>,
) -> HttpResponse {
    let context = match validate_api_key::extract_ingest_context(&req, &state).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let tenant_config = match state.tenant_config_service.get_config(&context.client_id).await {
        Ok(c) => c,
        Err(e) => return domain_error_to_response(&e),
    };

    let max_batch = state.config.batch_max_events;

    match state
        .ingest_service
        .ingest_batch(body.events, &context, &tenant_config, max_batch)
        .await
    {
        Ok(result) => {
            if result.accepted == 0
                && result
                    .rejected
                    .first()
                    .map_or(false, |e| e.reason.starts_with("daily_quota_exceeded"))
            {
                return HttpResponse::TooManyRequests().json(ResponseFormatter::error(
                    "Daily ingest quota exceeded",
                    429,
                    Some(serde_json::json!({ "detail": result.rejected[0].reason })),
                ));
            }

            if result.is_fully_accepted() {
                HttpResponse::Accepted().json(ResponseFormatter::success(
                    result,
                    "All events queued for processing",
                    202,
                ))
            } else {
                HttpResponse::MultiStatus().json(ResponseFormatter::success(
                    result,
                    "Batch partially accepted",
                    207,
                ))
            }
        }
        Err(e) => domain_error_to_response(&e),
    }
}
