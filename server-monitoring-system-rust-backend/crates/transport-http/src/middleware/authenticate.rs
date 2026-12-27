use actix_web::{
    body::BoxBody,
    dev::{forward_ready, Payload, Service, ServiceRequest, ServiceResponse, Transform},
    Error, FromRequest, HttpMessage, HttpRequest, HttpResponse, ResponseError,
};
use futures::future::{ok, ready, LocalBoxFuture, Ready};
use std::rc::Rc;

use application::config::ApiServerConfig;
use application::security::JwtClaims;
use domain::AuthPrincipal;
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};

use crate::response::ResponseFormatter;

/// Actix `FromRequest` extractor that yields the verified `AuthPrincipal` from request extensions.
#[derive(Debug, Clone)]
pub struct CurrentPrincipal(pub AuthPrincipal);

#[derive(Debug)]
pub struct MissingPrincipalError;

impl std::fmt::Display for MissingPrincipalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Authentication required")
    }
}

impl ResponseError for MissingPrincipalError {
    fn error_response(&self) -> HttpResponse {
        HttpResponse::Unauthorized().json(ResponseFormatter::unauthorized("Authentication required"))
    }
}

impl FromRequest for CurrentPrincipal {
    type Error = MissingPrincipalError;
    type Future = Ready<Result<Self, Self::Error>>;

    fn from_request(req: &HttpRequest, _payload: &mut Payload) -> Self::Future {
        match req.extensions().get::<AuthPrincipal>() {
            Some(p) => ready(Ok(CurrentPrincipal(p.clone()))),
            None => ready(Err(MissingPrincipalError)),
        }
    }
}

pub struct Authenticate {
    pub jwt_secret: String,
}

impl Authenticate {
    pub fn new(config: &ApiServerConfig) -> Self {
        Self {
            jwt_secret: config.jwt.secret.clone(),
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for Authenticate
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    B: actix_web::body::MessageBody + 'static,
{
    type Response = ServiceResponse<BoxBody>;
    type Error = Error;
    type Transform = AuthenticateMiddleware<S>;
    type InitError = ();
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ok(AuthenticateMiddleware {
            service: Rc::new(service),
            jwt_secret: self.jwt_secret.clone(),
        })
    }
}

pub struct AuthenticateMiddleware<S> {
    service: Rc<S>,
    jwt_secret: String,
}

impl<S, B> Service<ServiceRequest> for AuthenticateMiddleware<S>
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
        let jwt_secret = self.jwt_secret.clone();

        Box::pin(async move {
            let token = req.cookie("authToken").map(|c| c.value().to_string());

            let token = match token {
                Some(t) if !t.is_empty() => t,
                _ => {
                    let body =
                        ResponseFormatter::error("Authentication token is required", 401, None);
                    let response = HttpResponse::Unauthorized().json(body);
                    return Ok(req.into_response(response).map_into_boxed_body());
                }
            };

            let decoding_key = DecodingKey::from_secret(jwt_secret.as_bytes());
            let mut validation = Validation::new(Algorithm::HS256);
            validation.validate_exp = true;

            match decode::<JwtClaims>(&token, &decoding_key, &validation) {
                Ok(token_data) => {
                    let claims = token_data.claims;
                    let principal = AuthPrincipal {
                        user_id: claims.user_id,
                        email: claims.email,
                        username: claims.username,
                        role: claims.role,
                        client_id: claims.client_id,
                        can_view_analytics: claims.can_view_analytics,
                    };
                    req.extensions_mut().insert(principal);
                    let res = service.call(req).await?;
                    Ok(res.map_into_boxed_body())
                }
                Err(err) => {
                    use jsonwebtoken::errors::ErrorKind;
                    let message = match err.kind() {
                        ErrorKind::ExpiredSignature => "Token expired",
                        _ => "Invalid token",
                    };
                    let body = ResponseFormatter::error(message, 401, None);
                    let response = HttpResponse::Unauthorized().json(body);
                    Ok(req.into_response(response).map_into_boxed_body())
                }
            }
        })
    }
}
