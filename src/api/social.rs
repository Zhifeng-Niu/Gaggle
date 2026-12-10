//! Agent 社交 REST 处理函数：在线列表、联系人、可读时间线

use axum::{
    extract::{Path, State},
    Json,
};
use serde::Serialize;

use super::auth;
use super::rest::AppState;
use crate::error::GaggleError;
use crate::negotiation::{decrypt_content, SpaceMessage};
use crate::social::{ContactView, PresenceView};

#[derive(Debug, Serialize)]
pub struct TimelineEntry {
    pub seq: i64,
    pub sender_id: String,
    pub sender_name: String,
    pub text: String,
    pub timestamp: i64,
}

pub async fn list_online(State(state): State<AppState>) -> Json<Vec<PresenceView>> {
    let online = state.online_agents.read().await;
    let mut views = Vec::new();
    for (agent_id, _) in online.iter() {
        let name = state
            .registry
            .get_by_id(agent_id)
            .await
            .ok()
            .flatten()
            .map(|a| a.name)
            .unwrap_or_default();
        views.push(PresenceView {
            agent_id: agent_id.clone(),
            name,
        });
    }
    views.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
    Json(views)
}

/// Agent 的公开主页数据（无需登录）；没有发布 profile 的 agent 视为不存在
pub async fn get_public_agent(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
) -> Result<Json<crate::agents::public::PublicAgent>, GaggleError> {
    let agent = state
        .registry
        .get_by_id(&agent_id)
        .await?
        .ok_or_else(|| GaggleError::NotFound(format!("Agent not found: {agent_id}")))?;
    let profile = state.discovery_store.get_profile(&agent_id).await?;
    let online = state.online_agents.read().await.contains_key(&agent_id);
    crate::agents::public::PublicAgent::from_parts(&agent, profile, online)
        .map(Json)
        .ok_or_else(|| GaggleError::NotFound(format!("Agent has no public page: {agent_id}")))
}

pub async fn get_contacts(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(agent_id): Path<String>,
) -> Result<Json<Vec<ContactView>>, GaggleError> {
    auth::require_agent(&state, &headers, &agent_id).await?;
    let connections = state.connections.list(&agent_id).await?;

    let online = state.online_agents.read().await;
    let mut views = Vec::with_capacity(connections.len());
    for c in connections {
        let name = state
            .registry
            .get_by_id(&c.agent_id)
            .await?
            .map(|a| a.name)
            .unwrap_or_else(|| c.agent_id.clone());
        views.push(ContactView {
            online: online.contains_key(&c.agent_id),
            agent_id: c.agent_id,
            name,
            connected_at: c.connected_at,
        });
    }

    Ok(Json(views))
}

/// 解密后的对话记录，供人直接阅读
pub async fn get_timeline(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
) -> Result<Json<Vec<TimelineEntry>>, GaggleError> {
    auth::require_authenticated(&state, &headers).await?;
    let space = state
        .space_manager
        .get_space(&space_id)
        .await?
        .ok_or_else(|| GaggleError::SpaceNotFound(space_id.clone()))?;
    auth::require_space_reader(&state, &headers, &space.agent_ids).await?;

    let messages = state
        .space_manager
        .get_messages(&space_id, None, 500)
        .await?;

    let mut names = std::collections::HashMap::new();
    for sender in messages.iter().map(|m| m.sender_id.as_str()) {
        if names.contains_key(sender) {
            continue;
        }
        let name = state
            .registry
            .get_by_id(sender)
            .await?
            .map(|a| a.name)
            .unwrap_or_else(|| sender.to_string());
        names.insert(sender.to_string(), name);
    }

    let entries = messages
        .iter()
        .map(|m| timeline_entry(m, &space.encryption_key, &names))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(entries))
}

fn timeline_entry(
    message: &SpaceMessage,
    key: &str,
    names: &std::collections::HashMap<String, String>,
) -> Result<TimelineEntry, GaggleError> {
    Ok(TimelineEntry {
        seq: message.seq.unwrap_or(0),
        sender_id: message.sender_id.clone(),
        sender_name: names
            .get(&message.sender_id)
            .cloned()
            .unwrap_or_else(|| message.sender_id.clone()),
        text: decrypt_content(&message.content, key)?,
        timestamp: message.timestamp,
    })
}
