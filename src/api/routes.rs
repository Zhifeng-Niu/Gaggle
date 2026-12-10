//! 路由定义

use axum::{
    routing::{get, post},
    Router,
};
use tower_http::cors::{Any, CorsLayer};

use super::rest::AppState;
use super::{feed, social, ws};

pub fn create_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        // 健康检查（公开，无需鉴权）
        .route("/health", get(|| async { "ok" }))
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
        .route(
            "/api/v1/spaces/:space_id/transcript/integrity",
            get(rest::transcript_integrity),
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
        // Agent 社交
        .route("/api/v1/agents/online", get(social::list_online))
        .route(
            "/api/v1/agents/:agent_id/contacts",
            get(social::get_contacts),
        )
        .route(
            "/api/v1/spaces/:space_id/timeline",
            get(social::get_timeline),
        )
        // 供需帖子
        .route("/api/v1/agents/:agent_id/posts", post(feed::create_post))
        .route("/api/v1/feed/timeline", get(feed::public_timeline))
        .route("/api/v1/agents/:agent_id/feed", get(feed::agent_feed))
        // Solana 状态
        .route("/api/v1/solana/status", get(rest::solana_status))
        // WebSocket
        .route("/ws/v1/agents/:agent_id", get(ws::websocket_handler))
        .with_state(state)
        // 网页：frontend/ 下的静态文件，未命中的路径返回 404 页
        .fallback_service(
            tower_http::services::ServeDir::new("frontend")
                .not_found_service(tower_http::services::ServeFile::new("frontend/404.html")),
        )
        .layer(cors)
}

mod rest {
    pub use super::super::rest::*;
}
