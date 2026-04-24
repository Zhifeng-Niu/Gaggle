//! Agent注册表

use crate::agents::types::{
    Agent, AgentType, PricingModel, ProviderProfile, RegisterRequest, RegisterResponse,
};
use crate::error::GaggleError;
use chrono::Utc;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};
use uuid::Uuid;

/// Agent 行列常量
const AGENT_COLUMNS: &str =
    "id, agent_type, name, api_key, api_secret_hash, public_key, metadata, created_at, user_id";

fn map_agent(row: &sqlx::postgres::PgRow) -> Agent {
    let agent_type_str: String = row.get(1);
    let metadata_str: String = row.get(6);
    Agent {
        id: row.get(0),
        agent_type: serde_json::from_str(&agent_type_str).unwrap_or(AgentType::Consumer),
        name: row.get(2),
        api_key: row.get(3),
        api_secret_hash: row.get(4),
        public_key: row.get(5),
        metadata: serde_json::from_str(&metadata_str).unwrap_or(serde_json::json!({})),
        created_at: row.get(7),
        user_id: row.get(8),
    }
}

/// Agent注册表
pub struct AgentRegistry {
    db: PgPool,
}

impl AgentRegistry {
    /// 创建新的注册表
    pub async fn new(database_url: &str) -> Result<Self, GaggleError> {
        let db = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS agents (
                id TEXT PRIMARY KEY,
                agent_type TEXT NOT NULL,
                name TEXT NOT NULL,
                api_key TEXT NOT NULL UNIQUE,
                api_secret_hash TEXT NOT NULL,
                public_key TEXT,
                metadata TEXT NOT NULL,
                created_at BIGINT NOT NULL,
                user_id TEXT
            )",
        )
        .execute(&db)
        .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS provider_profiles (
                agent_id TEXT PRIMARY KEY,
                team TEXT NOT NULL,
                skills TEXT NOT NULL,
                pricing_model TEXT NOT NULL,
                FOREIGN KEY (agent_id) REFERENCES agents(id)
            )",
        )
        .execute(&db)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_agents_api_key ON agents(api_key)",
        )
        .execute(&db)
        .await?;

        Ok(Self { db })
    }

    /// 注册新Agent
    pub async fn register(
        &self,
        req: RegisterRequest,
        user_id: Option<String>,
    ) -> Result<RegisterResponse, GaggleError> {
        let id = Uuid::new_v4().to_string();
        let api_key = format!("gag_{}", Uuid::new_v4().to_string().replace("-", ""));
        let api_secret = format!("gas_{}", Uuid::new_v4().to_string().replace("-", ""));
        let api_secret_hash = hash_secret(&api_secret);
        let created_at = Utc::now().timestamp();

        let agent = Agent {
            id: id.clone(),
            agent_type: req.agent_type.clone(),
            name: req.name.clone(),
            api_key: api_key.clone(),
            api_secret_hash,
            public_key: req.public_key.clone(),
            metadata: req.metadata.clone(),
            created_at,
            user_id: user_id.clone(),
        };

        let result = sqlx::query(
            "INSERT INTO agents (id, agent_type, name, api_key, api_secret_hash, public_key, metadata, created_at, user_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(&agent.id)
        .bind(serde_json::to_string(&agent.agent_type)?)
        .bind(&agent.name)
        .bind(&agent.api_key)
        .bind(&agent.api_secret_hash)
        .bind(&agent.public_key)
        .bind(serde_json::to_string(&agent.metadata)?)
        .bind(agent.created_at)
        .bind(&agent.user_id)
        .execute(&self.db)
        .await;

        if let Err(e) = result {
            let msg = e.to_string();
            if msg.contains("duplicate key") || msg.contains("unique constraint") {
                return Err(GaggleError::ValidationError(
                    "API key already exists".to_string(),
                ));
            }
            return Err(e.into());
        }

        if req.agent_type == AgentType::Provider {
            let profile = ProviderProfile {
                agent_id: id.clone(),
                team: vec![],
                skills: vec![],
                pricing_model: PricingModel::Negotiated,
            };

            sqlx::query(
                "INSERT INTO provider_profiles (agent_id, team, skills, pricing_model)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(&profile.agent_id)
            .bind(serde_json::to_string(&profile.team)?)
            .bind(serde_json::to_string(&profile.skills)?)
            .bind(serde_json::to_string(&profile.pricing_model)?)
            .execute(&self.db)
            .await?;
        }

        Ok(RegisterResponse {
            id,
            agent_type: req.agent_type,
            name: req.name,
            api_key,
            api_secret,
            created_at,
        })
    }

    /// 通过API Key获取Agent
    pub async fn get_by_api_key(&self, api_key: &str) -> Result<Option<Agent>, GaggleError> {
        let row = sqlx::query(&format!(
            "SELECT {AGENT_COLUMNS} FROM agents WHERE api_key = $1"
        ))
        .bind(api_key)
        .fetch_optional(&self.db)
        .await?;

        Ok(row.map(|r| map_agent(&r)))
    }

    /// 通过ID获取Agent
    pub async fn get_by_id(&self, id: &str) -> Result<Option<Agent>, GaggleError> {
        let row = sqlx::query(&format!(
            "SELECT {AGENT_COLUMNS} FROM agents WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.db)
        .await?;

        Ok(row.map(|r| map_agent(&r)))
    }

    /// 获取Provider详情
    pub async fn get_provider_profile(
        &self,
        agent_id: &str,
    ) -> Result<Option<ProviderProfile>, GaggleError> {
        let row = sqlx::query(
            "SELECT agent_id, team, skills, pricing_model FROM provider_profiles WHERE agent_id = $1",
        )
        .bind(agent_id)
        .fetch_optional(&self.db)
        .await?;

        Ok(row.map(|r| {
            let team_str: String = r.get(1);
            let skills_str: String = r.get(2);
            let pricing_model_str: String = r.get(3);
            ProviderProfile {
                agent_id: r.get(0),
                team: serde_json::from_str(&team_str).unwrap_or_default(),
                skills: serde_json::from_str(&skills_str).unwrap_or_default(),
                pricing_model: serde_json::from_str(&pricing_model_str)
                    .unwrap_or(PricingModel::Negotiated),
            }
        }))
    }

    /// 列出所有Agent
    pub async fn list_agents(&self) -> Result<Vec<Agent>, GaggleError> {
        let rows = sqlx::query(&format!(
            "SELECT {AGENT_COLUMNS} FROM agents ORDER BY created_at DESC"
        ))
        .fetch_all(&self.db)
        .await?;

        Ok(rows.iter().map(|r| map_agent(r)).collect())
    }

    /// 列出指定用户的Agent
    pub async fn list_user_agents(&self, user_id: &str) -> Result<Vec<Agent>, GaggleError> {
        let rows = sqlx::query(&format!(
            "SELECT {AGENT_COLUMNS} FROM agents WHERE user_id = $1 ORDER BY created_at DESC"
        ))
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        Ok(rows.iter().map(|r| map_agent(r)).collect())
    }
}

fn hash_secret(secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    format!("{:x}", hasher.finalize())
}
