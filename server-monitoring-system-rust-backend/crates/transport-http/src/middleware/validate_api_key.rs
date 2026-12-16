use actix_web::{web, HttpRequest, HttpResponse};
use std::sync::Arc;

use application::ports::cache::CachedApiKeyEntry;
use application::security::ip::IpUtils;
use domain::DomainError;

use crate::response::ResponseFormatter;
use crate::state::HttpAppState;

#[derive(Debug, Clone)]
pub struct ValidatedApiKeyData {
    pub client_id: String,
    pub key_id: String,
    pub client_active: bool,
}

pub async fn validate_api_key(
    req: HttpRequest,
    state: web::Data<HttpAppState>,
) -> Result<ValidatedApiKeyData, HttpResponse> {
    let raw_key = req
        .headers()
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let raw_key = match raw_key {
        Some(k) if !k.is_empty() => k,
        _ => {
            return Err(HttpResponse::Unauthorized().json(ResponseFormatter::error(
                "API key is required",
                401,
                None,
            )));
        }
    };

    let state_inner = state.clone();
    let key_inner = raw_key.clone();

    let entry: Arc<CachedApiKeyEntry> = match state
        .api_key_cache
        .get_or_load(
            &raw_key,
            Box::new(move || {
                Box::pin(async move {
                    let result = state_inner
                        .client_service
                        .get_client_by_api_key(&key_inner)
                        .await?;

                    match result {
                        None => Err(DomainError::not_found("API key not found")),
                        Some((client, api_key)) => Ok(CachedApiKeyEntry {
                            client_id: client.id.clone().unwrap_or_default(),
                            key_id: api_key.key_id.clone(),
                            permissions: api_key.permissions.clone(),
                            security: api_key.security.clone(),
                            is_active: api_key.is_active,
                            expires_at: api_key.expires_at,
                            client_active: client.is_active,
                        }),
                    }
                })
            }),
        )
        .await
    {
        Ok(e) => e,
        Err(_) => {
            return Err(HttpResponse::Unauthorized().json(ResponseFormatter::error(
                "Invalid API key",
                401,
                None,
            )));
        }
    };

    if !entry.is_active {
        return Err(HttpResponse::Unauthorized().json(ResponseFormatter::error(
            "API key is inactive",
            401,
            None,
        )));
    }

    if let Some(expires_at) = entry.expires_at {
        if chrono::Utc::now() > expires_at {
            return Err(HttpResponse::Unauthorized().json(ResponseFormatter::error(
                "API key expired",
                401,
                None,
            )));
        }
    }

    if !entry.client_active {
        return Err(HttpResponse::Forbidden().json(ResponseFormatter::error(
            "Client account is deactivated",
            403,
            None,
        )));
    }

    let client_ip = req
        .connection_info()
        .realip_remote_addr()
        .unwrap_or("unknown")
        .to_string();

    if !IpUtils::is_ip_allowed(&client_ip, &entry.security.allowed_i_ps) {
        return Err(HttpResponse::Forbidden().json(ResponseFormatter::error(
            "IP address not allowed",
            403,
            None,
        )));
    }

    if let Some(origin) = req.headers().get("origin").and_then(|v| v.to_str().ok()) {
        let allowed = &entry.security.allowed_origins;
        if !allowed.iter().any(|o| o == "*" || o == origin) {
            return Err(HttpResponse::Forbidden().json(ResponseFormatter::error(
                "Origin not allowed",
                403,
                None,
            )));
        }
    }

    if !entry.permissions.can_ingest {
        return Err(HttpResponse::Forbidden().json(ResponseFormatter::error(
            "API key does not have ingest permission",
            403,
            None,
        )));
    }

    Ok(ValidatedApiKeyData {
        client_id: entry.client_id.clone(),
        key_id: entry.key_id.clone(),
        client_active: entry.client_active,
    })
}
