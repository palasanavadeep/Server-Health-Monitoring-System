use actix_web::{web, HttpResponse};

use application::dto::request::client::{
    CreateApiKeyRequest, CreateClientRequest, CreateClientUserRequest, RotateApiKeyRequest,
    UpdateApiKeyRequest, UpdateTenantConfigRequest,
};
use domain::{ClientId, KeyId};

use crate::error::domain_error_to_response;
use crate::extractors::ValidatedJson;
use crate::middleware::authenticate::CurrentPrincipal;
use crate::response::ResponseFormatter;
use crate::state::HttpAppState;

pub async fn create_client(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    ValidatedJson(body): ValidatedJson<CreateClientRequest>,
) -> HttpResponse {
    match state
        .organization_service
        .create_client(&principal, body)
        .await
    {
        Ok(client) => HttpResponse::Created().json(ResponseFormatter::created(
            client,
            "Client created successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_all_clients(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
) -> HttpResponse {
    match state.organization_service.get_all_clients(&principal).await {
        Ok(clients) => HttpResponse::Ok().json(ResponseFormatter::ok(
            clients,
            "Clients fetched successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn create_client_user(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<String>,
    ValidatedJson(body): ValidatedJson<CreateClientUserRequest>,
) -> HttpResponse {
    let client_id = ClientId::new(path.into_inner());

    match state
        .organization_service
        .create_client_user(&principal, &client_id, body)
        .await
    {
        Ok(user_resp) => HttpResponse::Created().json(ResponseFormatter::created(
            user_resp,
            "Client user created successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_client_users(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<String>,
) -> HttpResponse {
    let client_id = ClientId::new(path.into_inner());

    match state
        .organization_service
        .get_client_users(&principal, &client_id)
        .await
    {
        Ok(users) => HttpResponse::Ok().json(ResponseFormatter::ok(
            users,
            "Client users fetched successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_current_client_users(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
) -> HttpResponse {
    let client_id = match principal.require_own_client_id() {
        Ok(cid) => cid.clone(),
        Err(e) => return domain_error_to_response(&e),
    };

    match state
        .organization_service
        .get_client_users(&principal, &client_id)
        .await
    {
        Ok(users) => HttpResponse::Ok().json(ResponseFormatter::ok(
            users,
            "Client users fetched successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn create_api_key(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<String>,
    ValidatedJson(body): ValidatedJson<CreateApiKeyRequest>,
) -> HttpResponse {
    let client_id = ClientId::new(path.into_inner());

    match state
        .api_key_service
        .create_api_key(&principal, &client_id, body)
        .await
    {
        Ok(api_key) => HttpResponse::Created().json(ResponseFormatter::created(
            api_key,
            "API key created successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_client_api_keys(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<String>,
) -> HttpResponse {
    let client_id = ClientId::new(path.into_inner());

    match state
        .api_key_service
        .get_client_api_keys(&principal, &client_id)
        .await
    {
        Ok(keys) => {
            HttpResponse::Ok().json(ResponseFormatter::ok(keys, "API key fetched successfully"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

#[derive(serde::Deserialize)]
pub struct ClientKeyPath {
    pub client_id: String,
    pub key_id: String,
}

pub async fn update_api_key(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientKeyPath>,
    ValidatedJson(body): ValidatedJson<UpdateApiKeyRequest>,
) -> HttpResponse {
    let params = path.into_inner();
    let client_id = ClientId::new(params.client_id);
    let key_id = KeyId::new(params.key_id);

    match state
        .api_key_service
        .update_api_key(&principal, &client_id, &key_id, body)
        .await
    {
        Ok(Some(updated)) => HttpResponse::Ok().json(ResponseFormatter::ok(
            updated,
            "API key updated successfully",
        )),
        Ok(None) => {
            HttpResponse::NotFound().json(ResponseFormatter::not_found("API key not found"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn delete_api_key(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientKeyPath>,
) -> HttpResponse {
    let params = path.into_inner();
    let client_id = ClientId::new(params.client_id);
    let key_id = KeyId::new(params.key_id);

    match state
        .api_key_service
        .delete_api_key(&principal, &client_id, &key_id)
        .await
    {
        Ok(_) => HttpResponse::Ok().json(ResponseFormatter::ok(
            serde_json::json!({}),
            "API key deleted successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn deactivate_api_key(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientKeyPath>,
) -> HttpResponse {
    let params = path.into_inner();
    let client_id = ClientId::new(params.client_id);
    let key_id = KeyId::new(params.key_id);

    match state
        .api_key_service
        .toggle_api_key_status(&principal, &client_id, &key_id, false)
        .await
    {
        Ok(Some(updated)) => HttpResponse::Ok().json(ResponseFormatter::ok(
            updated,
            "API key deactivated successfully",
        )),
        Ok(None) => {
            HttpResponse::NotFound().json(ResponseFormatter::not_found("API key not found"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn activate_api_key(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientKeyPath>,
) -> HttpResponse {
    let params = path.into_inner();
    let client_id = ClientId::new(params.client_id);
    let key_id = KeyId::new(params.key_id);

    match state
        .api_key_service
        .toggle_api_key_status(&principal, &client_id, &key_id, true)
        .await
    {
        Ok(Some(updated)) => HttpResponse::Ok().json(ResponseFormatter::ok(
            updated,
            "API key activated successfully",
        )),
        Ok(None) => {
            HttpResponse::NotFound().json(ResponseFormatter::not_found("API key not found"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn rotate_api_key(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientKeyPath>,
    ValidatedJson(body): ValidatedJson<RotateApiKeyRequest>,
) -> HttpResponse {
    let params = path.into_inner();
    let client_id = ClientId::new(params.client_id);
    let key_id = KeyId::new(params.key_id);

    match state
        .api_key_service
        .rotate_api_key(&principal, &client_id, &key_id, body)
        .await
    {
        Ok(Some(updated)) => HttpResponse::Ok().json(ResponseFormatter::ok(
            updated,
            "API key rotated successfully",
        )),
        Ok(None) => {
            HttpResponse::NotFound().json(ResponseFormatter::not_found("API key not found"))
        }
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_api_key(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientKeyPath>,
) -> HttpResponse {
    let params = path.into_inner();
    let client_id = ClientId::new(params.client_id);
    let key_id = KeyId::new(params.key_id);

    match state
        .api_key_service
        .get_api_key_details(&principal, &client_id, &key_id)
        .await
    {
        Ok(api_key) => HttpResponse::Ok().json(ResponseFormatter::ok(
            api_key,
            "API key details retrieved successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

#[derive(serde::Deserialize)]
pub struct ClientIdParam {
    #[serde(alias = "clientId")]
    pub client_id: String,
}

pub async fn get_client_config(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientIdParam>,
) -> HttpResponse {
    let client_id = ClientId::new(path.into_inner().client_id);

    match state
        .tenant_config_service
        .get_config_for_principal(&principal, &client_id)
        .await
    {
        Ok(config) => HttpResponse::Ok().json(ResponseFormatter::ok(
            config,
            "Tenant config retrieved successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn update_client_config(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    path: web::Path<ClientIdParam>,
    ValidatedJson(body): ValidatedJson<UpdateTenantConfigRequest>,
) -> HttpResponse {
    let client_id = ClientId::new(path.into_inner().client_id);

    match state
        .tenant_config_service
        .update_config_for_principal(&principal, &client_id, body)
        .await
    {
        Ok(cfg) => HttpResponse::Ok().json(ResponseFormatter::ok(
            cfg,
            "Tenant config updated successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn get_current_client_config(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
) -> HttpResponse {
    let client_id = match principal.require_own_client_id() {
        Ok(cid) => cid.clone(),
        Err(e) => return domain_error_to_response(&e),
    };

    match state
        .tenant_config_service
        .get_config_for_principal(&principal, &client_id)
        .await
    {
        Ok(config) => HttpResponse::Ok().json(ResponseFormatter::ok(
            config,
            "Tenant config retrieved successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}

pub async fn update_current_client_config(
    state: web::Data<HttpAppState>,
    CurrentPrincipal(principal): CurrentPrincipal,
    ValidatedJson(body): ValidatedJson<UpdateTenantConfigRequest>,
) -> HttpResponse {
    let client_id = match principal.require_own_client_id() {
        Ok(cid) => cid.clone(),
        Err(e) => return domain_error_to_response(&e),
    };

    match state
        .tenant_config_service
        .update_config_for_principal(&principal, &client_id, body)
        .await
    {
        Ok(cfg) => HttpResponse::Ok().json(ResponseFormatter::ok(
            cfg,
            "Tenant config updated successfully",
        )),
        Err(e) => domain_error_to_response(&e),
    }
}
