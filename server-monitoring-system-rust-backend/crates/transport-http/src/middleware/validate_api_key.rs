use actix_web::{web, HttpRequest, HttpResponse};
use domain::telemetry::ingest::IngestContext;

use crate::error::domain_error_to_response;
use crate::state::HttpAppState;

/// Extract headers/network metadata and authenticate the caller via `ApiKeyAuthenticator`.
pub async fn extract_ingest_context(
    req: &HttpRequest,
    state: &web::Data<HttpAppState>,
) -> Result<IngestContext, HttpResponse> {
    let raw_key = req
        .headers()
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let ip = req
        .connection_info()
        .realip_remote_addr()
        .unwrap_or("unknown")
        .to_string();

    let origin = req.headers().get("origin").and_then(|v| v.to_str().ok());

    let user_agent = req
        .headers()
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let record = state
        .api_key_authenticator
        .authenticate_for_ingest(raw_key, &ip, origin)
        .await
        .map_err(|e| domain_error_to_response(&e))?;

    Ok(IngestContext {
        client_id: record.client_id.clone(),
        api_key_id: Some(record.key_id.clone()),
        ip,
        user_agent,
    })
}
