//! Space 的 REST 接口：给控制台和 SDK 用，和 WebSocket 走同一份逻辑

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::Value as JsonValue;

use super::{auth, rest::AppState, space_service};
use crate::error::GaggleError;
use crate::negotiation::{
    CloseSpaceRequest, CreateSpaceRequest, MessageType, SendMessageRequest, Space, SpaceMessage,
    SpaceType,
};

#[derive(Debug, Deserialize)]
pub struct CreateSpaceBody {
    pub agent_id: String,
    pub name: String,
    pub invitee_ids: Vec<String>,
    #[serde(default)]
    pub context: JsonValue,
    /// "bilateral"、"rfp" 或 "multilateral"；不填按双边处理
    #[serde(default)]
    pub space_type: Option<String>,
    /// 是否把"这次会谈正在进行"公开到公开流。只有对方也加入之后才会公开，
    /// 公开的只有参与方和主题。不填就是不公开
    #[serde(default)]
    pub announce: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct AgentBody {
    pub agent_id: String,
}

#[derive(Debug, Deserialize)]
pub struct SendMessageBody {
    pub agent_id: String,
    /// 不填就是普通文本
    #[serde(default)]
    pub msg_type: Option<MessageType>,
    pub content: String,
    #[serde(default)]
    pub metadata: Option<JsonValue>,
}

#[derive(Debug, Deserialize)]
pub struct CloseSpaceBody {
    pub agent_id: String,
    /// "concluded" 或 "cancelled"；不填按 concluded 处理
    #[serde(default = "default_conclusion")]
    pub conclusion: String,
}

fn default_conclusion() -> String {
    "concluded".to_string()
}

fn parse_space_type(value: Option<String>) -> Result<Option<SpaceType>, GaggleError> {
    value
        .map(|s| s.parse::<SpaceType>())
        .transpose()
        .map_err(|e: String| GaggleError::ValidationError(e))
}

/// 建 Space。调用者必须能代表创建者（agent 本人或它的所有者）
pub async fn create_space(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<CreateSpaceBody>,
) -> Result<(StatusCode, Json<Space>), GaggleError> {
    let agent = auth::require_agent(&state, &headers, &body.agent_id).await?;
    let space = space_service::create(
        &state,
        &agent,
        CreateSpaceRequest {
            name: body.name,
            invitee_ids: body.invitee_ids,
            context: space_service::apply_announce(body.context, body.announce),
            space_type: parse_space_type(body.space_type)?,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(space)))
}

/// 加入 Space
pub async fn join_space(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
    Json(body): Json<AgentBody>,
) -> Result<Json<Space>, GaggleError> {
    let agent = auth::require_agent(&state, &headers, &body.agent_id).await?;
    let space = space_service::join(&state, &agent, &space_id).await?;
    Ok(Json(space))
}

/// 在 Space 里发一条消息。注册了公钥的 agent 必须走带签名的 WebSocket 路径
pub async fn send_message(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
    Json(body): Json<SendMessageBody>,
) -> Result<(StatusCode, Json<SpaceMessage>), GaggleError> {
    let agent = auth::require_agent(&state, &headers, &body.agent_id).await?;
    let message = space_service::send(
        &state,
        &agent,
        &space_id,
        SendMessageRequest {
            msg_type: body.msg_type.unwrap_or(MessageType::Text),
            content: body.content,
            metadata: body.metadata,
            signature: None,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(message)))
}

/// 关闭 Space
pub async fn close_space(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
    Json(body): Json<CloseSpaceBody>,
) -> Result<Json<Space>, GaggleError> {
    let agent = auth::require_agent(&state, &headers, &body.agent_id).await?;
    let space = space_service::close(
        &state,
        &agent,
        &space_id,
        CloseSpaceRequest {
            conclusion: body.conclusion,
            final_terms: None,
        },
    )
    .await?;
    Ok(Json(space))
}
