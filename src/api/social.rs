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

/// 一次最多查这么多 Agent 名字
const MAX_NAME_LOOKUP: usize = 100;

/// 去重（保持顺序）并限制数量
pub fn unique_ids(ids: &[String]) -> Result<Vec<String>, GaggleError> {
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<String> = ids
        .iter()
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect();
    if unique.len() > MAX_NAME_LOOKUP {
        return Err(GaggleError::ValidationError(format!(
            "at most {MAX_NAME_LOOKUP} ids per request"
        )));
    }
    Ok(unique)
}

#[derive(Debug, serde::Deserialize)]
pub struct NamesBody {
    pub ids: Vec<String>,
}

/// 批量取 Agent 名字（需要登录）。查不到的 id 不出现在结果里
pub async fn agent_names(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<NamesBody>,
) -> Result<Json<std::collections::HashMap<String, String>>, GaggleError> {
    auth::require_authenticated(&state, &headers).await?;
    let mut names = std::collections::HashMap::new();
    for id in unique_ids(&body.ids)? {
        if let Some(agent) = state.registry.get_by_id(&id).await? {
            names.insert(id, agent.name);
        }
    }
    Ok(Json(names))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn deduplicates_and_keeps_order() {
        assert_eq!(
            unique_ids(&ids(&["b", "a", "b"])).unwrap(),
            ids(&["b", "a"])
        );
    }

    #[test]
    fn accepts_an_empty_list() {
        assert_eq!(unique_ids(&[]).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn rejects_more_ids_than_one_lookup_allows() {
        let many: Vec<String> = (0..=MAX_NAME_LOOKUP).map(|i| format!("id{i}")).collect();
        assert!(unique_ids(&many).is_err());
    }

    #[test]
    fn duplicates_do_not_count_towards_the_limit() {
        let mut many: Vec<String> = (0..MAX_NAME_LOOKUP).map(|i| format!("id{i}")).collect();
        many.extend(many.clone());
        assert_eq!(unique_ids(&many).unwrap().len(), MAX_NAME_LOOKUP);
    }
}
