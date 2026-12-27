use actix_web::{
    cookie::{time::Duration as CookieDuration, Cookie, SameSite},
    web, HttpResponse,
};

use application::dto::request::auth::{
    LoginRequest, OnboardSuperAdminRequest, RegisterRequest, UpdateProfileRequest,
};
use domain::entities::UserProfileUpdate;
use domain::security::Role;
use domain::UserId;

use crate::error::domain_error_to_response;
use crate::extractors::ValidatedJson;
use crate::middleware::authenticate::CurrentPrincipal;
use crate::response::ResponseFormatter;
use crate::state::HttpAppState;

pub async fn onboard_super_admin(
    state: web::Data<HttpAppState>,
    ValidatedJson(body): ValidatedJson<OnboardSuperAdminRequest>,
) -> HttpResponse {
    match state
        .auth_service
        .onboard_super_admin(&body.username, &body.email, &body.password)
        .await
    {
        Ok(user) => HttpResponse::Created().json(ResponseFormatter::created(
            user,
            "Super admin registered successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn register(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    ValidatedJson(body): ValidatedJson<RegisterRequest>,
) -> HttpResponse {
    let role = body.role.as_deref().unwrap_or(Role::ClientViewer.as_str());

    match state
        .auth_service
        .register(&principal, &body.username, &body.email, &body.password, role)
        .await
    {
        Ok(user) => HttpResponse::Created().json(ResponseFormatter::created(
            user,
            "User registered successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn login(
    state: web::Data<HttpAppState>,
    ValidatedJson(body): ValidatedJson<LoginRequest>,
) -> HttpResponse {
    match state.auth_service.login(&body.email, &body.password).await {
        Ok((user, token)) => {
            let cookie = Cookie::build("authToken", token)
                .path("/")
                .http_only(state.config.cookie.http_only)
                .secure(state.config.cookie.secure)
                .same_site(SameSite::Lax)
                .max_age(CookieDuration::milliseconds(
                    state.config.cookie.expires_in_ms as i64,
                ))
                .finish();

            HttpResponse::Ok()
                .cookie(cookie)
                .json(ResponseFormatter::ok(user, "Login successful"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_profile(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
) -> HttpResponse {
    match state.auth_service.get_profile(&principal.user_id).await {
        Ok(profile) => HttpResponse::Ok().json(ResponseFormatter::ok(
            profile,
            "Profile retrieved successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn update_profile(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    ValidatedJson(body): ValidatedJson<UpdateProfileRequest>,
) -> HttpResponse {
    let updates = UserProfileUpdate {
        username: body.username,
        email: body.email,
    };

    match state
        .auth_service
        .update_profile(&principal.user_id, updates)
        .await
    {
        Ok(profile) => HttpResponse::Ok().json(ResponseFormatter::ok(
            profile,
            "Profile updated successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn deactivate_user(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<String>,
) -> HttpResponse {
    let target_user_id = UserId::new(path.into_inner());

    match state
        .auth_service
        .deactivate_user(&principal, &target_user_id)
        .await
    {
        Ok(user) => {
            HttpResponse::Ok().json(ResponseFormatter::ok(user, "User deactivated successfully"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn activate_user(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<String>,
) -> HttpResponse {
    let target_user_id = UserId::new(path.into_inner());

    match state
        .auth_service
        .activate_user(&principal, &target_user_id)
        .await
    {
        Ok(user) => {
            HttpResponse::Ok().json(ResponseFormatter::ok(user, "User activated successfully"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn logout() -> HttpResponse {
    let cookie = Cookie::build("authToken", "")
        .path("/")
        .http_only(true)
        .max_age(CookieDuration::ZERO)
        .same_site(SameSite::Lax)
        .finish();

    HttpResponse::Ok()
        .cookie(cookie)
        .json(ResponseFormatter::ok(
            serde_json::json!({}),
            "Logout successful",
        ))
}
