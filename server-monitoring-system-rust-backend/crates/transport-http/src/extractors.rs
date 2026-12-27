use std::ops::{Deref, DerefMut};

use actix_web::{
    dev::Payload, error::ResponseError, web, FromRequest, HttpRequest, HttpResponse,
};
use futures::future::LocalBoxFuture;
use serde::de::DeserializeOwned;
use serde_json::Value;
use validator::Validate;

use crate::response::ResponseFormatter;

/// Actix `FromRequest` extractor that deserializes JSON and automatically runs `validator::Validate`.
#[derive(Debug, Clone)]
pub struct ValidatedJson<T>(pub T);

impl<T> ValidatedJson<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> Deref for ValidatedJson<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> DerefMut for ValidatedJson<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Debug)]
pub struct ValidationExtractorError(HttpResponse);

impl std::fmt::Display for ValidationExtractorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JSON validation failed")
    }
}

impl ResponseError for ValidationExtractorError {
    fn error_response(&self) -> HttpResponse {
        HttpResponse::BadRequest().json(ResponseFormatter::validation_error(None))
    }

    fn status_code(&self) -> actix_web::http::StatusCode {
        self.0.status()
    }
}

/// Wrapper returning an exact `HttpResponse` from `FromRequest` without losing error detail.
#[derive(Debug)]
pub enum ValidatedJsonRejection {
    Deserialize(String),
    Validate(String),
}

impl std::fmt::Display for ValidatedJsonRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Deserialize(msg) | Self::Validate(msg) => write!(f, "{msg}"),
        }
    }
}

impl ResponseError for ValidatedJsonRejection {
    fn status_code(&self) -> actix_web::http::StatusCode {
        actix_web::http::StatusCode::BAD_REQUEST
    }

    fn error_response(&self) -> HttpResponse {
        match self {
            Self::Deserialize(msg) => {
                HttpResponse::BadRequest().json(ResponseFormatter::bad_request(msg, None))
            }
            Self::Validate(msg) => HttpResponse::BadRequest()
                .json(ResponseFormatter::validation_error(Some(Value::String(msg.clone())))),
        }
    }
}

impl<T> FromRequest for ValidatedJson<T>
where
    T: DeserializeOwned + Validate + 'static,
{
    type Error = ValidatedJsonRejection;
    type Future = LocalBoxFuture<'static, Result<Self, Self::Error>>;

    fn from_request(req: &HttpRequest, payload: &mut Payload) -> Self::Future {
        let json_fut = web::Json::<T>::from_request(req, payload);
        Box::pin(async move {
            let extracted = json_fut
                .await
                .map_err(|e| ValidatedJsonRejection::Deserialize(e.to_string()))?;
            let inner = extracted.into_inner();
            inner
                .validate()
                .map_err(|e| ValidatedJsonRejection::Validate(e.to_string()))?;
            Ok(ValidatedJson(inner))
        })
    }
}
