use std::rc::Rc;

use actix_web::{
    body::BoxBody,
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform},
    http::header::{HeaderName, HeaderValue},
    web, Error, HttpResponse,
};
use futures::future::{ok, LocalBoxFuture, Ready};

use application::config::RateLimitConfig;

use crate::response::ResponseFormatter;
use crate::state::HttpAppState;

/// Actix middleware enforcing distributed per-IP rate limits using `HttpAppState::rate_limiter`.
pub struct RateLimit {
    max_requests: u64,
    window_ms: u64,
}

impl RateLimit {
    pub fn new(config: &RateLimitConfig) -> Self {
        Self {
            max_requests: config.max_requests,
            window_ms: config.window_ms,
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for RateLimit
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    B: actix_web::body::MessageBody + 'static,
{
    type Response = ServiceResponse<BoxBody>;
    type Error = Error;
    type Transform = RateLimitMiddleware<S>;
    type InitError = ();
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ok(RateLimitMiddleware {
            service: Rc::new(service),
            max_requests: self.max_requests,
            window_ms: self.window_ms,
        })
    }
}

pub struct RateLimitMiddleware<S> {
    service: Rc<S>,
    max_requests: u64,
    window_ms: u64,
}

impl<S, B> Service<ServiceRequest> for RateLimitMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    B: actix_web::body::MessageBody + 'static,
{
    type Response = ServiceResponse<BoxBody>;
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        let service = self.service.clone();
        let max_requests = self.max_requests;
        let window_ms = self.window_ms;

        Box::pin(async move {
            let state = req.app_data::<web::Data<HttpAppState>>().cloned();
            if let Some(app_state) = state {
                let ip = req
                    .connection_info()
                    .realip_remote_addr()
                    .unwrap_or("unknown")
                    .to_string();

                let decision = app_state
                    .rate_limiter
                    .check_and_increment(&ip, max_requests, window_ms)
                    .await;

                if !decision.allowed {
                    let body = ResponseFormatter::error(
                        "Too many requests, please try again later",
                        429,
                        Some(serde_json::json!({
                            "retryAfterSeconds": decision.retry_after_secs
                        })),
                    );
                    let mut response = HttpResponse::TooManyRequests().json(body);
                    if let Ok(val) = HeaderValue::from_str(&decision.retry_after_secs.to_string()) {
                        response
                            .headers_mut()
                            .insert(HeaderName::from_static("retry-after"), val);
                    }
                    return Ok(req.into_response(response).map_into_boxed_body());
                }

                let mut res = service.call(req).await?;
                if let Ok(val) = HeaderValue::from_str(&decision.remaining.to_string()) {
                    res.headers_mut()
                        .insert(HeaderName::from_static("x-ratelimit-remaining"), val);
                }
                return Ok(res.map_into_boxed_body());
            }

            let res = service.call(req).await?;
            Ok(res.map_into_boxed_body())
        })
    }
}
