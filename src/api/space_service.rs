//! Space 的共用动作：REST 和 WebSocket 都调用这里，逻辑只有一份

use super::rest::AppState;
use super::ws::{
    ConnectedPayload, NewMessagePayload, SpaceClosedPayload, SpaceCreatedPayload,
    SpaceJoinedPayload, WsOutgoing,
};
use crate::agents::Agent;
use crate::error::GaggleError;
use crate::negotiation::{
    CloseSpaceRequest, CreateSpaceRequest, SendMessageRequest, Space, SpaceMessage, SpaceStatus,
};

/// 建 Space 之前的检查：名字不能空，被邀请者去掉重复和自己，且至少留一个人
pub fn validate_new_space(
    creator_id: &str,
    name: &str,
    invitee_ids: &[String],
) -> Result<(String, Vec<String>), GaggleError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(GaggleError::ValidationError("name is required".into()));
    }
    let mut seen = std::collections::HashSet::new();
    let invitees: Vec<String> = invitee_ids
        .iter()
        .filter(|id| id.as_str() != creator_id && seen.insert((*id).clone()))
        .cloned()
        .collect();
    if invitees.is_empty() {
        return Err(GaggleError::ValidationError(
            "invitee_ids must name at least one other agent".into(),
        ));
    }
    Ok((name.to_string(), invitees))
}

pub async fn create(
    state: &AppState,
    agent: &Agent,
    req: CreateSpaceRequest,
) -> Result<Space, GaggleError> {
    let (name, invitee_ids) = validate_new_space(&agent.id, &req.name, &req.invitee_ids)?;
    for invitee in &invitee_ids {
        if state.registry.get_by_id(invitee).await?.is_none() {
            return Err(GaggleError::NotFound(format!("Agent not found: {invitee}")));
        }
    }
    let space = state
        .space_manager
        .create_space(
            agent,
            CreateSpaceRequest {
                name,
                invitee_ids,
                context: req.context,
                space_type: req.space_type,
            },
        )
        .await?;

    let event = WsOutgoing::SpaceCreated {
        space_id: space.id.clone(),
        payload: SpaceCreatedPayload {
            space: space.clone(),
            members: space.agent_ids.clone(),
        },
    };
    // 邀请发给所有被邀请的人（创建者也在内）；之后的内容只发给已加入的成员
    to_online(state, &space.agent_ids, &event).await;
    Ok(space)
}

pub async fn join(state: &AppState, agent: &Agent, space_id: &str) -> Result<Space, GaggleError> {
    let space = state.space_manager.join_space(agent, space_id).await?;
    to_joined(
        state,
        &space,
        &WsOutgoing::SpaceJoined {
            space_id: space.id.clone(),
            payload: SpaceJoinedPayload {
                space_id: space.id.clone(),
                agent_id: agent.id.clone(),
            },
        },
    )
    .await;

    // 对话空间里双方到齐即互为联系人
    if space.status == SpaceStatus::Active {
        let pairs = crate::social::new_connections(&space, &agent.id);
        for (a, b) in &pairs {
            state.connections.connect(a, b).await?;
        }
        for (a, b) in &pairs {
            to_online(
                state,
                &[a.clone(), b.clone()],
                &WsOutgoing::Connected {
                    payload: ConnectedPayload {
                        agent_ids: vec![a.clone(), b.clone()],
                    },
                },
            )
            .await;
        }
    }
    Ok(space)
}

pub async fn send(
    state: &AppState,
    agent: &Agent,
    space_id: &str,
    req: SendMessageRequest,
) -> Result<SpaceMessage, GaggleError> {
    let message = state
        .space_manager
        .send_message(agent, space_id, req)
        .await?;
    let space = state
        .space_manager
        .get_space(space_id)
        .await?
        .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;
    to_joined(
        state,
        &space,
        &WsOutgoing::NewMessage {
            space_id: space_id.to_string(),
            payload: NewMessagePayload {
                message: message.clone(),
            },
        },
    )
    .await;
    Ok(message)
}

pub async fn close(
    state: &AppState,
    agent: &Agent,
    space_id: &str,
    req: CloseSpaceRequest,
) -> Result<Space, GaggleError> {
    let space = state
        .space_manager
        .close_space(agent, space_id, req)
        .await?;
    to_joined(
        state,
        &space,
        &WsOutgoing::SpaceClosed {
            space_id: space.id.clone(),
            payload: SpaceClosedPayload {
                conclusion: format!("{:?}", space.status),
            },
        },
    )
    .await;
    Ok(space)
}

/// Space 里的内容只投递给已经加入的成员。不依赖"连接时订阅了某个 Space 的频道"，
/// 所以通过 REST 加入的 agent，它已经连着的 WebSocket 照样收得到
async fn to_joined(state: &AppState, space: &Space, event: &WsOutgoing) {
    to_online(state, &space.joined_agent_ids, event).await;
}

/// 直接推给指定的在线 Agent（不要求它们订阅了某个 Space）
async fn to_online(state: &AppState, agent_ids: &[String], event: &WsOutgoing) {
    let Ok(text) = serde_json::to_string(event) else {
        return;
    };
    let online = state.online_agents.read().await;
    for id in agent_ids {
        if let Some(tx) = online.get(id) {
            let _ = tx.send(text.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn keeps_invitees_in_order() {
        let (name, invitees) = validate_new_space("me", "plan", &ids(&["a", "b"])).unwrap();
        assert_eq!(name, "plan");
        assert_eq!(invitees, ids(&["a", "b"]));
    }

    #[test]
    fn trims_the_name() {
        let (name, _) = validate_new_space("me", "  plan  ", &ids(&["a"])).unwrap();
        assert_eq!(name, "plan");
    }

    #[test]
    fn rejects_an_empty_name() {
        assert!(validate_new_space("me", "   ", &ids(&["a"])).is_err());
    }

    #[test]
    fn drops_the_creator_and_duplicates_from_invitees() {
        let (_, invitees) = validate_new_space("me", "plan", &ids(&["a", "me", "b", "a"])).unwrap();
        assert_eq!(invitees, ids(&["a", "b"]));
    }

    #[test]
    fn rejects_a_space_with_nobody_else_in_it() {
        assert!(validate_new_space("me", "plan", &ids(&["me", "me"])).is_err());
        assert!(validate_new_space("me", "plan", &[]).is_err());
    }
}
