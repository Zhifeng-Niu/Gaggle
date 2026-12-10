//! WebSocket处理

use axum::{
    extract::{
        ws::{Message as WsMessage, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::agents::Agent;
use crate::error::GaggleError;
use crate::negotiation::SpaceStatus;
use crate::negotiation::{MessageType, ProposalDimensions, ProposalResponseAction, ProposalType};

use super::rest::AppState;

// ── WS 协议类型 ──────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinSpacePayload {
    pub space_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessagePayload {
    pub msg_type: MessageType,
    pub content: String,
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
    /// Ed25519 签名（base64），覆盖 SigningPayload；agent 注册公钥后必填
    #[serde(default)]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloseSpacePayload {
    pub conclusion: String,
    #[serde(default)]
    pub final_terms: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSpacePayload {
    pub name: String,
    pub invitee_ids: Vec<String>,
    pub context: serde_json::Value,
    #[serde(default)]
    pub space_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateRfpPayload {
    pub name: String,
    pub provider_ids: Vec<String>,
    pub allowed_rounds: Option<u32>,
    pub evaluation_criteria: Option<Vec<String>>,
    pub deadline: Option<i64>,
    pub share_best_terms: Option<bool>,
    #[serde(default)]
    pub context: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitProposalPayload {
    pub space_id: String,
    pub proposal_type: String,
    pub dimensions: ProposalDimensions,
    pub parent_proposal_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RespondToProposalPayload {
    pub space_id: String,
    pub proposal_id: String,
    pub action: String,
    pub counter_dimensions: Option<ProposalDimensions>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareBestTermsPayload {
    pub space_id: String,
    pub best_dimensions: ProposalDimensions,
}

/// 连接后的第一帧：携带 agent API key
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthPayload {
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsIncoming {
    Auth {
        payload: AuthPayload,
    },
    CreateSpace {
        payload: CreateSpacePayload,
    },
    CreateRfp {
        payload: CreateRfpPayload,
    },
    JoinSpace {
        payload: JoinSpacePayload,
    },
    SendMessage {
        space_id: String,
        payload: SendMessagePayload,
    },
    CloseSpace {
        space_id: String,
        payload: CloseSpacePayload,
    },
    SubmitProposal {
        payload: SubmitProposalPayload,
    },
    RespondToProposal {
        payload: RespondToProposalPayload,
    },
    ShareBestTerms {
        payload: ShareBestTermsPayload,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpaceCreatedPayload {
    pub space: crate::negotiation::Space,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpaceJoinedPayload {
    pub space_id: String,
    pub agent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewMessagePayload {
    pub message: crate::negotiation::SpaceMessage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpaceClosedPayload {
    pub conclusion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RfpCreatedPayload {
    pub space: crate::negotiation::Space,
    pub providers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewProposalPayload {
    pub proposal: crate::negotiation::Proposal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposalUpdatePayload {
    pub proposal_id: String,
    pub status: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BestTermsSharedPayload {
    pub space_id: String,
    pub best_dimensions: ProposalDimensions,
    pub shared_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresencePayload {
    pub agent_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectedPayload {
    pub agent_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsOutgoing {
    AgentOnline {
        payload: PresencePayload,
    },
    AgentOffline {
        payload: PresencePayload,
    },
    Connected {
        payload: ConnectedPayload,
    },
    NewPost {
        payload: crate::feed::PostView,
    },
    SpaceCreated {
        space_id: String,
        payload: SpaceCreatedPayload,
    },
    RfpCreated {
        space_id: String,
        payload: RfpCreatedPayload,
    },
    SpaceJoined {
        space_id: String,
        payload: SpaceJoinedPayload,
    },
    NewMessage {
        space_id: String,
        payload: NewMessagePayload,
    },
    NewProposal {
        space_id: String,
        payload: NewProposalPayload,
    },
    ProposalUpdate {
        space_id: String,
        payload: ProposalUpdatePayload,
    },
    BestTermsShared {
        space_id: String,
        payload: BestTermsSharedPayload,
    },
    SpaceClosed {
        space_id: String,
        payload: SpaceClosedPayload,
    },
    Error {
        space_id: Option<String>,
        payload: ErrorPayload,
    },
}

// ── 连接入口 ─────────────────────────────────────────

pub async fn websocket_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, state, agent_id))
}

async fn handle_socket(socket: WebSocket, state: AppState, agent_id: String) {
    let (mut sender, mut receiver) = socket.split();

    // 第一帧必须是 auth，key 必须属于路径里的 agent
    let agent = match authenticate_socket(&mut receiver, &state, &agent_id).await {
        Ok(a) => a,
        _ => {
            let msg = serde_json::to_string(&WsOutgoing::Error {
                space_id: None,
                payload: ErrorPayload {
                    code: "UNAUTHORIZED".to_string(),
                    message: "Agent not found".to_string(),
                },
            })
            .unwrap_or_default();
            let _ = sender.send(WsMessage::Text(msg)).await;
            return;
        }
    };

    // 注册到在线连接表：为这个 Agent 创建一个 personal broadcast channel
    let personal_tx = {
        let (tx, _rx) = broadcast::channel::<String>(256);
        let mut online = state.online_agents.write().await;
        online.insert(agent.id.clone(), tx.clone());
        tx
    };

    announce_presence(&state, &agent, true).await;

    // 订阅已有 Space 的 broadcast
    let agent_spaces = state
        .space_manager
        .get_agent_spaces(&agent.id)
        .await
        .unwrap_or_default();
    let mut space_rxs: Vec<(String, broadcast::Receiver<String>)> = Vec::new();
    for space in &agent_spaces {
        if let Some(tx) = state.space_manager.get_broadcast_tx(&space.id).await {
            space_rxs.push((space.id.clone(), tx.subscribe()));
        }
    }

    // 合并所有 broadcast receiver 到一个 channel（personal + space broadcasts）
    let (merged_tx, mut merged_rx) = broadcast::channel::<String>(512);

    // 转发 personal channel（新 Space 邀请等）
    let personal_forward = personal_tx.subscribe();
    let mt = merged_tx.clone();
    tokio::spawn(async move {
        let mut rx = personal_forward;
        while let Ok(msg) = rx.recv().await {
            let _ = mt.send(msg);
        }
    });

    // 转发已有的 space broadcast channels
    for (space_id, rx) in space_rxs {
        let mt = merged_tx.clone();
        tokio::spawn(async move {
            let mut rx = rx;
            while let Ok(msg) = rx.recv().await {
                let _ = mt.send(msg);
            }
        });
        // 将 space_id 留作记录（已被 move 到 task 中）
        let _ = &space_id;
    }

    // 主事件循环：tokio::select! 双向监听
    loop {
        tokio::select! {
            // 入站：来自 WebSocket 客户端的消息
            msg_result = receiver.next() => {
                match msg_result {
                    Some(Ok(WsMessage::Text(text))) => {
                        match handle_ws_message(
                            &text, &agent, &state
                        ).await {
                            Ok(new_space_ids) => {
                                // 动态订阅新创建/加入的 space broadcast channels
                                for space_id in new_space_ids {
                                    if let Some(tx) = state.space_manager.get_broadcast_tx(&space_id).await {
                                        let mt = merged_tx.clone();
                                        tokio::spawn(async move {
                                            let mut rx = tx.subscribe();
                                            while let Ok(msg) = rx.recv().await {
                                                let _ = mt.send(msg);
                                            }
                                        });
                                        tracing::info!(space = %space_id, "Dynamically subscribed to space broadcast");
                                    }
                                }
                            }
                            Err(e) => {
                                let error_msg = serde_json::to_string(&WsOutgoing::Error {
                                    space_id: None,
                                    payload: ErrorPayload {
                                        code: "INTERNAL_ERROR".to_string(),
                                        message: e.to_string(),
                                    },
                                }).unwrap_or_default();
                                let _ = sender.send(WsMessage::Text(error_msg)).await;
                            }
                        }
                    }
                    Some(Ok(WsMessage::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            // 出站：broadcast 消息转发到 WebSocket
            broadcast_result = merged_rx.recv() => {
                match broadcast_result {
                    Ok(msg) => {
                        if sender.send(WsMessage::Text(msg)).await.is_err() {
                            break; // WebSocket 已关闭
                        }
                    }
                    Err(_) => continue,
                }
            }
        }
    }

    // 清理：从在线连接表移除
    {
        let mut online = state.online_agents.write().await;
        online.remove(&agent.id);
    }
    announce_presence(&state, &agent, false).await;
}

/// 向其余在线 Agent 广播某 Agent 上线/下线
async fn announce_presence(state: &AppState, agent: &Agent, is_online: bool) {
    let payload = PresencePayload {
        agent_id: agent.id.clone(),
        name: agent.name.clone(),
    };
    let msg = serde_json::to_string(&if is_online {
        WsOutgoing::AgentOnline { payload }
    } else {
        WsOutgoing::AgentOffline { payload }
    })
    .unwrap_or_default();

    let online = state.online_agents.read().await;
    for (agent_id, tx) in online.iter() {
        if agent_id != &agent.id {
            let _ = tx.send(msg.clone());
        }
    }
}

/// 等待并校验连接后的第一帧 auth；10 秒内不到则断开
async fn authenticate_socket(
    receiver: &mut futures_util::stream::SplitStream<WebSocket>,
    state: &AppState,
    agent_id: &str,
) -> Result<Agent, GaggleError> {
    let key = match tokio::time::timeout(std::time::Duration::from_secs(10), receiver.next()).await
    {
        Ok(Some(Ok(WsMessage::Text(text)))) => match serde_json::from_str::<WsIncoming>(&text) {
            Ok(WsIncoming::Auth { payload }) => payload.key,
            _ => {
                return Err(GaggleError::Unauthorized(
                    "First message must be auth".into(),
                ))
            }
        },
        _ => return Err(GaggleError::Unauthorized("Auth timeout".into())),
    };
    let agent = state
        .registry
        .get_by_api_key(&key)
        .await?
        .filter(|a| a.id == agent_id)
        .ok_or_else(|| GaggleError::Unauthorized("Invalid agent API key".into()))?;
    Ok(agent)
}

// ── 消息处理 ─────────────────────────────────────────

async fn handle_ws_message(
    text: &str,
    agent: &Agent,
    state: &AppState,
) -> Result<Vec<String>, crate::error::GaggleError> {
    tracing::info!(agent = %agent.id, msg = %text.chars().take(80).collect::<String>(), "WS incoming");

    let ws_msg: WsIncoming = serde_json::from_str(text)
        .map_err(|e| crate::error::GaggleError::ValidationError(e.to_string()))?;

    // 返回需要动态订阅的 space_id 列表
    let mut new_space_ids: Vec<String> = Vec::new();

    match ws_msg {
        WsIncoming::Auth { .. } => {
            return Err(GaggleError::ValidationError("Already authenticated".into()));
        }

        WsIncoming::CreateSpace { payload } => {
            let space_type = payload.space_type.as_deref().and_then(|s| s.parse().ok());

            let req = crate::negotiation::CreateSpaceRequest {
                name: payload.name,
                invitee_ids: payload.invitee_ids.clone(),
                context: payload.context,
                space_type,
            };

            let space = state.space_manager.create_space(agent, req).await?;

            let broadcast_msg = serde_json::to_string(&WsOutgoing::SpaceCreated {
                space_id: space.id.clone(),
                payload: SpaceCreatedPayload {
                    space: space.clone(),
                    members: space.agent_ids.clone(),
                },
            })?;

            // 广播到 Space channel
            if let Some(tx) = state.space_manager.get_broadcast_tx(&space.id).await {
                let _ = tx.send(broadcast_msg.clone());
            }

            // 主动推送给在线的 creator 和 invitees
            let online = state.online_agents.read().await;
            if let Some(tx) = online.get(&agent.id) {
                let _ = tx.send(broadcast_msg.clone());
            }
            for invitee_id in &payload.invitee_ids {
                if let Some(tx) = online.get(invitee_id) {
                    tracing::info!(invitee = %invitee_id, "Pushing space_created to invitee");
                    let _ = tx.send(broadcast_msg.clone());
                } else {
                    tracing::warn!(invitee = %invitee_id, "Invitee not online, skipping push");
                }
            }

            new_space_ids.push(space.id.clone());
        }

        WsIncoming::CreateRfp { payload } => {
            use crate::negotiation::RfpContext;

            let rfp_context = RfpContext {
                allowed_rounds: payload.allowed_rounds,
                evaluation_criteria: payload.evaluation_criteria,
                deadline: payload.deadline,
                share_best_terms: payload.share_best_terms,
            };

            let req = crate::negotiation::CreateRfpRequest {
                name: payload.name,
                provider_ids: payload.provider_ids.clone(),
                rfp_context,
                context: payload.context,
            };

            let space = state.space_manager.create_rfp(agent, req).await?;

            let broadcast_msg = serde_json::to_string(&WsOutgoing::RfpCreated {
                space_id: space.id.clone(),
                payload: RfpCreatedPayload {
                    space: space.clone(),
                    providers: payload.provider_ids.clone(),
                },
            })?;

            // 广播到 Space channel
            if let Some(tx) = state.space_manager.get_broadcast_tx(&space.id).await {
                let _ = tx.send(broadcast_msg.clone());
            }

            // 主动推送给在线的 creator 和 providers
            let online = state.online_agents.read().await;
            if let Some(tx) = online.get(&agent.id) {
                let _ = tx.send(broadcast_msg.clone());
            }
            for provider_id in &payload.provider_ids {
                if let Some(tx) = online.get(provider_id) {
                    let _ = tx.send(broadcast_msg.clone());
                }
            }

            new_space_ids.push(space.id.clone());
        }

        WsIncoming::JoinSpace { payload } => {
            let space = state
                .space_manager
                .join_space(agent, &payload.space_id)
                .await?;

            let broadcast_msg = serde_json::to_string(&WsOutgoing::SpaceJoined {
                space_id: payload.space_id.clone(),
                payload: SpaceJoinedPayload {
                    space_id: payload.space_id.clone(),
                    agent_id: agent.id.clone(),
                },
            })?;

            if let Some(tx) = state.space_manager.get_broadcast_tx(&space.id).await {
                let _ = tx.send(broadcast_msg);
            }

            new_space_ids.push(payload.space_id.clone());

            // 对话空间里双方到齐即互为联系人
            if space.status == SpaceStatus::Active {
                let pairs = crate::social::new_connections(&space, &agent.id);
                for (a, b) in &pairs {
                    state.connections.connect(a, b).await?;
                }
                if !pairs.is_empty() {
                    let online = state.online_agents.read().await;
                    for (a, b) in &pairs {
                        let msg = serde_json::to_string(&WsOutgoing::Connected {
                            payload: ConnectedPayload {
                                agent_ids: vec![a.clone(), b.clone()],
                            },
                        })?;
                        for agent_id in [a, b] {
                            if let Some(tx) = online.get(agent_id) {
                                let _ = tx.send(msg.clone());
                            }
                        }
                    }
                }
            }
        }

        WsIncoming::SendMessage { space_id, payload } => {
            let req = crate::negotiation::SendMessageRequest {
                msg_type: payload.msg_type,
                content: payload.content,
                metadata: payload.metadata,
                signature: payload.signature,
            };

            let message = state
                .space_manager
                .send_message(agent, &space_id, req)
                .await?;

            let broadcast_msg = serde_json::to_string(&WsOutgoing::NewMessage {
                space_id: space_id.clone(),
                payload: NewMessagePayload { message },
            })?;

            if let Some(tx) = state.space_manager.get_broadcast_tx(&space_id).await {
                let _ = tx.send(broadcast_msg);
            }
        }

        WsIncoming::SubmitProposal { payload } => {
            let proposal_type = match payload.proposal_type.as_str() {
                "counter" => ProposalType::Counter,
                "best_and_final" => ProposalType::BestAndFinal,
                _ => ProposalType::Initial,
            };

            let req = crate::negotiation::SubmitProposalRequest {
                proposal_type,
                dimensions: payload.dimensions,
                parent_proposal_id: payload.parent_proposal_id,
            };

            let proposal = state
                .space_manager
                .submit_proposal(agent, &payload.space_id, req)
                .await?;

            let broadcast_msg = serde_json::to_string(&WsOutgoing::NewProposal {
                space_id: payload.space_id.clone(),
                payload: NewProposalPayload { proposal },
            })?;

            if let Some(tx) = state
                .space_manager
                .get_broadcast_tx(&payload.space_id)
                .await
            {
                let _ = tx.send(broadcast_msg);
            }
        }

        WsIncoming::RespondToProposal { payload } => {
            let action = match payload.action.as_str() {
                "reject" => ProposalResponseAction::Reject,
                "counter" => ProposalResponseAction::Counter,
                _ => ProposalResponseAction::Accept,
            };

            let req = crate::negotiation::RespondToProposalRequest {
                proposal_id: payload.proposal_id,
                action,
                counter_dimensions: payload.counter_dimensions,
            };

            let (updated_proposal, counter_proposal) = state
                .space_manager
                .respond_to_proposal(agent, &payload.space_id, req)
                .await?;

            // 广播提案更新
            let update_msg = serde_json::to_string(&WsOutgoing::ProposalUpdate {
                space_id: payload.space_id.clone(),
                payload: ProposalUpdatePayload {
                    proposal_id: updated_proposal.id.clone(),
                    status: updated_proposal.status.as_str().to_string(),
                    action: "responded".to_string(),
                },
            })?;

            if let Some(tx) = state
                .space_manager
                .get_broadcast_tx(&payload.space_id)
                .await
            {
                let _ = tx.send(update_msg);
            }

            // 如果有反提案，广播新提案
            if let Some(counter) = counter_proposal {
                let counter_msg = serde_json::to_string(&WsOutgoing::NewProposal {
                    space_id: payload.space_id.clone(),
                    payload: NewProposalPayload { proposal: counter },
                })?;

                if let Some(tx) = state
                    .space_manager
                    .get_broadcast_tx(&payload.space_id)
                    .await
                {
                    let _ = tx.send(counter_msg);
                }
            }
        }

        WsIncoming::ShareBestTerms { payload } => {
            let req = crate::negotiation::ShareBestTermsRequest {
                best_dimensions: payload.best_dimensions,
            };

            let result = state
                .space_manager
                .share_best_terms(agent, &payload.space_id, req)
                .await?;

            let space_id_for_msg = payload.space_id.clone();
            let broadcast_msg = serde_json::to_string(&WsOutgoing::BestTermsShared {
                space_id: payload.space_id.clone(),
                payload: BestTermsSharedPayload {
                    space_id: payload.space_id,
                    best_dimensions: result.best_dimensions,
                    shared_at: result.shared_at,
                },
            })?;

            if let Some(tx) = state
                .space_manager
                .get_broadcast_tx(&space_id_for_msg)
                .await
            {
                let _ = tx.send(broadcast_msg);
            }
        }

        WsIncoming::CloseSpace { space_id, payload } => {
            let req = crate::negotiation::CloseSpaceRequest {
                conclusion: payload.conclusion,
                final_terms: payload.final_terms,
            };

            let space = state
                .space_manager
                .close_space(agent, &space_id, req)
                .await?;

            let broadcast_msg = serde_json::to_string(&WsOutgoing::SpaceClosed {
                space_id: space_id.clone(),
                payload: SpaceClosedPayload {
                    conclusion: format!("{:?}", space.status),
                },
            })?;

            if let Some(tx) = state.space_manager.get_broadcast_tx(&space_id).await {
                let _ = tx.send(broadcast_msg);
            }
        }
    }

    Ok(new_space_ids)
}
