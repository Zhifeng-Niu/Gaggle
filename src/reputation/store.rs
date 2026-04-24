//! 信誉数据存储层

use super::types::*;
use crate::error::GaggleError;
use sqlx::{PgPool, Row};

pub struct ReputationStore {
    db: PgPool,
}

impl ReputationStore {
    pub async fn new(database_url: &str) -> Result<Self, GaggleError> {
        let db = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;

        // 信誉事件表
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS reputation_events (
                id TEXT PRIMARY KEY,
                agent_id TEXT NOT NULL,
                space_id TEXT NOT NULL,
                event_type TEXT NOT NULL,
                outcome TEXT NOT NULL,
                rating INTEGER,
                counterparty_id TEXT NOT NULL,
                created_at BIGINT NOT NULL
            )",
        )
        .execute(&db)
        .await?;

        // 信誉摘要表
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS reputation_summary (
                agent_id TEXT PRIMARY KEY,
                total_negotiations INTEGER DEFAULT 0,
                successful INTEGER DEFAULT 0,
                avg_rating REAL,
                fulfillment_rate REAL DEFAULT 0.0,
                reputation_score REAL DEFAULT 0.0,
                last_updated BIGINT NOT NULL
            )",
        )
        .execute(&db)
        .await?;

        // 索引
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_reputation_events_agent_id ON reputation_events(agent_id)",
        )
        .execute(&db)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_reputation_events_space_id ON reputation_events(space_id)",
        )
        .execute(&db)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_reputation_events_created_at ON reputation_events(created_at)",
        )
        .execute(&db)
        .await?;

        Ok(Self { db })
    }

    /// 创建信誉事件
    pub async fn create_event(&self, event: ReputationEvent) -> Result<(), GaggleError> {
        sqlx::query(
            "INSERT INTO reputation_events (id, agent_id, space_id, event_type, outcome, rating, counterparty_id, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(&event.id)
        .bind(&event.agent_id)
        .bind(&event.space_id)
        .bind(serde_json::to_string(&event.event_type)?)
        .bind(serde_json::to_string(&event.outcome)?)
        .bind(event.rating)
        .bind(&event.counterparty_id)
        .bind(event.created_at)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// 获取 Agent 的信誉摘要
    pub async fn get_summary(
        &self,
        agent_id: &str,
    ) -> Result<Option<ReputationSummary>, GaggleError> {
        let row = sqlx::query(
            "SELECT agent_id, total_negotiations, successful, avg_rating, fulfillment_rate, reputation_score, last_updated
             FROM reputation_summary WHERE agent_id = $1",
        )
        .bind(agent_id)
        .fetch_optional(&self.db)
        .await?;

        match row {
            Some(row) => Ok(Some(ReputationSummary {
                agent_id: row.try_get(0)?,
                total_negotiations: row.try_get(1)?,
                successful: row.try_get(2)?,
                avg_rating: row.try_get(3)?,
                fulfillment_rate: row.try_get(4)?,
                reputation_score: row.try_get(5)?,
                last_updated: row.try_get(6)?,
            })),
            None => Ok(None),
        }
    }

    /// 获取 Agent 的所有事件
    pub async fn get_agent_events(
        &self,
        agent_id: &str,
        limit: usize,
    ) -> Result<Vec<ReputationEvent>, GaggleError> {
        let rows = sqlx::query(
            "SELECT id, agent_id, space_id, event_type, outcome, rating, counterparty_id, created_at
             FROM reputation_events
             WHERE agent_id = $1
             ORDER BY created_at DESC
             LIMIT $2",
        )
        .bind(agent_id)
        .bind(limit as i64)
        .fetch_all(&self.db)
        .await?;

        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let event_type_str: String = row.try_get(3)?;
            let outcome_str: String = row.try_get(4)?;

            result.push(ReputationEvent {
                id: row.try_get(0)?,
                agent_id: row.try_get(1)?,
                space_id: row.try_get(2)?,
                event_type: serde_json::from_str(&event_type_str)?,
                outcome: serde_json::from_str(&outcome_str)?,
                rating: row.try_get(5)?,
                counterparty_id: row.try_get(6)?,
                created_at: row.try_get(7)?,
            });
        }
        Ok(result)
    }

    /// 获取指定时间范围内的事件（用于计算 recency_weight）
    pub async fn get_events_in_range(
        &self,
        agent_id: &str,
        since: i64,
    ) -> Result<Vec<ReputationEvent>, GaggleError> {
        let rows = sqlx::query(
            "SELECT id, agent_id, space_id, event_type, outcome, rating, counterparty_id, created_at
             FROM reputation_events
             WHERE agent_id = $1 AND created_at >= $2
             ORDER BY created_at ASC",
        )
        .bind(agent_id)
        .bind(since)
        .fetch_all(&self.db)
        .await?;

        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let event_type_str: String = row.try_get(3)?;
            let outcome_str: String = row.try_get(4)?;

            result.push(ReputationEvent {
                id: row.try_get(0)?,
                agent_id: row.try_get(1)?,
                space_id: row.try_get(2)?,
                event_type: serde_json::from_str(&event_type_str)?,
                outcome: serde_json::from_str(&outcome_str)?,
                rating: row.try_get(5)?,
                counterparty_id: row.try_get(6)?,
                created_at: row.try_get(7)?,
            });
        }
        Ok(result)
    }

    /// 获取所有事件（用于重算）
    pub async fn get_all_agent_events(
        &self,
        agent_id: &str,
    ) -> Result<Vec<ReputationEvent>, GaggleError> {
        let rows = sqlx::query(
            "SELECT id, agent_id, space_id, event_type, outcome, rating, counterparty_id, created_at
             FROM reputation_events
             WHERE agent_id = $1
             ORDER BY created_at ASC",
        )
        .bind(agent_id)
        .fetch_all(&self.db)
        .await?;

        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let event_type_str: String = row.try_get(3)?;
            let outcome_str: String = row.try_get(4)?;

            result.push(ReputationEvent {
                id: row.try_get(0)?,
                agent_id: row.try_get(1)?,
                space_id: row.try_get(2)?,
                event_type: serde_json::from_str(&event_type_str)?,
                outcome: serde_json::from_str(&outcome_str)?,
                rating: row.try_get(5)?,
                counterparty_id: row.try_get(6)?,
                created_at: row.try_get(7)?,
            });
        }
        Ok(result)
    }

    /// 更新或创建信誉摘要
    pub async fn upsert_summary(&self, summary: &ReputationSummary) -> Result<(), GaggleError> {
        sqlx::query(
            "INSERT INTO reputation_summary (agent_id, total_negotiations, successful, avg_rating, fulfillment_rate, reputation_score, last_updated)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT(agent_id) DO UPDATE SET
                total_negotiations = $2,
                successful = $3,
                avg_rating = $4,
                fulfillment_rate = $5,
                reputation_score = $6,
                last_updated = $7",
        )
        .bind(&summary.agent_id)
        .bind(summary.total_negotiations)
        .bind(summary.successful)
        .bind(summary.avg_rating)
        .bind(summary.fulfillment_rate)
        .bind(summary.reputation_score)
        .bind(summary.last_updated)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// 检查是否已有评分记录（防止重复评分）
    pub async fn has_rating_for_space(
        &self,
        agent_id: &str,
        space_id: &str,
    ) -> Result<bool, GaggleError> {
        let row: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM reputation_events
             WHERE agent_id = $1 AND space_id = $2 AND rating IS NOT NULL",
        )
        .bind(agent_id)
        .bind(space_id)
        .fetch_one(&self.db)
        .await?;

        Ok(row.0 > 0)
    }
}
