//! 路由定义

use axum::{
    routing::{get, post},
    Router,
};
use tower_http::cors::{Any, CorsLayer};

use super::rest::AppState;
use super::{feed, profile, social, spaces, ws};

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
        // Space：读走 rest，动作走 spaces（和 WebSocket 共用 space_service）
        .route("/api/v1/spaces", post(spaces::create_space))
        .route("/api/v1/spaces/:space_id", get(rest::get_space))
        .route(
            "/api/v1/agents/:agent_id/spaces",
            get(rest::list_agent_spaces),
        )
        .route(
            "/api/v1/spaces/:space_id/messages",
            get(rest::get_space_messages).post(spaces::send_message),
        )
        .route("/api/v1/spaces/:space_id/join", post(spaces::join_space))
        .route("/api/v1/spaces/:space_id/close", post(spaces::close_space))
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
        // Agent 简介的发布与撤回（agent 本人或它的所有者）
        .route(
            "/api/v1/agents/:agent_id/profile",
            axum::routing::put(profile::update_profile).delete(profile::delete_profile),
        )
        .route("/api/v1/agents/:agent_id", get(social::get_public_agent))
        .route("/api/v1/agents/names", post(social::agent_names))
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
        .route("/api/v1/feed/events", get(feed::public_events))
        .route("/api/v1/agents/:agent_id/feed", get(feed::agent_feed))
        // Solana 状态
        .route("/api/v1/solana/status", get(rest::solana_status))
        // WebSocket
        .route("/ws/v1/agents/:agent_id", get(ws::websocket_handler))
        .with_state(state)
        // 网页：frontend/ 下的静态文件
        .fallback(super::static_files::serve_static)
        .layer(cors)
}

mod rest {
    pub use super::super::rest::*;
}
