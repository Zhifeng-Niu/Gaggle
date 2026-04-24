//! 路由定义

use axum::{
    routing::{get, post},
    Router,
};
use tower_http::cors::{Any, CorsLayer};

use super::rest::AppState;
use super::ws;

pub fn create_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        // 用户账户
        .route("/api/v1/users/register", post(rest::register_user))
        .route("/api/v1/users/login", post(rest::login_user))
        .route("/api/v1/users/me", get(rest::get_me))
        .route("/api/v1/users/me/agents", get(rest::get_my_agents))
        // Agent 注册
        .route("/api/v1/agents/register", post(rest::register_agent))
        // Space
        .route("/api/v1/spaces/:space_id", get(rest::get_space))
        .route(
            "/api/v1/agents/:agent_id/spaces",
            get(rest::list_agent_spaces),
        )
        .route(
            "/api/v1/spaces/:space_id/messages",
            get(rest::get_space_messages),
        )
        .route(
            "/api/v1/spaces/:space_id/evidence",
            post(rest::submit_evidence),
        )
        // Provider Discovery
        .route("/api/v1/providers/search", get(rest::search_providers))
        .route(
            "/api/v1/providers/:agent_id/profile",
            get(rest::get_provider_profile),
        )
        .route(
            "/api/v1/providers/me/profile",
            axum::routing::put(rest::update_provider_profile),
        )
        // Reputation
        .route(
            "/api/v1/agents/:agent_id/reputation",
            get(rest::get_agent_reputation),
        )
        .route("/api/v1/spaces/:space_id/rate", post(rest::rate_agent))
        // Solana 状态
        .route("/api/v1/solana/status", get(rest::solana_status))
        // WebSocket
        .route("/ws/v1/agents/:agent_id", get(ws::websocket_handler))
        .with_state(state)
        .layer(cors)
}

mod rest {
    pub use super::super::rest::*;
}
