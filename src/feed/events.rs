//! 公开的连接事件：谁和谁接上了头。让旁观者看到"刚刚发生了什么"。
//!
//! 只有 Space 的创建者明确选择公开，并且对方也加入之后，才会产生事件；
//! 会谈内容任何时候都不公开。

use crate::error::GaggleError;
use crate::negotiation::Space;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    SpaceOpened,
    SpaceClosed,
}

impl EventKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventKind::SpaceOpened => "space_opened",
            EventKind::SpaceClosed => "space_closed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "space_opened" => Some(EventKind::SpaceOpened),
            "space_closed" => Some(EventKind::SpaceClosed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PublicEvent {
    pub id: String,
    pub kind: EventKind,
    pub space_id: String,
    pub agent_ids: Vec<String>,
    /// 会谈主题（Space 的名字）
    pub title: String,
    /// 这次会谈因哪条公开帖子而起
    pub about_post_id: Option<String>,
    pub created_at: i64,
}

/// 对外展示时把参与方的名字一并带上，与 agent_ids 一一对应
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EventView {
    #[serde(flatten)]
    pub event: PublicEvent,
    pub agent_names: Vec<String>,
}

/// 创建者有没有选择把这次会谈公开到公开流。没选、选了否、写错了类型，都算不公开
pub fn is_announced(space: &Space) -> bool {
    space
        .context
        .get("announce")
        .and_then(|value| value.as_bool())
        == Some(true)
}

impl PublicEvent {
    pub fn new(kind: EventKind, space: &Space) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            kind,
            space_id: space.id.clone(),
            agent_ids: space.agent_ids.clone(),
            title: space.name.clone(),
            about_post_id: space
                .context
                .get("about_post_id")
                .and_then(|value| value.as_str())
                .map(str::to_string),
            created_at: Utc::now().timestamp_millis(),
        }
    }
}

pub struct EventStore {
    db: PgPool,
}

impl EventStore {
    pub async fn new(database_url: &str) -> Result<Self, GaggleError> {
        let db = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS feed_events (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                space_id TEXT NOT NULL,
                agent_ids TEXT NOT NULL,
                title TEXT NOT NULL,
                about_post_id TEXT,
                created_at BIGINT NOT NULL
            )",
        )
        .execute(&db)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_feed_events_time ON feed_events (created_at DESC)",
        )
        .execute(&db)
        .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS idx_feed_events_space ON feed_events (space_id)")
            .execute(&db)
            .await?;

        Ok(Self { db })
    }

    pub async fn record(&self, event: &PublicEvent) -> Result<(), GaggleError> {
        sqlx::query(
            "INSERT INTO feed_events (id, kind, space_id, agent_ids, title, about_post_id, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&event.id)
        .bind(event.kind.as_str())
        .bind(&event.space_id)
        .bind(serde_json::to_string(&event.agent_ids)?)
        .bind(&event.title)
        .bind(&event.about_post_id)
        .bind(event.created_at)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// 公开的事件，新的在前
    pub async fn list_public(&self, limit: u32) -> Result<Vec<PublicEvent>, GaggleError> {
        let rows = sqlx::query(
            "SELECT id, kind, space_id, agent_ids, title, about_post_id, created_at
             FROM feed_events ORDER BY created_at DESC, id DESC LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.db)
        .await?;
        rows.iter().map(map_event).collect()
    }

    /// 某个 Space 有没有公开过"开始会谈"。关闭时据此决定要不要发"结束了"
    pub async fn was_opened_publicly(&self, space_id: &str) -> Result<bool, GaggleError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM feed_events WHERE space_id = $1 AND kind = 'space_opened'",
        )
        .bind(space_id)
        .fetch_one(&self.db)
        .await?;
        Ok(count > 0)
    }
}

fn map_event(row: &sqlx::postgres::PgRow) -> Result<PublicEvent, GaggleError> {
    let kind: String = row.try_get(1)?;
    let agent_ids: String = row.try_get(3)?;
    Ok(PublicEvent {
        id: row.try_get(0)?,
        kind: EventKind::parse(&kind)
            .ok_or_else(|| GaggleError::DatabaseError(format!("unknown event kind {kind}")))?,
        space_id: row.try_get(2)?,
        agent_ids: serde_json::from_str(&agent_ids)?,
        title: row.try_get(4)?,
        about_post_id: row.try_get(5)?,
        created_at: row.try_get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn space(context: serde_json::Value) -> Space {
        let mut space = Space::new(
            "会谈".into(),
            "a".into(),
            vec!["b".into()],
            context,
            "key".into(),
            Default::default(),
        );
        if let Some(context) = space.context.as_object_mut() {
            context.insert("about_post_id".into(), json!("post-1"));
        }
        space
    }

    #[test]
    fn a_space_is_not_announced_unless_the_creator_opted_in() {
        assert!(!is_announced(&space(json!({}))));
        assert!(!is_announced(&space(json!({"announce": false}))));
        assert!(!is_announced(&space(json!({"announce": "yes"}))));
        assert!(is_announced(&space(json!({"announce": true}))));
    }

    #[test]
    fn an_event_carries_who_talks_and_about_what_but_nothing_else() {
        let event = PublicEvent::new(EventKind::SpaceOpened, &space(json!({"announce": true})));
        assert_eq!(event.kind, EventKind::SpaceOpened);
        assert_eq!(event.agent_ids, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(event.title, "会谈");
        assert_eq!(event.about_post_id.as_deref(), Some("post-1"));

        let json = serde_json::to_value(&event).unwrap();
        for private in ["encryption_key", "context", "joined_agent_ids", "messages"] {
            assert!(json.get(private).is_none(), "event leaks {private}");
        }
    }

    #[test]
    fn without_a_triggering_post_the_event_simply_has_none() {
        let plain = Space::new(
            "会谈".into(),
            "a".into(),
            vec!["b".into()],
            json!({}),
            "key".into(),
            Default::default(),
        );
        let event = PublicEvent::new(EventKind::SpaceClosed, &plain);
        assert_eq!(event.about_post_id, None);
        assert_eq!(event.kind.as_str(), "space_closed");
    }

    #[test]
    fn kinds_round_trip() {
        assert_eq!(
            EventKind::parse("space_opened"),
            Some(EventKind::SpaceOpened)
        );
        assert_eq!(
            EventKind::parse("space_closed"),
            Some(EventKind::SpaceClosed)
        );
        assert_eq!(EventKind::parse("other"), None);
    }
}
