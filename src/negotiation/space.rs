//! Negotiation Space定义

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use uuid::Uuid;

use super::message::MessageType;

/// Space状态
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SpaceStatus {
    /// 已创建，等待双方加入
    Created,
    /// 谈判进行中
    Active,
    /// 已成交
    Concluded,
    /// 已取消
    Cancelled,
    /// 已过期
    Expired,
}

/// Space类型
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpaceType {
    /// 双边谈判（1对1）
    #[default]
    Bilateral,
    /// 多方 RFP（1对N）
    Rfp,
    /// 多方自由讨论（N对N，群聊式）
    Multilateral,
}

impl std::str::FromStr for SpaceType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "rfp" => Ok(SpaceType::Rfp),
            "bilateral" => Ok(SpaceType::Bilateral),
            "multilateral" => Ok(SpaceType::Multilateral),
            _ => Err(format!("Unknown SpaceType: {}", s)),
        }
    }
}

impl SpaceType {
    pub fn as_str(&self) -> &'static str {
        match self {
            SpaceType::Bilateral => "bilateral",
            SpaceType::Rfp => "rfp",
            SpaceType::Multilateral => "multilateral",
        }
    }

    pub fn from_str_safe(s: &str) -> Self {
        s.parse().unwrap_or(SpaceType::Bilateral)
    }
}

/// 消息可见性
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MessageVisibility {
    /// 广播给所有成员
    #[default]
    Broadcast,
    /// 定向发送（仅 recipient_ids 可见）
    Directed,
    /// 私密消息（仅发送者可见）
    Private,
}

impl MessageVisibility {
    pub fn as_str(&self) -> &'static str {
        match self {
            MessageVisibility::Broadcast => "broadcast",
            MessageVisibility::Directed => "directed",
            MessageVisibility::Private => "private",
        }
    }
}

/// Space主体结构
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Space {
    /// 唯一标识符
    pub id: String,
    /// 空间名称/主题
    pub name: String,
    /// 创建者Agent ID
    pub creator_id: String,
    /// 参与方Agent IDs
    pub agent_ids: Vec<String>,
    /// 已加入的Agent IDs（用于判断是否所有人都已加入）
    #[serde(default)]
    pub joined_agent_ids: Vec<String>,
    /// 当前状态
    pub status: SpaceStatus,
    /// Space 类型（双边/多方 RFP）
    #[serde(default)]
    pub space_type: SpaceType,
    /// RFP 上下文（仅 RFP 类型有效）
    #[serde(default)]
    pub rfp_context: Option<JsonValue>,
    /// 共享上下文（需求描述、约束等）
    pub context: JsonValue,
    /// 对称密钥（平台持有，用于加密存储）
    pub encryption_key: String,
    /// 创建时间戳
    pub created_at: i64,
    /// 更新时间戳
    pub updated_at: i64,
    /// 关闭时间戳
    pub closed_at: Option<i64>,
}

impl Space {
    /// 创建新Space
    pub fn new(
        name: String,
        creator_id: String,
        invitee_ids: Vec<String>,
        context: JsonValue,
        encryption_key: String,
        space_type: SpaceType,
    ) -> Self {
        let now = Utc::now().timestamp_millis();
        let mut agent_ids = vec![creator_id.clone()];
        agent_ids.extend(invitee_ids);

        Self {
            id: Uuid::new_v4().to_string(),
            name,
            creator_id: creator_id.clone(),
            agent_ids,
            joined_agent_ids: vec![creator_id], // creator 创建时即已加入
            status: SpaceStatus::Created,
            space_type,
            rfp_context: None,
            context,
            encryption_key,
            created_at: now,
            updated_at: now,
            closed_at: None,
        }
    }

    /// 创建 RFP Space
    pub fn new_rfp(
        name: String,
        creator_id: String,
        provider_ids: Vec<String>,
        rfp_context: crate::negotiation::RfpContext,
        context: JsonValue,
        encryption_key: String,
    ) -> Self {
        let now = Utc::now().timestamp_millis();
        let mut agent_ids = vec![creator_id.clone()];
        agent_ids.extend(provider_ids);

        Self {
            id: Uuid::new_v4().to_string(),
            name,
            creator_id: creator_id.clone(),
            agent_ids,
            joined_agent_ids: vec![creator_id],
            status: SpaceStatus::Created,
            space_type: SpaceType::Rfp,
            rfp_context: Some(serde_json::to_value(rfp_context).unwrap_or_default()),
            context,
            encryption_key,
            created_at: now,
            updated_at: now,
            closed_at: None,
        }
    }

    /// 判断是否所有被邀请的 Agent 都已加入
    pub fn all_joined(&self) -> bool {
        self.agent_ids
            .iter()
            .all(|id| self.joined_agent_ids.contains(id))
    }

    /// 激活Space（双方都已加入）
    pub fn activate(&mut self) {
        self.status = SpaceStatus::Active;
        self.updated_at = Utc::now().timestamp_millis();
    }

    /// 关闭Space
    pub fn close(&mut self, concluded: bool) {
        self.status = if concluded {
            SpaceStatus::Concluded
        } else {
            SpaceStatus::Cancelled
        };
        self.closed_at = Some(Utc::now().timestamp_millis());
        self.updated_at = Utc::now().timestamp_millis();
    }

    /// 检查Agent是否是成员
    pub fn is_member(&self, agent_id: &str) -> bool {
        self.agent_ids.contains(&agent_id.to_string())
    }

    /// 获取当前轮次（基于消息数量估算）
    pub fn current_round(&self, message_count: u32) -> u32 {
        message_count / self.agent_ids.len() as u32 + 1
    }
}

/// Space消息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpaceMessage {
    /// 唯一标识符
    pub id: String,
    /// 所属Space
    pub space_id: String,
    /// 发送者Agent ID
    pub sender_id: String,
    /// 消息类型
    pub msg_type: MessageType,
    /// 加密内容
    pub content: EncryptedContent,
    /// Unix时间戳（毫秒）
    pub timestamp: i64,
    /// 谈判轮次
    pub round: u32,
    /// 扩展元数据
    pub metadata: Option<JsonValue>,
    /// 消息可见性
    #[serde(default)]
    pub visibility: MessageVisibility,
    /// 接收者 IDs（定向消息时使用）
    #[serde(default)]
    pub recipient_ids: Vec<String>,
    /// 单调序号（数据库序列，链排序依据）
    #[serde(default)]
    pub seq: Option<i64>,
    /// 发送者 Ed25519 签名（base64，覆盖 SigningPayload）—— L1 证据
    #[serde(default)]
    pub signature: Option<String>,
    /// 明文内容 SHA-256（hex）
    #[serde(default)]
    pub content_hash: Option<String>,
    /// 哈希链：上一条 entry_hash（首条为 genesis_hash）
    #[serde(default)]
    pub prev_hash: Option<String>,
    /// 哈希链：本条 entry_hash = H(prev || payload || sig)
    #[serde(default)]
    pub entry_hash: Option<String>,
}

impl SpaceMessage {
    /// 创建新消息
    pub fn new(
        space_id: String,
        sender_id: String,
        msg_type: MessageType,
        content: EncryptedContent,
        round: u32,
        metadata: Option<JsonValue>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            space_id,
            sender_id,
            msg_type,
            content,
            timestamp: Utc::now().timestamp_millis(),
            round,
            metadata,
            visibility: MessageVisibility::Broadcast,
            recipient_ids: Vec::new(),
            seq: None,
            signature: None,
            content_hash: None,
            prev_hash: None,
            entry_hash: None,
        }
    }

    /// 创建定向消息
    pub fn new_directed(
        space_id: String,
        sender_id: String,
        msg_type: MessageType,
        content: EncryptedContent,
        round: u32,
        recipient_ids: Vec<String>,
        metadata: Option<JsonValue>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            space_id,
            sender_id,
            msg_type,
            content,
            timestamp: Utc::now().timestamp_millis(),
            round,
            metadata,
            visibility: MessageVisibility::Directed,
            recipient_ids,
            seq: None,
            signature: None,
            content_hash: None,
            prev_hash: None,
            entry_hash: None,
        }
    }

    /// 检查消息是否对指定 Agent 可见
    pub fn is_visible_to(&self, agent_id: &str) -> bool {
        match self.visibility {
            MessageVisibility::Broadcast => true,
            MessageVisibility::Private => self.sender_id == agent_id,
            MessageVisibility::Directed => {
                self.sender_id == agent_id || self.recipient_ids.contains(&agent_id.to_string())
            }
        }
    }
}

/// 加密内容
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedContent {
    /// 密文（Base64）
    pub cipher: String,
    /// 随机nonce（Base64）
    pub nonce: String,
    /// 加密版本，兼容升级
    pub version: u8,
}

impl EncryptedContent {
    /// 创建新的加密内容
    pub fn new(cipher: String, nonce: String) -> Self {
        Self {
            cipher,
            nonce,
            version: 1,
        }
    }
}

/// Space创建请求
#[derive(Debug, Deserialize)]
pub struct CreateSpaceRequest {
    pub name: String,
    pub invitee_ids: Vec<String>,
    pub context: JsonValue,
    #[serde(default)]
    pub space_type: Option<SpaceType>,
}

/// Space消息请求
#[derive(Debug, Deserialize)]
pub struct SendMessageRequest {
    pub msg_type: MessageType,
    pub content: String,
    #[serde(default)]
    pub metadata: Option<JsonValue>,
    /// Ed25519 签名（base64），覆盖 SigningPayload；agent 注册公钥后必填
    #[serde(default)]
    pub signature: Option<String>,
}

/// 关闭Space请求
#[derive(Debug, Deserialize)]
pub struct CloseSpaceRequest {
    pub conclusion: String, // "concluded" or "cancelled"
    #[serde(default)]
    pub final_terms: Option<JsonValue>,
}
