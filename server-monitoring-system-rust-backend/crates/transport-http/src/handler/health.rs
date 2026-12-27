use actix_web::{web, HttpResponse};
use futures::future::join_all;
use serde_json::Map;

use resilience::CircuitState;

use crate::state::HttpAppState;

pub async fn health(state: web::Data<HttpAppState>) -> HttpResponse {
    let (cb_state, cb_failures, cb_successes) = state.circuit_breaker.get_stats();

    let check_results = join_all(state.health_checks.iter().map(|c| c.check())).await;

    let mut all_healthy = cb_state == CircuitState::Closed;
    let mut components = Map::new();

    for res in check_results {
        if !res.healthy {
            all_healthy = false;
        }
        components.insert(res.name, serde_json::json!({ "status": res.status }));
    }

    components.insert(
        "circuit_breaker".to_string(),
        serde_json::json!({
            "state": format!("{:?}", cb_state),
            "failures": cb_failures,
            "successes": cb_successes
        }),
    );

    let payload = serde_json::json!({
        "status": if all_healthy { "healthy" } else { "degraded" },
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "uptime": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        "components": components
    });

    if all_healthy {
        HttpResponse::Ok().json(payload)
    } else {
        HttpResponse::ServiceUnavailable().json(payload)
    }
}

pub async fn root() -> HttpResponse {
    HttpResponse::Ok().json(serde_json::json!({
        "service": "Server Monitoring System",
        "version": "2.0.0",
        "endpoints": {
            "health": "/health",
            "auth": "/api/auth",
            "admin": "/api/admin",
            "ingest": "/api/hit",
            "analytics": "/api/analytics"
        }
    }))
}
