use actix_web::web;

use application::config::ApiServerConfig;

use crate::handler::{analytics, auth, client, health, ingest};
use crate::middleware::authenticate::Authenticate;
use crate::middleware::rate_limit::RateLimit;

pub fn configure(cfg: &mut web::ServiceConfig, config: &ApiServerConfig) {
    cfg.route("/health", web::get().to(health::health))
        .route("/", web::get().to(health::root));

    cfg.route("/api/hit", web::post().to(ingest::ingest_hit))
        .route("/api/hits", web::post().to(ingest::ingest_batch));

    cfg.service(
        web::scope("/api/auth")
            .wrap(RateLimit::new(&config.rate_limit))
            .route(
                "/onboard-super-admin",
                web::post().to(auth::onboard_super_admin),
            )
            .route("/login", web::post().to(auth::login))
            .route("/logout", web::get().to(auth::logout))
            .service(
                web::scope("")
                    .wrap(Authenticate::new(config))
                    .route("/register", web::post().to(auth::register))
                    .route("/profile", web::get().to(auth::get_profile))
                    .route("/profile", web::put().to(auth::update_profile))
                    .route(
                        "/users/{userId}/deactivate",
                        web::patch().to(auth::deactivate_user),
                    )
                    .route(
                        "/users/{userId}/activate",
                        web::patch().to(auth::activate_user),
                    ),
            ),
    );

    cfg.service(
        web::scope("/api/analytics")
            .wrap(RateLimit::new(&config.rate_limit))
            .wrap(Authenticate::new(config))
            .route("/stats", web::get().to(analytics::get_stats))
            .route("/dashboard", web::get().to(analytics::get_dashboard))
            .route("/apis", web::get().to(analytics::get_endpoint_list))
            .route("/percentiles", web::get().to(analytics::get_endpoint_metrics))
            .route("/services", web::get().to(analytics::get_services)),
    );

    cfg.service(
        web::scope("/api")
            .wrap(RateLimit::new(&config.rate_limit))
            .wrap(Authenticate::new(config))
            .route("/admin/clients", web::get().to(client::get_all_clients))
            .route(
                "/admin/clients/onboard",
                web::post().to(client::create_client),
            )
            .route(
                "/admin/clients/{clientId}/users",
                web::post().to(client::create_client_user),
            )
            .route(
                "/admin/clients/{clientId}/users",
                web::get().to(client::get_client_users),
            )
            .route(
                "/client/users",
                web::get().to(client::get_current_client_users),
            )
            .route(
                "/admin/clients/{clientId}/api/keys",
                web::post().to(client::create_api_key),
            )
            .route(
                "/admin/clients/{clientId}/api/keys",
                web::get().to(client::get_client_api_keys),
            )
            .route(
                "/admin/clients/{client_id}/api/keys/{key_id}",
                web::put().to(client::update_api_key),
            )
            .route(
                "/admin/clients/{client_id}/api/keys/{key_id}",
                web::delete().to(client::delete_api_key),
            )
            .route(
                "/admin/clients/{client_id}/api/keys/{key_id}/deactivate",
                web::patch().to(client::deactivate_api_key),
            )
            .route(
                "/admin/clients/{client_id}/api/keys/{key_id}/activate",
                web::patch().to(client::activate_api_key),
            )
            .route(
                "/admin/clients/{client_id}/api/keys/{key_id}/rotate",
                web::post().to(client::rotate_api_key),
            )
            .route(
                "/admin/clients/{client_id}/api/keys/{key_id}",
                web::get().to(client::get_api_key),
            )
            .route(
                "/admin/clients/{clientId}/config",
                web::get().to(client::get_client_config),
            )
            .route(
                "/admin/clients/{clientId}/config",
                web::put().to(client::update_client_config),
            )
            .route(
                "/client/config",
                web::get().to(client::get_current_client_config),
            )
            .route(
                "/client/config",
                web::put().to(client::update_current_client_config),
            ),
    );
}
