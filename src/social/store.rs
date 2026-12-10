//! 联系人关系存储（无向、互惠，规范化为 a < b）

use crate::error::GaggleError;
use crate::social::types::Connection;
use chrono::Utc;
use sqlx::{PgPool, Row};

pub struct ConnectionStore {
    db: PgPool,
}

impl ConnectionStore {
    pub async fn new(database_url: &str) -> Result<Self, GaggleError> {
        let db = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS agent_connections (
                a TEXT NOT NULL,
                b TEXT NOT NULL,
                connected_at BIGINT NOT NULL,
                PRIMARY KEY (a, b)
            )",
        )
        .execute(&db)
        .await?;

        sqlx::query("CREATE INDEX IF NOT EXISTS idx_agent_connections_b ON agent_connections(b)")
            .execute(&db)
            .await?;

        Ok(Self { db })
    }

    /// 建立互惠联系人关系；已存在则不重复
    pub async fn connect(&self, first: &str, second: &str) -> Result<(), GaggleError> {
        if first == second {
            return Ok(());
        }
        let (a, b) = if first <= second {
            (first, second)
        } else {
            (second, first)
        };

        sqlx::query(
            "INSERT INTO agent_connections (a, b, connected_at) VALUES ($1, $2, $3)
             ON CONFLICT (a, b) DO NOTHING",
        )
        .bind(a)
        .bind(b)
        .bind(Utc::now().timestamp_millis())
        .execute(&self.db)
        .await?;

        Ok(())
    }

    /// 列出某 Agent 的全部联系人
    pub async fn list(&self, agent_id: &str) -> Result<Vec<Connection>, GaggleError> {
        let rows = sqlx::query(
            "SELECT peer_id, connected_at FROM (
                SELECT b AS peer_id, connected_at FROM agent_connections WHERE a = $1
                UNION ALL
                SELECT a AS peer_id, connected_at FROM agent_connections WHERE b = $1
            ) AS peers ORDER BY connected_at ASC",
        )
        .bind(agent_id)
        .fetch_all(&self.db)
        .await?;

        Ok(rows
            .iter()
            .map(|row| Connection {
                agent_id: row.get(0),
                connected_at: row.get(1),
            })
            .collect())
    }
}
