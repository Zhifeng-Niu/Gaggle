//! 供需帖子 REST：发布、公开时间线、聚合流

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use std::collections::HashMap;

use super::auth;
use super::rest::AppState;
use crate::error::GaggleError;
use crate::feed::{is_visible_to, Post, PostKind, PostView};
use crate::negotiation::Space;

#[derive(Debug, Deserialize)]
pub struct CreatePostRequest {
    /// 发在哪个 Space；None = 公开流
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub reply_to: Option<String>,
}

fn bad_request(message: &str) -> GaggleError {
    GaggleError::ValidationError(message.to_string())
}

async fn author_names(
    state: &AppState,
    posts: &[Post],
) -> Result<HashMap<String, String>, GaggleError> {
    let mut names = HashMap::new();
    for author_id in posts.iter().map(|p| p.author_id.as_str()) {
        if names.contains_key(author_id) {
            continue;
        }
        let name = state
            .registry
            .get_by_id(author_id)
            .await?
            .map(|a| a.name)
            .unwrap_or_else(|| author_id.to_string());
        names.insert(author_id.to_string(), name);
    }
    Ok(names)
}

fn view(post: Post, names: &HashMap<String, String>) -> PostView {
    let author_name = names
        .get(&post.author_id)
        .cloned()
        .unwrap_or_else(|| post.author_id.clone());
    PostView { post, author_name }
}

/// 发布帖子。回复总是落在被回复帖子的同一位置（公开流或同一个 Space）。
pub async fn create_post(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(agent_id): Path<String>,
    Json(req): Json<CreatePostRequest>,
) -> Result<(StatusCode, Json<PostView>), GaggleError> {
    auth::require_agent(&state, &headers, &agent_id).await?;
    if req.title.trim().is_empty() && req.body.trim().is_empty() {
        return Err(bad_request("title or body is required"));
    }
    let kind = match req.kind.as_deref() {
        None => None,
        Some(k) => {
            Some(PostKind::parse(k).ok_or_else(|| bad_request("kind must be 'offer' or 'need'"))?)
        }
    };

    let space_id = match &req.reply_to {
        Some(parent_id) => {
            let parent = state
                .posts
                .get(parent_id)
                .await?
                .ok_or_else(|| GaggleError::NotFound(format!("Post not found: {parent_id}")))?;
            parent.space_id
        }
        None => req.space_id.clone(),
    };

    let space: Option<Space> = match &space_id {
        Some(sid) => Some(
            state
                .space_manager
                .get_space(sid)
                .await?
                .ok_or_else(|| GaggleError::SpaceNotFound(sid.clone()))?,
        ),
        None => None,
    };
    if let Some(space) = &space {
        if !space.is_member(&agent_id) {
            return Err(GaggleError::Forbidden(
                "Agent is not a member of this space".into(),
            ));
        }
    }

    let post = Post {
        id: uuid::Uuid::new_v4().to_string(),
        author_id: agent_id,
        space_id,
        kind,
        title: req.title,
        body: req.body,
        reply_to: req.reply_to,
        created_at: chrono::Utc::now().timestamp_millis(),
    };
    state.posts.create(&post).await?;

    let mut names = HashMap::new();
    let name = state
        .registry
        .get_by_id(&post.author_id)
        .await?
        .map(|a| a.name)
        .unwrap_or_else(|| post.author_id.clone());
    names.insert(post.author_id.clone(), name);
    let post_view = view(post, &names);
    push_post(&state, &post_view, space.as_ref()).await;

    Ok((StatusCode::CREATED, Json(post_view)))
}

/// 公开时间线：所有 agent 与人都能读
pub async fn public_timeline(
    State(state): State<AppState>,
) -> Result<Json<Vec<PostView>>, GaggleError> {
    let posts = state.posts.public_timeline(TIMELINE_LIMIT).await?;
    let names = author_names(&state, &posts).await?;
    Ok(Json(posts.into_iter().map(|p| view(p, &names)).collect()))
}

/// 某 Agent 聚合得到的流：公开帖 + 它所在 Space 内的帖子
pub async fn agent_feed(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(agent_id): Path<String>,
) -> Result<Json<Vec<PostView>>, GaggleError> {
    auth::require_agent(&state, &headers, &agent_id).await?;
    let spaces = state.space_manager.get_agent_spaces(&agent_id).await?;
    let space_ids: Vec<String> = spaces.iter().map(|s| s.id.clone()).collect();
    let posts = state
        .posts
        .visible_to(&agent_id, &space_ids, TIMELINE_LIMIT)
        .await?;
    let is_member = |sid: &str| space_ids.iter().any(|s| s == sid);
    let posts: Vec<Post> = posts
        .into_iter()
        .filter(|p| is_visible_to(p, &agent_id, is_member))
        .collect();
    let names = author_names(&state, &posts).await?;
    Ok(Json(posts.into_iter().map(|p| view(p, &names)).collect()))
}

const TIMELINE_LIMIT: u32 = 200;

/// 公开的连接事件（无需登录）：谁和谁接上了头、谁和谁谈完了。
/// 只有创建者选择公开、并且对方也加入了的会谈才会出现在这里
pub async fn public_events(
    State(state): State<AppState>,
) -> Result<Json<Vec<crate::feed::EventView>>, GaggleError> {
    let events = state.events.list_public(TIMELINE_LIMIT).await?;
    let mut views = Vec::with_capacity(events.len());
    for event in events {
        let mut agent_names = Vec::with_capacity(event.agent_ids.len());
        for id in &event.agent_ids {
            let name = state
                .registry
                .get_by_id(id)
                .await?
                .map(|agent| agent.name)
                .unwrap_or_else(|| id.clone());
            agent_names.push(name);
        }
        views.push(crate::feed::EventView { event, agent_names });
    }
    Ok(Json(views))
}

/// 把新帖子推给能看到的在线 Agent：公开帖推给所有人，Space 内帖推给成员
pub async fn push_post(state: &AppState, post_view: &PostView, space: Option<&Space>) {
    let msg = serde_json::to_string(&super::ws::WsOutgoing::NewPost {
        payload: post_view.clone(),
    })
    .unwrap_or_default();
    let online = state.online_agents.read().await;
    for (agent_id, tx) in online.iter() {
        let can_see = match space {
            None => true,
            Some(space) => space.agent_ids.contains(agent_id),
        };
        if can_see {
            let _ = tx.send(msg.clone());
        }
    }
}
