use actix_web::{web, HttpResponse};

use domain::{AuthPrincipal, ClientId, DomainError};

use crate::error::domain_error_to_response;
use crate::middleware::authenticate::CurrentPrincipal;
use crate::response::ResponseFormatter;
use crate::state::HttpAppState;

#[derive(serde::Deserialize)]
pub struct TimeRangeQuery {
    #[serde(rename = "startTime")]
    pub start_time: Option<String>,
    #[serde(rename = "endTime")]
    pub end_time: Option<String>,
    #[serde(rename = "clientId")]
    pub client_id: Option<String>,
}

#[derive(serde::Deserialize)]
pub struct EndpointListQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    #[serde(rename = "clientId")]
    pub client_id: Option<String>,
    #[serde(rename = "startTime")]
    pub start_time: Option<String>,
    #[serde(rename = "endTime")]
    pub end_time: Option<String>,
}

#[derive(serde::Deserialize)]
pub struct EndpointMetricsQuery {
    #[serde(rename = "startTime")]
    pub start_time: Option<String>,
    #[serde(rename = "endTime")]
    pub end_time: Option<String>,
    #[serde(rename = "clientId")]
    pub client_id: Option<String>,
    #[serde(rename = "serviceName")]
    pub service_name: String,
    pub endpoint: String,
    pub method: String,
}

#[derive(serde::Deserialize)]
pub struct ServiceQuery {
    #[serde(rename = "startTime")]
    pub start_time: Option<String>,
    #[serde(rename = "endTime")]
    pub end_time: Option<String>,
    #[serde(rename = "clientId")]
    pub client_id: Option<String>,
    #[serde(rename = "serviceName")]
    pub service_name: Option<String>,
}

fn parse_time_range(
    start: Option<&str>,
    end: Option<&str>,
) -> Result<(Option<i64>, Option<i64>), DomainError> {
    let parse_one = |v: &str| -> Result<i64, DomainError> {
        if v.chars().all(|c| c.is_ascii_digit()) {
            v.parse::<i64>()
                .map_err(|_| DomainError::bad_request("Invalid time format"))
        } else {
            chrono::DateTime::parse_from_rfc3339(v)
                .map(|d| d.timestamp_millis())
                .or_else(|_| {
                    v.parse::<chrono::NaiveDateTime>()
                        .map(|d| d.and_utc().timestamp_millis())
                })
                .map_err(|_| DomainError::bad_request("Invalid time format"))
        }
    };

    let s = match start {
        Some(v) if !v.is_empty() => Some(parse_one(v)?),
        _ => None,
    };
    let e = match end {
        Some(v) if !v.is_empty() => Some(parse_one(v)?),
        _ => None,
    };

    if let (Some(s), Some(e)) = (s, e) {
        if s > e {
            return Err(DomainError::bad_request(
                "start_time must be before end_time",
            ));
        }
    }
    Ok((s, e))
}

fn resolve_optional_client_id(
    principal: &AuthPrincipal,
    raw_query_cid: Option<&str>,
) -> Result<Option<ClientId>, DomainError> {
    let requested = match raw_query_cid.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            if principal.is_super_admin() && uuid::Uuid::parse_str(raw).is_err() {
                return Err(DomainError::bad_request("Invalid clientId format"));
            }
            Some(ClientId::new(raw))
        }
        None => None,
    };

    principal.resolve_analytics_scope(requested.as_ref())
}

fn resolve_required_client_id(
    principal: &AuthPrincipal,
    raw_query_cid: Option<&str>,
) -> Result<ClientId, DomainError> {
    resolve_optional_client_id(principal, raw_query_cid)?
        .ok_or_else(|| DomainError::bad_request("clientId is required"))
}

pub async fn get_stats(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    query: web::Query<TimeRangeQuery>,
) -> HttpResponse {
    let client_id = match resolve_optional_client_id(&principal, query.client_id.as_deref()) {
        Ok(c) => c,
        Err(e) => return domain_error_to_response(&e),
    };
    let (start, end) =
        match parse_time_range(query.start_time.as_deref(), query.end_time.as_deref()) {
            Ok(r) => r,
            Err(e) => return domain_error_to_response(&e),
        };

    match state
        .analytics_service
        .get_overall_stats(client_id.as_ref(), start, end)
        .await
    {
        Ok(stats) => HttpResponse::Ok().json(ResponseFormatter::ok(
            stats,
            "Statistics retrieved successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_dashboard(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    query: web::Query<TimeRangeQuery>,
) -> HttpResponse {
    let client_id = match resolve_optional_client_id(&principal, query.client_id.as_deref()) {
        Ok(c) => c,
        Err(e) => return domain_error_to_response(&e),
    };
    let (start, end) =
        match parse_time_range(query.start_time.as_deref(), query.end_time.as_deref()) {
            Ok(r) => r,
            Err(e) => return domain_error_to_response(&e),
        };

    let dashboard = state
        .analytics_service
        .get_dashboard(client_id.as_ref(), start, end)
        .await;

    HttpResponse::Ok().json(ResponseFormatter::ok(
        dashboard,
        "Dashboard retrieved successfully",
    ))
}

pub async fn get_endpoint_list(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    query: web::Query<EndpointListQuery>,
) -> HttpResponse {
    let client_id = match resolve_required_client_id(&principal, query.client_id.as_deref()) {
        Ok(id) => id,
        Err(e) => return domain_error_to_response(&e),
    };

    let (start, end) =
        match parse_time_range(query.start_time.as_deref(), query.end_time.as_deref()) {
            Ok(r) => r,
            Err(e) => return domain_error_to_response(&e),
        };

    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(10);

    let tenant_config = match state.tenant_config_service.get_config(&client_id).await {
        Ok(c) => c,
        Err(e) => return domain_error_to_response(&e),
    };

    match state
        .analytics_service
        .get_endpoint_metrics_page(&client_id, &tenant_config, start, end, page, limit)
        .await
    {
        Ok((items, total, current_page, page_limit)) => HttpResponse::Ok()
            .json(ResponseFormatter::paged(items, current_page, page_limit, total)),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_endpoint_metrics(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    query: web::Query<EndpointMetricsQuery>,
) -> HttpResponse {
    let client_id = match resolve_required_client_id(&principal, query.client_id.as_deref()) {
        Ok(id) => id,
        Err(e) => return domain_error_to_response(&e),
    };
    let (start, end) =
        match parse_time_range(query.start_time.as_deref(), query.end_time.as_deref()) {
            Ok(r) => r,
            Err(e) => return domain_error_to_response(&e),
        };

    let tenant_config = match state.tenant_config_service.get_config(&client_id).await {
        Ok(c) => c,
        Err(e) => return domain_error_to_response(&e),
    };

    match state
        .analytics_service
        .get_endpoint_metrics(
            &client_id,
            &query.service_name,
            &query.endpoint,
            &query.method,
            &tenant_config,
            start,
            end,
        )
        .await
    {
        Ok(metrics) => HttpResponse::Ok().json(ResponseFormatter::ok(
            metrics,
            "Endpoint metrics retrieved successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_services(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    query: web::Query<ServiceQuery>,
) -> HttpResponse {
    let client_id = match resolve_required_client_id(&principal, query.client_id.as_deref()) {
        Ok(id) => id,
        Err(e) => return domain_error_to_response(&e),
    };
    let (start, end) =
        match parse_time_range(query.start_time.as_deref(), query.end_time.as_deref()) {
            Ok(r) => r,
            Err(e) => return domain_error_to_response(&e),
        };

    let tenant_config = match state.tenant_config_service.get_config(&client_id).await {
        Ok(c) => c,
        Err(e) => return domain_error_to_response(&e),
    };

    if let Some(ref service_name) = query.service_name {
        match state
            .analytics_service
            .get_service_metrics(&client_id, service_name, &tenant_config, start, end)
            .await
        {
            Ok(metrics) => HttpResponse::Ok().json(ResponseFormatter::ok(
                metrics,
                "Service metrics retrieved successfully",
            )),
            Err(e) => domain_error_to_response(&e),
        }
    } else {
        match state
            .analytics_service
            .get_services_health(&client_id, &tenant_config, start, end)
            .await
        {
            Ok(services) => HttpResponse::Ok().json(ResponseFormatter::ok(
                services,
                "Service health overview retrieved successfully",
            )),
            Err(e) => domain_error_to_response(&e),
        }
    }
}
