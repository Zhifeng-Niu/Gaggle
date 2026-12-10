//! REST API处理函数

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};

use super::auth;
use crate::agents::{AgentRegistry, RegisterRequest, RegisterResponse};
use crate::discovery::{
    DiscoveryProfile, DiscoveryStore, ProviderSearchQuery, UpdateProfileRequest,
};
use crate::error::GaggleError;
use crate::feed::PostStore;
use crate::negotiation::{Space, SpaceManager, SpaceMessage};
use crate::reputation::{
    calculator::ReputationCalculator, EventType, Outcome, RateResponse, ReputationDetail,
    ReputationEvent, ReputationStore,
};
use crate::social::ConnectionStore;
use crate::users::{
    User, UserLoginRequest, UserLoginResponse, UserRegisterRequest, UserRegisterResponse, UserStore,
};

/// 在线 WebSocket 连接表：agent_id → broadcast::Sender
/// 用于向指定 Agent 推送消息（如新 Space 邀请通知）
pub type OnlineAgents = Arc<RwLock<HashMap<String, broadcast::Sender<String>>>>;

#[derive(Clone)]
pub struct AppState {
    pub registry: Arc<AgentRegistry>,
    pub space_manager: Arc<SpaceManager>,
    pub user_store: Arc<UserStore>,
    pub discovery_store: Arc<DiscoveryStore>,
    pub reputation_store: Arc<ReputationStore>,
    /// 在线 Agent 连接表
    pub online_agents: OnlineAgents,
    /// 联系人关系
    pub connections: Arc<ConnectionStore>,
    /// 供需帖子
    pub posts: Arc<PostStore>,
    /// 公开的连接事件
    pub events: Arc<crate::feed::EventStore>,
}

pub async fn register_agent(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(req): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<RegisterResponse>), GaggleError> {
    // 可选：如果带 usr_ Bearer token，关联到用户
    let user_id = extract_user_id(&state, &headers).await?;
    let response = state.registry.register(req, user_id).await?;
    Ok((StatusCode::CREATED, Json(response)))
}

/// 用户注册
pub async fn register_user(
    State(state): State<AppState>,
    Json(req): Json<UserRegisterRequest>,
) -> Result<(StatusCode, Json<UserRegisterResponse>), GaggleError> {
    let response = state.user_store.register(req).await?;
    Ok((StatusCode::CREATED, Json(response)))
}

/// 用户登录
pub async fn login_user(
    State(state): State<AppState>,
    Json(req): Json<UserLoginRequest>,
) -> Result<Json<UserLoginResponse>, GaggleError> {
    let response = state.user_store.login(req).await?;
    Ok(Json(response))
}

/// 获取当前用户信息
pub async fn get_me(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<User>, GaggleError> {
    let user = extract_user(&state, &headers).await?;
    Ok(Json(user))
}

/// 获取当前用户的 Agent 列表
pub async fn get_my_agents(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<crate::agents::Agent>>, GaggleError> {
    let user = extract_user(&state, &headers).await?;
    let agents = state.registry.list_user_agents(&user.id).await?;
    Ok(Json(agents))
}

/// 从 Bearer token 提取 user_id（可选，用于 Agent 注册时关联用户）
async fn extract_user_id(
    state: &AppState,
    headers: &axum::http::HeaderMap,
) -> Result<Option<String>, GaggleError> {
    let api_key = extract_bearer(headers)?;
    if api_key.starts_with("usr_") {
        let user = state
            .user_store
            .get_by_api_key(&api_key)
            .await?
            .ok_or_else(|| GaggleError::Unauthorized("Invalid user API key".to_string()))?;
        Ok(Some(user.id))
    } else {
        Ok(None)
    }
}

/// 从 Bearer token 提取并验证用户（必须）
async fn extract_user(
    state: &AppState,
    headers: &axum::http::HeaderMap,
) -> Result<User, GaggleError> {
    let api_key = extract_bearer(headers)?;
    if !api_key.starts_with("usr_") {
        return Err(GaggleError::Unauthorized(
            "User API key required".to_string(),
        ));
    }
    state
        .user_store
        .get_by_api_key(&api_key)
        .await?
        .ok_or_else(|| GaggleError::Unauthorized("Invalid user API key".to_string()))
}

/// 从 Authorization header 提取 Bearer token
fn extract_bearer(headers: &axum::http::HeaderMap) -> Result<String, GaggleError> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").map(|s| s.to_string()));

    match token {
        Some(t) => Ok(t),
        None => Ok(String::new()),
    }
}

pub async fn get_space(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
) -> Result<Json<Space>, GaggleError> {
    auth::require_authenticated(&state, &headers).await?;
    let space = state
        .space_manager
        .get_space(&space_id)
        .await?
        .ok_or(GaggleError::SpaceNotFound(space_id))?;
    auth::require_space_reader(&state, &headers, &space.agent_ids).await?;
    Ok(Json(space))
}

pub async fn list_agent_spaces(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(agent_id): Path<String>,
) -> Result<Json<Vec<Space>>, GaggleError> {
    auth::require_agent(&state, &headers, &agent_id).await?;
    let spaces = state.space_manager.get_agent_spaces(&agent_id).await?;
    Ok(Json(spaces))
}

#[derive(Deserialize)]
pub struct MessagesQuery {
    after: Option<i64>,
    limit: Option<u32>,
}

pub async fn get_space_messages(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
    Query(query): Query<MessagesQuery>,
) -> Result<Json<Vec<SpaceMessage>>, GaggleError> {
    auth::require_authenticated(&state, &headers).await?;
    let space = state
        .space_manager
        .get_space(&space_id)
        .await?
        .ok_or_else(|| GaggleError::SpaceNotFound(space_id.clone()))?;
    auth::require_space_reader(&state, &headers, &space.agent_ids).await?;
    let limit = query.limit.unwrap_or(50).min(100);
    let messages = state
        .space_manager
        .get_messages(&space_id, query.after, limit)
        .await?;
    Ok(Json(messages))
}

#[derive(Debug, Deserialize)]
pub struct EvidenceRequest {
    pub evidence_type: String,
    pub hash: String,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, serde::Serialize)]
pub struct EvidenceResponse {
    pub tx_signature: String,
    pub slot: u64,
    pub confirmed_at: i64,
}

pub async fn submit_evidence(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
    Json(req): Json<EvidenceRequest>,
) -> Result<Json<EvidenceResponse>, GaggleError> {
    auth::require_authenticated(&state, &headers).await?;
    let space = state
        .space_manager
        .get_space(&space_id)
        .await?
        .ok_or_else(|| GaggleError::SpaceNotFound(space_id.clone()))?;
    auth::require_member_agent(&state, &headers, &space.agent_ids).await?;

    let evidence_type = match req.evidence_type.as_str() {
        "session_hash" => crate::solana::evidence::EvidenceType::SessionHash,
        "final_agreement" => crate::solana::evidence::EvidenceType::FinalAgreement,
        _ => {
            return Err(GaggleError::ValidationError(
                "evidence_type must be 'session_hash' or 'final_agreement'".to_string(),
            ))
        }
    };

    let client = crate::solana::evidence::SolanaEvidenceClient::from_env().map_err(|e| {
        tracing::warn!("Solana client init failed, using simulated: {}", e);
        e
    })?;

    let (tx_signature, slot) = client.submit_evidence(&space_id, &evidence_type, &req.hash)?;

    Ok(Json(EvidenceResponse {
        tx_signature,
        slot,
        confirmed_at: Utc::now().timestamp_millis(),
    }))
}

// ==================== Solana Status ====================

#[derive(Debug, serde::Serialize)]
pub struct SolanaStatus {
    pub network: String,
    pub payer_pubkey: String,
    pub status: String,
}

pub async fn solana_status() -> Json<SolanaStatus> {
    let client = crate::solana::evidence::SolanaEvidenceClient::from_env();

    match client {
        Ok(client) => {
            let payer_pubkey = client.payer_pubkey().to_string();
            let balance = client.get_balance().ok();
            let status = format!("connected (balance: {} lamports)", balance.unwrap_or(0));

            Json(SolanaStatus {
                network: "devnet".to_string(),
                payer_pubkey,
                status,
            })
        }
        Err(e) => Json(SolanaStatus {
            network: "devnet".to_string(),
            payer_pubkey: "not configured".to_string(),
            status: format!("error: {}", e),
        }),
    }
}

// ==================== Discovery API ====================

/// 搜索 Provider
pub async fn search_providers(
    State(state): State<AppState>,
    Query(query): Query<ProviderSearchQuery>,
) -> Result<Json<Vec<DiscoveryProfile>>, GaggleError> {
    let profiles = state.discovery_store.search_providers(&query).await?;
    Ok(Json(profiles))
}

/// 获取 Provider Discovery Profile 详情
pub async fn get_provider_profile(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
) -> Result<Json<DiscoveryProfile>, GaggleError> {
    let profile = state
        .discovery_store
        .get_profile(&agent_id)
        .await?
        .ok_or_else(|| {
            GaggleError::NotFound(format!("Provider profile not found: {}", agent_id))
        })?;
    Ok(Json(profile))
}

/// Provider 更新自己的 Discovery Profile（需要 gag_ agent key 鉴权）
pub async fn update_provider_profile(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(req): Json<UpdateProfileRequest>,
) -> Result<Json<DiscoveryProfile>, GaggleError> {
    // 验证 Agent API Key（必须是 gag_ 开头）
    let api_key = extract_bearer(&headers)?;
    if !api_key.starts_with("gag_") {
        return Err(GaggleError::Unauthorized(
            "Agent API key required (gag_*)".to_string(),
        ));
    }

    // 获取 Agent 信息
    let agent = state
        .registry
        .get_by_api_key(&api_key)
        .await?
        .ok_or_else(|| GaggleError::Unauthorized("Invalid agent API key".to_string()))?;

    // 更新或创建 Discovery Profile
    let profile = state.discovery_store.upsert_profile(&agent.id, req).await?;

    Ok(Json(profile))
}

// ==================== Reputation API ====================

/// 获取 Agent 的信誉详情
pub async fn get_agent_reputation(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
) -> Result<Json<ReputationDetail>, GaggleError> {
    let calculator = ReputationCalculator::new(state.reputation_store.clone());
    let (summary, recent_events) = calculator.get_detail(&agent_id, 10).await?;

    Ok(Json(ReputationDetail {
        summary,
        recent_events,
    }))
}

/// 为 Space 结束后评分（需要 usr_ 或 gag_ key 鉴权）
#[derive(Debug, Deserialize)]
pub struct RateRequest {
    pub agent_id: String,
    pub space_id: String,
    pub event_type: EventType,
    pub outcome: Outcome,
    pub rating: Option<i32>,
    pub counterparty_id: String,
}

pub async fn rate_agent(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(req): Json<RateRequest>,
) -> Result<(StatusCode, Json<RateResponse>), GaggleError> {
    auth::require_authenticated(&state, &headers).await?;
    // 评分者必须是 Space 成员（或成员的所有者）
    let space = state
        .space_manager
        .get_space(&req.space_id)
        .await?
        .ok_or_else(|| GaggleError::SpaceNotFound(req.space_id.clone()))?;
    let rater = auth::require_member_agent(&state, &headers, &space.agent_ids).await?;
    if !space.agent_ids.contains(&req.agent_id) {
        return Err(GaggleError::ValidationError(
            "Rated agent is not a member of this space".into(),
        ));
    }
    if rater.id == req.agent_id {
        return Err(GaggleError::ValidationError("Cannot rate yourself".into()));
    }

    // 验证评分范围
    ReputationEvent::validate_rating(req.rating)?;

    // 检查是否已经评分过
    let already_rated = state
        .reputation_store
        .has_rating_for_space(&req.agent_id, &req.space_id)
        .await?;
    if already_rated {
        return Err(GaggleError::ValidationError(
            "Already rated for this space".to_string(),
        ));
    }

    // 创建信誉事件
    let event = ReputationEvent::new(
        req.agent_id.clone(),
        req.space_id,
        req.event_type,
        req.outcome,
        req.rating,
        req.counterparty_id,
    );

    state.reputation_store.create_event(event.clone()).await?;

    // 重新计算信誉评分
    let calculator = ReputationCalculator::new(state.reputation_store.clone());
    let summary = calculator.recalculate(&req.agent_id).await?;

    Ok((
        StatusCode::CREATED,
        Json(RateResponse {
            event_id: event.id,
            agent_id: req.agent_id,
            new_reputation_score: summary.reputation_score,
        }),
    ))
}

// ==================== Transcript Integrity ====================

/// transcript 完整性报告
#[derive(Debug, serde::Serialize)]
pub struct TranscriptIntegrityReport {
    pub space_id: String,
    pub total_messages: usize,
    pub chained_messages: usize,
    /// 哈希链是否完整（无断链/篡改/空洞）
    pub chain_valid: bool,
    /// 已签名消息的签名是否全部通过
    pub signatures_valid: bool,
    pub issues: Vec<crate::negotiation::integrity::ChainIssue>,
}

/// 校验 Space 的 transcript 完整性：重算哈希链 + 逐条验签。
/// 任何一方（或审计方）可随时调用，重放得到同一结果。
pub async fn transcript_integrity(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(space_id): Path<String>,
) -> Result<Json<TranscriptIntegrityReport>, GaggleError> {
    auth::require_authenticated(&state, &headers).await?;
    use crate::negotiation::integrity;

    let space = state
        .space_manager
        .get_space(&space_id)
        .await?
        .ok_or_else(|| GaggleError::SpaceNotFound(space_id.clone()))?;
    auth::require_space_reader(&state, &headers, &space.agent_ids).await?;

    let entries = state.space_manager.get_chain_entries(&space_id).await?;

    // 预解析参与方公钥（registry 查询是异步的，验证闭包内不能 await）
    let mut pubkeys: HashMap<String, String> = HashMap::new();
    let senders: std::collections::HashSet<String> = entries
        .iter()
        .map(|e| e.payload.sender_id.clone())
        .collect();
    for sender in senders {
        if let Ok(Some(agent)) = state.registry.get_by_id(&sender).await {
            if let Some(pk) = agent.public_key {
                pubkeys.insert(sender, pk);
            }
        }
    }

    let genesis = integrity::genesis_hash(&space.id, space.created_at);
    let issues = integrity::verify_chain(&entries, &genesis, |sender| pubkeys.get(sender).cloned());

    const CHAIN_ISSUE_KINDS: [&str; 3] = ["broken_link", "hash_mismatch", "legacy_gap"];
    const SIG_ISSUE_KINDS: [&str; 3] = ["bad_signature", "unknown_sender", "bad_public_key"];

    Ok(Json(TranscriptIntegrityReport {
        chained_messages: entries.iter().filter(|e| e.entry_hash.is_some()).count(),
        total_messages: entries.len(),
        chain_valid: !issues
            .iter()
            .any(|i| CHAIN_ISSUE_KINDS.contains(&i.kind.as_str())),
        signatures_valid: !issues
            .iter()
            .any(|i| SIG_ISSUE_KINDS.contains(&i.kind.as_str())),
        space_id,
        issues,
    }))
}
