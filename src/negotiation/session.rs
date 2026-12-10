//! Session管理

use crate::agents::Agent;
use crate::error::GaggleError;
use crate::negotiation::crypt::{encrypt_content, generate_key};
use crate::negotiation::integrity::{self, ChainEntry, SigningPayload};
use crate::negotiation::proposal::{
    BestTermsShared, CreateRfpRequest, Proposal, ProposalResponseAction, ProposalStatus,
    ProposalType, RespondToProposalRequest, ShareBestTermsRequest, SubmitProposalRequest,
};
use crate::negotiation::space::{
    CloseSpaceRequest, CreateSpaceRequest, EncryptedContent, MessageVisibility, SendMessageRequest,
    Space, SpaceMessage, SpaceStatus, SpaceType,
};
use chrono::Utc;
use sqlx::{PgPool, Row};
use std::collections::HashMap;
use tokio::sync::{broadcast, RwLock};

/// Space列名常量
const SPACE_COLUMNS: &str = "id, name, creator_id, agent_ids, joined_agent_ids, status, space_type, rfp_context, context, encryption_key, created_at, updated_at, closed_at";

fn map_space(row: &sqlx::postgres::PgRow) -> Space {
    let agent_ids_str: String = row.get("agent_ids");
    let joined_ids_str: String = row.get("joined_agent_ids");
    let status_str: String = row.get("status");
    let space_type_str: String = row.get("space_type");
    let rfp_context_str: Option<String> = row.get("rfp_context");
    let context_str: String = row.get("context");

    Space {
        id: row.get("id"),
        name: row.get("name"),
        creator_id: row.get("creator_id"),
        agent_ids: serde_json::from_str(&agent_ids_str).unwrap_or_default(),
        joined_agent_ids: serde_json::from_str(&joined_ids_str).unwrap_or_default(),
        status: serde_json::from_str(&status_str).unwrap_or(SpaceStatus::Created),
        space_type: SpaceType::from_str_safe(&space_type_str),
        rfp_context: rfp_context_str
            .and_then(|s| serde_json::from_str(&s).ok())
            .filter(|v: &serde_json::Value| !v.is_null()),
        context: serde_json::from_str(&context_str).unwrap_or(serde_json::json!({})),
        encryption_key: row.get("encryption_key"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
        closed_at: row.get("closed_at"),
    }
}

fn map_message(row: &sqlx::postgres::PgRow) -> SpaceMessage {
    let msg_type_str: String = row.get("msg_type");
    let content_str: String = row.get("content");
    let metadata_str: Option<String> = row.get("metadata");
    let visibility_str: String = row.get("visibility");
    let recipient_ids_str: String = row.get("recipient_ids");
    let round_i32: i32 = row.get("round");
    let seq: Option<i64> = row.get("seq");

    SpaceMessage {
        id: row.get("id"),
        space_id: row.get("space_id"),
        sender_id: row.get("sender_id"),
        msg_type: serde_json::from_str(&msg_type_str)
            .unwrap_or(crate::negotiation::message::MessageType::Text),
        content: serde_json::from_str(&content_str).unwrap_or(EncryptedContent {
            cipher: String::new(),
            nonce: String::new(),
            version: 1,
        }),
        timestamp: row.get("timestamp"),
        round: round_i32 as u32,
        metadata: metadata_str.and_then(|s| serde_json::from_str(&s).ok()),
        visibility: match visibility_str.as_str() {
            "directed" => MessageVisibility::Directed,
            "private" => MessageVisibility::Private,
            _ => MessageVisibility::Broadcast,
        },
        recipient_ids: serde_json::from_str(&recipient_ids_str).unwrap_or_default(),
        seq,
        signature: row.get("signature"),
        content_hash: row.get("content_hash"),
        prev_hash: row.get("prev_hash"),
        entry_hash: row.get("entry_hash"),
    }
}

fn map_proposal(row: &sqlx::postgres::PgRow) -> Proposal {
    let proposal_type_str: String = row.get("proposal_type");
    let dimensions_str: String = row.get("dimensions");
    let status_str: String = row.get("status");
    let round_i32: i32 = row.get("round");

    Proposal {
        id: row.get("id"),
        space_id: row.get("space_id"),
        sender_id: row.get("sender_id"),
        proposal_type: match proposal_type_str.as_str() {
            "counter" => ProposalType::Counter,
            "best_and_final" => ProposalType::BestAndFinal,
            _ => ProposalType::Initial,
        },
        dimensions: serde_json::from_str(&dimensions_str).unwrap_or_default(),
        round: round_i32 as u32,
        status: match status_str.as_str() {
            "accepted" => ProposalStatus::Accepted,
            "rejected" => ProposalStatus::Rejected,
            "superseded" => ProposalStatus::Superseded,
            _ => ProposalStatus::Pending,
        },
        parent_proposal_id: row.get("parent_proposal_id"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

pub struct SpaceManager {
    db: PgPool,
    spaces: RwLock<HashMap<String, Space>>,
    broadcast_txs: RwLock<HashMap<String, broadcast::Sender<String>>>,
}

impl SpaceManager {
    pub async fn new(db: PgPool) -> Result<Self, GaggleError> {
        // Schema 自举：spaces/space_messages/proposals 此前依赖外部建库，这里统一补齐；
        // 并为 transcript 完整性追加幂等列
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS spaces (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                creator_id TEXT NOT NULL,
                agent_ids TEXT NOT NULL,
                joined_agent_ids TEXT NOT NULL,
                status TEXT NOT NULL,
                space_type TEXT NOT NULL DEFAULT 'bilateral',
                rfp_context TEXT,
                context TEXT NOT NULL,
                encryption_key TEXT NOT NULL,
                created_at BIGINT NOT NULL,
                updated_at BIGINT NOT NULL,
                closed_at BIGINT
            )",
        )
        .execute(&db)
        .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS space_messages (
                id TEXT PRIMARY KEY,
                space_id TEXT NOT NULL,
                sender_id TEXT NOT NULL,
                msg_type TEXT NOT NULL,
                content TEXT NOT NULL,
                timestamp BIGINT NOT NULL,
                round INTEGER NOT NULL,
                metadata TEXT,
                visibility TEXT NOT NULL DEFAULT 'broadcast',
                recipient_ids TEXT NOT NULL DEFAULT '[]'
            )",
        )
        .execute(&db)
        .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS proposals (
                id TEXT PRIMARY KEY,
                space_id TEXT NOT NULL,
                sender_id TEXT NOT NULL,
                proposal_type TEXT NOT NULL,
                dimensions TEXT NOT NULL,
                round INTEGER NOT NULL,
                status TEXT NOT NULL,
                parent_proposal_id TEXT,
                created_at BIGINT NOT NULL,
                updated_at BIGINT NOT NULL
            )",
        )
        .execute(&db)
        .await?;

        for ddl in [
            "ALTER TABLE space_messages ADD COLUMN IF NOT EXISTS signature TEXT",
            "ALTER TABLE space_messages ADD COLUMN IF NOT EXISTS content_hash TEXT",
            "ALTER TABLE space_messages ADD COLUMN IF NOT EXISTS prev_hash TEXT",
            "ALTER TABLE space_messages ADD COLUMN IF NOT EXISTS entry_hash TEXT",
            // 单调序号：同毫秒多条消息的稳定排序依据
            "ALTER TABLE space_messages ADD COLUMN IF NOT EXISTS seq BIGSERIAL",
            "CREATE INDEX IF NOT EXISTS idx_space_messages_space_seq ON space_messages (space_id, seq)",
        ] {
            sqlx::query(ddl).execute(&db).await?;
        }

        Ok(Self {
            db,
            spaces: RwLock::new(HashMap::new()),
            broadcast_txs: RwLock::new(HashMap::new()),
        })
    }

    pub async fn create_space(
        &self,
        creator: &Agent,
        req: CreateSpaceRequest,
    ) -> Result<Space, GaggleError> {
        let encryption_key = generate_key();
        let space_type = req.space_type.unwrap_or(SpaceType::Bilateral);

        let space = Space::new(
            req.name,
            creator.id.clone(),
            req.invitee_ids,
            req.context,
            encryption_key,
            space_type,
        );

        sqlx::query(&format!(
            "INSERT INTO spaces ({SPACE_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)"
        ))
        .bind(&space.id)
        .bind(&space.name)
        .bind(&space.creator_id)
        .bind(serde_json::to_string(&space.agent_ids)?)
        .bind(serde_json::to_string(&space.joined_agent_ids)?)
        .bind(serde_json::to_string(&space.status)?)
        .bind(space.space_type.as_str())
        .bind(
            space
                .rfp_context
                .as_ref()
                .and_then(|v| serde_json::to_string(v).ok()),
        )
        .bind(serde_json::to_string(&space.context)?)
        .bind(&space.encryption_key)
        .bind(space.created_at)
        .bind(space.updated_at)
        .bind(Option::<i64>::None)
        .execute(&self.db)
        .await?;

        let mut spaces = self.spaces.write().await;
        spaces.insert(space.id.clone(), space.clone());

        let (tx, _) = broadcast::channel::<String>(100);
        let mut broadcast_txs = self.broadcast_txs.write().await;
        broadcast_txs.insert(space.id.clone(), tx);

        Ok(space)
    }

    pub async fn get_space(&self, space_id: &str) -> Result<Option<Space>, GaggleError> {
        {
            let spaces = self.spaces.read().await;
            if let Some(space) = spaces.get(space_id) {
                return Ok(Some(space.clone()));
            }
        }

        let sql = format!("SELECT {SPACE_COLUMNS} FROM spaces WHERE id = $1");
        let result = sqlx::query(&sql)
            .bind(space_id)
            .fetch_optional(&self.db)
            .await?
            .map(|row| map_space(&row));

        if let Some(ref s) = result {
            let mut spaces = self.spaces.write().await;
            spaces.insert(s.id.clone(), s.clone());
        }

        Ok(result)
    }

    pub async fn join_space(&self, agent: &Agent, space_id: &str) -> Result<Space, GaggleError> {
        // 使用事务 + SELECT FOR UPDATE 锁定行，防止并发 join 竞态
        let mut tx = self.db.begin().await?;

        let sql = format!("SELECT {SPACE_COLUMNS} FROM spaces WHERE id = $1 FOR UPDATE");
        let mut space = sqlx::query(&sql)
            .bind(space_id)
            .fetch_optional(&mut *tx)
            .await?
            .map(|row| map_space(&row))
            .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;

        if !space.is_member(&agent.id) {
            tx.rollback().await?;
            return Err(GaggleError::Forbidden(
                "Agent not invited to this space".to_string(),
            ));
        }

        // Space 已 active，且 agent 已经 join 过，直接返回成功
        if space.status == SpaceStatus::Active {
            tx.rollback().await?;
            if space.joined_agent_ids.contains(&agent.id) {
                return Ok(space);
            }
            return Err(GaggleError::SpaceClosed(
                "Space is already active but agent hasn't joined".to_string(),
            ));
        }

        if space.status != SpaceStatus::Created {
            tx.rollback().await?;
            return Err(GaggleError::SpaceClosed(
                "Space is not in Created status".to_string(),
            ));
        }

        // 如果已经 join 过，直接返回
        if space.joined_agent_ids.contains(&agent.id) {
            tx.rollback().await?;
            return Ok(space);
        }

        // 加入
        space.joined_agent_ids.push(agent.id.clone());
        space.updated_at = Utc::now().timestamp_millis();

        // 检查是否所有成员都已加入
        if space.all_joined() {
            space.activate();
        }

        sqlx::query(
            "UPDATE spaces SET joined_agent_ids = $1, status = $2, updated_at = $3 WHERE id = $4",
        )
        .bind(serde_json::to_string(&space.joined_agent_ids)?)
        .bind(serde_json::to_string(&space.status)?)
        .bind(space.updated_at)
        .bind(space_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        let mut spaces = self.spaces.write().await;
        spaces.insert(space.id.clone(), space.clone());

        Ok(space)
    }

    /// 创建 RFP Space（多方谈判）
    pub async fn create_rfp(
        &self,
        creator: &Agent,
        req: CreateRfpRequest,
    ) -> Result<Space, GaggleError> {
        let encryption_key = generate_key();

        let space = Space::new_rfp(
            req.name,
            creator.id.clone(),
            req.provider_ids,
            req.rfp_context,
            req.context,
            encryption_key,
        );

        sqlx::query(&format!(
            "INSERT INTO spaces ({SPACE_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)"
        ))
        .bind(&space.id)
        .bind(&space.name)
        .bind(&space.creator_id)
        .bind(serde_json::to_string(&space.agent_ids)?)
        .bind(serde_json::to_string(&space.joined_agent_ids)?)
        .bind(serde_json::to_string(&space.status)?)
        .bind(space.space_type.as_str())
        .bind(
            space
                .rfp_context
                .as_ref()
                .and_then(|v| serde_json::to_string(v).ok()),
        )
        .bind(serde_json::to_string(&space.context)?)
        .bind(&space.encryption_key)
        .bind(space.created_at)
        .bind(space.updated_at)
        .bind(Option::<i64>::None)
        .execute(&self.db)
        .await?;

        let mut spaces = self.spaces.write().await;
        spaces.insert(space.id.clone(), space.clone());

        let (tx, _) = broadcast::channel::<String>(100);
        let mut broadcast_txs = self.broadcast_txs.write().await;
        broadcast_txs.insert(space.id.clone(), tx);

        Ok(space)
    }

    pub async fn send_message(
        &self,
        agent: &Agent,
        space_id: &str,
        req: SendMessageRequest,
    ) -> Result<SpaceMessage, GaggleError> {
        let space = self
            .get_space(space_id)
            .await?
            .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;

        if !space.is_member(&agent.id) {
            return Err(GaggleError::Forbidden(
                "Agent not member of this space".to_string(),
            ));
        }

        if space.status != SpaceStatus::Active {
            return Err(GaggleError::SpaceClosed("Space is not active".to_string()));
        }

        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM space_messages WHERE space_id = $1",
        )
        .bind(space_id)
        .fetch_one(&self.db)
        .await?;

        let round = space.current_round(count as u32 + 1);
        let encrypted = encrypt_content(&req.content, &space.encryption_key)?;

        let mut message = SpaceMessage::new(
            space_id.to_string(),
            agent.id.clone(),
            req.msg_type,
            encrypted,
            round,
            req.metadata,
        );

        self.attach_integrity(agent, &space, &mut message, &req.content, req.signature.as_deref())
            .await?;

        sqlx::query(
            "INSERT INTO space_messages (id, space_id, sender_id, msg_type, content, timestamp, round, metadata, visibility, recipient_ids, signature, content_hash, prev_hash, entry_hash)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        )
        .bind(&message.id)
        .bind(&message.space_id)
        .bind(&message.sender_id)
        .bind(serde_json::to_string(&message.msg_type)?)
        .bind(serde_json::to_string(&message.content)?)
        .bind(message.timestamp)
        .bind(message.round as i32)
        .bind(serde_json::to_string(&message.metadata)?)
        .bind(message.visibility.as_str())
        .bind(serde_json::to_string(&message.recipient_ids)?)
        .bind(&message.signature)
        .bind(&message.content_hash)
        .bind(&message.prev_hash)
        .bind(&message.entry_hash)
        .execute(&self.db)
        .await?;

        Ok(message)
    }

    /// 计算并附加完整性字段：内容哈希 + 验签（注册了公钥的 agent 强制）+ 哈希链接续
    async fn attach_integrity(
        &self,
        agent: &Agent,
        space: &Space,
        message: &mut SpaceMessage,
        plaintext: &str,
        provided_signature: Option<&str>,
    ) -> Result<(), GaggleError> {
        let prev_entry: Option<String> = sqlx::query_scalar::<_, Option<String>>(
            "SELECT entry_hash FROM space_messages WHERE space_id = $1 AND entry_hash IS NOT NULL ORDER BY seq DESC, timestamp DESC LIMIT 1",
        )
        .bind(&space.id)
        .fetch_optional(&self.db)
        .await?
        .flatten();

        let prev_hash =
            prev_entry.unwrap_or_else(|| integrity::genesis_hash(&space.id, space.created_at));

        let payload = SigningPayload {
            space_id: space.id.clone(),
            sender_id: message.sender_id.clone(),
            msg_type: message.msg_type.as_str().to_string(),
            content_hash: integrity::content_hash_of(plaintext),
            round: message.round,
            timestamp: message.timestamp,
            prev_hash: prev_hash.clone(),
            metadata: message.metadata.clone(),
        };

        let signature = match (agent.public_key.as_deref(), provided_signature) {
            (Some(_), None) => {
                return Err(GaggleError::ValidationError(
                    "Agent has a registered public key; message signature is required".to_string(),
                ));
            }
            (None, Some(_)) => {
                return Err(GaggleError::ValidationError(
                    "Signature provided but agent has no registered public key".to_string(),
                ));
            }
            (Some(pk), Some(sig)) => {
                let vk = integrity::parse_public_key(pk).map_err(GaggleError::ValidationError)?;
                if !integrity::verify_payload(&vk, &payload, sig) {
                    return Err(GaggleError::Forbidden(
                        "Message signature verification failed".to_string(),
                    ));
                }
                Some(sig.to_string())
            }
            (None, None) => None,
        };

        let entry = integrity::entry_hash(&prev_hash, &payload, signature.as_deref());

        message.content_hash = Some(payload.content_hash);
        message.prev_hash = Some(prev_hash);
        message.signature = signature;
        message.entry_hash = Some(entry);

        Ok(())
    }

    /// 发送定向消息（RFP 谈判中消费者与单一 Provider 私密沟通）
    pub async fn send_directed_message(
        &self,
        agent: &Agent,
        space_id: &str,
        req: SendMessageRequest,
        recipient_ids: Vec<String>,
    ) -> Result<SpaceMessage, GaggleError> {
        let space = self
            .get_space(space_id)
            .await?
            .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;

        if !space.is_member(&agent.id) {
            return Err(GaggleError::Forbidden(
                "Agent not member of this space".to_string(),
            ));
        }

        if space.status != SpaceStatus::Active {
            return Err(GaggleError::SpaceClosed("Space is not active".to_string()));
        }

        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM space_messages WHERE space_id = $1",
        )
        .bind(space_id)
        .fetch_one(&self.db)
        .await?;

        let round = space.current_round(count as u32 + 1);
        let encrypted = encrypt_content(&req.content, &space.encryption_key)?;

        let mut message = SpaceMessage::new_directed(
            space_id.to_string(),
            agent.id.clone(),
            req.msg_type,
            encrypted,
            round,
            recipient_ids,
            req.metadata,
        );

        self.attach_integrity(agent, &space, &mut message, &req.content, req.signature.as_deref())
            .await?;

        sqlx::query(
            "INSERT INTO space_messages (id, space_id, sender_id, msg_type, content, timestamp, round, metadata, visibility, recipient_ids, signature, content_hash, prev_hash, entry_hash)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        )
        .bind(&message.id)
        .bind(&message.space_id)
        .bind(&message.sender_id)
        .bind(serde_json::to_string(&message.msg_type)?)
        .bind(serde_json::to_string(&message.content)?)
        .bind(message.timestamp)
        .bind(message.round as i32)
        .bind(serde_json::to_string(&message.metadata)?)
        .bind(message.visibility.as_str())
        .bind(serde_json::to_string(&message.recipient_ids)?)
        .bind(&message.signature)
        .bind(&message.content_hash)
        .bind(&message.prev_hash)
        .bind(&message.entry_hash)
        .execute(&self.db)
        .await?;

        Ok(message)
    }

    pub async fn get_messages(
        &self,
        space_id: &str,
        after: Option<i64>,
        limit: u32,
    ) -> Result<Vec<SpaceMessage>, GaggleError> {
        self.get_messages_for_agent(space_id, None, after, limit)
            .await
    }

    /// 获取特定 Agent 可见的消息
    pub async fn get_messages_for_agent(
        &self,
        space_id: &str,
        agent_id: Option<&str>,
        after: Option<i64>,
        limit: u32,
    ) -> Result<Vec<SpaceMessage>, GaggleError> {
        let sql = if after.is_some() {
            "SELECT id, space_id, sender_id, msg_type, content, timestamp, round, metadata, visibility, recipient_ids, seq, signature, content_hash, prev_hash, entry_hash
                   FROM space_messages WHERE space_id = $1 AND timestamp > $2
                   ORDER BY seq ASC, timestamp ASC LIMIT $3"
        } else {
            "SELECT id, space_id, sender_id, msg_type, content, timestamp, round, metadata, visibility, recipient_ids, seq, signature, content_hash, prev_hash, entry_hash
                   FROM space_messages WHERE space_id = $1
                   ORDER BY seq ASC, timestamp ASC LIMIT $2"
        };

        let all_messages: Vec<SpaceMessage> = if let Some(after_ts) = after {
            let rows = sqlx::query(sql)
                .bind(space_id)
                .bind(after_ts)
                .bind(limit as i64)
                .fetch_all(&self.db)
                .await?;
            rows.iter().map(map_message).collect()
        } else {
            let rows = sqlx::query(sql)
                .bind(space_id)
                .bind(limit as i64)
                .fetch_all(&self.db)
                .await?;
            rows.iter().map(map_message).collect()
        };

        // 如果指定了 agent_id，过滤可见性
        if let Some(agent) = agent_id {
            Ok(all_messages
                .into_iter()
                .filter(|msg| msg.is_visible_to(agent))
                .collect())
        } else {
            Ok(all_messages)
        }
    }

    pub async fn close_space(
        &self,
        agent: &Agent,
        space_id: &str,
        req: CloseSpaceRequest,
    ) -> Result<Space, GaggleError> {
        let mut space = self
            .get_space(space_id)
            .await?
            .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;

        if !space.is_member(&agent.id) {
            return Err(GaggleError::Forbidden(
                "Agent not member of this space".to_string(),
            ));
        }

        let concluded = req.conclusion == "concluded";
        space.close(concluded);

        sqlx::query(
            "UPDATE spaces SET status = $1, updated_at = $2, closed_at = $3 WHERE id = $4",
        )
        .bind(serde_json::to_string(&space.status)?)
        .bind(space.updated_at)
        .bind(space.closed_at)
        .bind(space_id)
        .execute(&self.db)
        .await?;

        let mut spaces = self.spaces.write().await;
        spaces.insert(space.id.clone(), space.clone());

        Ok(space)
    }

    pub async fn get_agent_spaces(&self, agent_id: &str) -> Result<Vec<Space>, GaggleError> {
        let search_pattern = format!("%\"{}\"%", agent_id);

        let sql = format!(
            "SELECT {SPACE_COLUMNS} FROM spaces WHERE creator_id = $1 OR agent_ids::text LIKE $2 ORDER BY updated_at DESC"
        );
        let rows = sqlx::query(&sql)
            .bind(agent_id)
            .bind(&search_pattern)
            .fetch_all(&self.db)
            .await?;

        Ok(rows.iter().map(map_space).collect())
    }

    pub async fn get_broadcast_tx(&self, space_id: &str) -> Option<broadcast::Sender<String>> {
        if let Some(tx) = self.broadcast_txs.read().await.get(space_id).cloned() {
            return Some(tx);
        }
        // 服务重启后 broadcast 不复存在内存里，按需重建，旧 space 才能继续投递
        let mut broadcast_txs = self.broadcast_txs.write().await;
        Some(
            broadcast_txs
                .entry(space_id.to_string())
                .or_insert_with(|| broadcast::channel::<String>(100).0)
                .clone(),
        )
    }

    // ==================== RFP Proposal 相关方法 ====================

    /// 提交结构化提案
    pub async fn submit_proposal(
        &self,
        agent: &Agent,
        space_id: &str,
        req: SubmitProposalRequest,
    ) -> Result<Proposal, GaggleError> {
        let space = self
            .get_space(space_id)
            .await?
            .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;

        if !space.is_member(&agent.id) {
            return Err(GaggleError::Forbidden(
                "Agent not member of this space".to_string(),
            ));
        }

        // RFP Space 中，只有 Provider（非创建者）可以提交提案
        if space.space_type == SpaceType::Rfp && agent.id == space.creator_id {
            return Err(GaggleError::Forbidden(
                "RFP creator cannot submit proposals".to_string(),
            ));
        }

        // 获取当前轮次
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM proposals WHERE space_id = $1",
        )
        .bind(space_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        let round = count as u32 + 1;

        let proposal = Proposal::new(
            space_id.to_string(),
            agent.id.clone(),
            req.proposal_type,
            req.dimensions,
            round,
            req.parent_proposal_id,
        );

        sqlx::query(
            "INSERT INTO proposals (id, space_id, sender_id, proposal_type, dimensions, round, status, parent_proposal_id, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(&proposal.id)
        .bind(&proposal.space_id)
        .bind(&proposal.sender_id)
        .bind(proposal.proposal_type.as_str())
        .bind(serde_json::to_string(&proposal.dimensions)?)
        .bind(proposal.round as i32)
        .bind(proposal.status.as_str())
        .bind(&proposal.parent_proposal_id)
        .bind(proposal.created_at)
        .bind(proposal.updated_at)
        .execute(&self.db)
        .await?;

        Ok(proposal)
    }

    /// 获取 Space 的所有提案
    pub async fn get_space_proposals(&self, space_id: &str) -> Result<Vec<Proposal>, GaggleError> {
        let rows = sqlx::query(
            "SELECT id, space_id, sender_id, proposal_type, dimensions, round, status, parent_proposal_id, created_at, updated_at
             FROM proposals WHERE space_id = $1 ORDER BY created_at ASC",
        )
        .bind(space_id)
        .fetch_all(&self.db)
        .await?;

        Ok(rows.iter().map(map_proposal).collect())
    }

    /// 回复提案（接受/拒绝/反提案）
    pub async fn respond_to_proposal(
        &self,
        agent: &Agent,
        space_id: &str,
        req: RespondToProposalRequest,
    ) -> Result<(Proposal, Option<Proposal>), GaggleError> {
        let space = self
            .get_space(space_id)
            .await?
            .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;

        // 只有创建者可以回复提案
        if agent.id != space.creator_id {
            return Err(GaggleError::Forbidden(
                "Only space creator can respond to proposals".to_string(),
            ));
        }

        // 获取原提案
        let mut original_proposal = sqlx::query(
            "SELECT id, space_id, sender_id, proposal_type, dimensions, round, status, parent_proposal_id, created_at, updated_at
             FROM proposals WHERE id = $1",
        )
        .bind(&req.proposal_id)
        .fetch_optional(&self.db)
        .await?
        .map(|row| map_proposal(&row))
        .ok_or_else(|| GaggleError::NotFound("Proposal not found".to_string()))?;

        // 检查提案状态
        if !original_proposal.is_pending() {
            return Err(GaggleError::ValidationError(
                "Proposal is not pending".to_string(),
            ));
        }

        let counter_proposal = match req.action {
            ProposalResponseAction::Accept => {
                original_proposal.accept();
                // 拒绝同一轮次的其他待处理提案
                sqlx::query(
                    "UPDATE proposals SET status = 'superseded', updated_at = $1
                     WHERE space_id = $2 AND round = $3 AND status = 'pending' AND id != $4",
                )
                .bind(Utc::now().timestamp_millis())
                .bind(space_id)
                .bind(original_proposal.round as i32)
                .bind(&original_proposal.id)
                .execute(&self.db)
                .await?;
                None
            }
            ProposalResponseAction::Reject => {
                original_proposal.reject();
                None
            }
            ProposalResponseAction::Counter => {
                original_proposal.supersede();
                let counter_dimensions = req.counter_dimensions.unwrap_or_default();

                let counter = Proposal::new(
                    space_id.to_string(),
                    agent.id.clone(),
                    ProposalType::Counter,
                    counter_dimensions,
                    original_proposal.round + 1,
                    Some(original_proposal.id.clone()),
                );

                // 插入反提案
                sqlx::query(
                    "INSERT INTO proposals (id, space_id, sender_id, proposal_type, dimensions, round, status, parent_proposal_id, created_at, updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
                )
                .bind(&counter.id)
                .bind(&counter.space_id)
                .bind(&counter.sender_id)
                .bind(counter.proposal_type.as_str())
                .bind(serde_json::to_string(&counter.dimensions)?)
                .bind(counter.round as i32)
                .bind(counter.status.as_str())
                .bind(&counter.parent_proposal_id)
                .bind(counter.created_at)
                .bind(counter.updated_at)
                .execute(&self.db)
                .await?;

                Some(counter)
            }
        };

        // 更新原提案状态
        sqlx::query("UPDATE proposals SET status = $1, updated_at = $2 WHERE id = $3")
            .bind(original_proposal.status.as_str())
            .bind(original_proposal.updated_at)
            .bind(&original_proposal.id)
            .execute(&self.db)
            .await?;

        Ok((original_proposal, counter_proposal))
    }

    /// 分享最优条款（匿名）
    pub async fn share_best_terms(
        &self,
        agent: &Agent,
        space_id: &str,
        req: ShareBestTermsRequest,
    ) -> Result<BestTermsShared, GaggleError> {
        let space = self
            .get_space(space_id)
            .await?
            .ok_or_else(|| GaggleError::SpaceNotFound(space_id.to_string()))?;

        // 只有创建者可以分享最优条款
        if agent.id != space.creator_id {
            return Err(GaggleError::Forbidden(
                "Only space creator can share best terms".to_string(),
            ));
        }

        let shared_at = Utc::now().timestamp_millis();

        Ok(BestTermsShared {
            space_id: space_id.to_string(),
            best_dimensions: req.best_dimensions,
            shared_at,
        })
    }

    /// 获取 Provider 在 Space 中的提案
    pub async fn get_provider_proposals(
        &self,
        space_id: &str,
        provider_id: &str,
    ) -> Result<Vec<Proposal>, GaggleError> {
        let rows = sqlx::query(
            "SELECT id, space_id, sender_id, proposal_type, dimensions, round, status, parent_proposal_id, created_at, updated_at
             FROM proposals WHERE space_id = $1 AND sender_id = $2 ORDER BY created_at ASC",
        )
        .bind(space_id)
        .bind(provider_id)
        .fetch_all(&self.db)
        .await?;

        Ok(rows.iter().map(map_proposal).collect())
    }

    /// 拉取按链序排列的 transcript 记录（含 legacy 未入链消息）
    pub async fn get_chain_entries(&self, space_id: &str) -> Result<Vec<ChainEntry>, GaggleError> {
        let messages = self
            .get_messages_for_agent(space_id, None, None, 10_000)
            .await?;

        Ok(messages
            .into_iter()
            .map(|m| ChainEntry {
                seq: m.seq.unwrap_or(0),
                msg_id: m.id,
                payload: SigningPayload {
                    space_id: m.space_id,
                    sender_id: m.sender_id,
                    msg_type: m.msg_type.as_str().to_string(),
                    content_hash: m.content_hash.unwrap_or_default(),
                    round: m.round,
                    timestamp: m.timestamp,
                    prev_hash: m.prev_hash.unwrap_or_default(),
                    metadata: m.metadata,
                },
                signature: m.signature,
                entry_hash: m.entry_hash,
            })
            .collect())
    }
}
