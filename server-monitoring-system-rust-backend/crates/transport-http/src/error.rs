use actix_web::{http::StatusCode, HttpResponse};
use domain::DomainError;

use crate::response::ResponseFormatter;

pub fn domain_error_to_response(err: &DomainError) -> HttpResponse {
    let (status, errors) = match err {
        DomainError::BadRequest { .. } => (StatusCode::BAD_REQUEST, None),
        DomainError::Unauthorized { .. } => (StatusCode::UNAUTHORIZED, None),
        DomainError::Forbidden { .. } => (StatusCode::FORBIDDEN, None),
        DomainError::NotFound { .. } => (StatusCode::NOT_FOUND, None),
        DomainError::Conflict { .. } => (StatusCode::CONFLICT, None),
        DomainError::Unavailable { .. } => (StatusCode::SERVICE_UNAVAILABLE, None),
        DomainError::RateLimited { detail, .. } => (StatusCode::TOO_MANY_REQUESTS, detail.clone()),
        DomainError::WithErrors {
            status_code,
            errors,
            ..
        } => (
            StatusCode::from_u16(*status_code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Some(errors.clone()),
        ),
        DomainError::Internal { .. }
        | DomainError::Storage(_)
        | DomainError::Messaging(_) => (StatusCode::INTERNAL_SERVER_ERROR, None),
    };

    let body = ResponseFormatter::error(err.message(), status.as_u16(), errors);
    HttpResponse::build(status).json(body)
}
