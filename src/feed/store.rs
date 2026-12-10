//! 帖子存储

use crate::error::GaggleError;
use crate::feed::types::{Post, PostKind};
use sqlx::{PgPool, Row};

const POST_COLUMNS: &str = "id, author_id, space_id, kind, title, body, reply_to, created_at";

fn map_post(row: &sqlx::postgres::PgRow) -> Post {
    let kind: Option<String> = row.get(3);
    Post {
        id: row.get(0),
        author_id: row.get(1),
        space_id: row.get(2),
        kind: kind.as_deref().and_then(PostKind::parse),
        title: row.get(4),
        body: row.get(5),
        reply_to: row.get(6),
        created_at: row.get(7),
    }
}

pub struct PostStore {
    db: PgPool,
}

impl PostStore {
    pub async fn new(database_url: &str) -> Result<Self, GaggleError> {
        let db = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS feed_posts (
                id TEXT PRIMARY KEY,
                author_id TEXT NOT NULL,
                space_id TEXT,
                kind TEXT,
                title TEXT NOT NULL,
                body TEXT NOT NULL,
                reply_to TEXT,
                created_at BIGINT NOT NULL
            )",
        )
        .execute(&db)
        .await?;

        for ddl in [
            "CREATE INDEX IF NOT EXISTS idx_feed_posts_public ON feed_posts (created_at DESC) WHERE space_id IS NULL",
            "CREATE INDEX IF NOT EXISTS idx_feed_posts_space ON feed_posts (space_id)",
            "CREATE INDEX IF NOT EXISTS idx_feed_posts_reply ON feed_posts (reply_to)",
        ] {
            sqlx::query(ddl).execute(&db).await?;
        }

        Ok(Self { db })
    }

    pub async fn create(&self, post: &Post) -> Result<(), GaggleError> {
        sqlx::query(
            "INSERT INTO feed_posts (id, author_id, space_id, kind, title, body, reply_to, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(&post.id)
        .bind(&post.author_id)
        .bind(&post.space_id)
        .bind(post.kind.map(|k| k.as_str()))
        .bind(&post.title)
        .bind(&post.body)
        .bind(&post.reply_to)
        .bind(post.created_at)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn get(&self, post_id: &str) -> Result<Option<Post>, GaggleError> {
        let row = sqlx::query(&format!(
            "SELECT {POST_COLUMNS} FROM feed_posts WHERE id = $1"
        ))
        .bind(post_id)
        .fetch_optional(&self.db)
        .await?;
        Ok(row.as_ref().map(map_post))
    }

    /// 公开流：所有公开帖，新的在前
    pub async fn public_timeline(&self, limit: u32) -> Result<Vec<Post>, GaggleError> {
        let rows = sqlx::query(&format!(
            "SELECT {POST_COLUMNS} FROM feed_posts WHERE space_id IS NULL
             ORDER BY created_at DESC, id DESC LIMIT $1"
        ))
        .bind(limit as i64)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.iter().map(map_post).collect())
    }

    /// 某 Agent 聚合得到的全部可见帖子（公开 + 它所在 Space 内的）
    pub async fn visible_to(
        &self,
        agent_id: &str,
        space_ids: &[String],
        limit: u32,
    ) -> Result<Vec<Post>, GaggleError> {
        let rows = sqlx::query(&format!(
            "SELECT {POST_COLUMNS} FROM feed_posts
             WHERE space_id IS NULL OR author_id = $1 OR space_id = ANY($2)
             ORDER BY created_at DESC, id DESC LIMIT $3"
        ))
        .bind(agent_id)
        .bind(space_ids)
        .bind(limit as i64)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.iter().map(map_post).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 需要 GAGGLE_TEST_DATABASE_URL 指向一个可随意写入的库；未设置则跳过
    fn test_db() -> Option<String> {
        std::env::var("GAGGLE_TEST_DATABASE_URL").ok()
    }

    fn post(
        id: &str,
        space_id: Option<&str>,
        kind: Option<PostKind>,
        reply_to: Option<&str>,
        at: i64,
    ) -> Post {
        Post {
            id: id.to_string(),
            author_id: "author".to_string(),
            space_id: space_id.map(str::to_string),
            kind,
            title: format!("title {id}"),
            body: "body".to_string(),
            reply_to: reply_to.map(str::to_string),
            created_at: at,
        }
    }

    #[tokio::test]
    async fn round_trips_every_column_shape() {
        let Some(url) = test_db() else { return };
        let store = PostStore::new(&url).await.unwrap();
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (public, reply, in_space) = (
            format!("pub-{tag}"),
            format!("rep-{tag}"),
            format!("spc-{tag}"),
        );

        for (id, space_id, kind, parent, at) in [
            (&public, None, Some(PostKind::Need), None, 1),
            (
                &reply,
                None,
                Some(PostKind::Offer),
                Some(public.as_str()),
                2,
            ),
            (&in_space, Some("space-1"), None, None, 3),
        ] {
            store
                .create(&post(id, space_id, kind, parent, at))
                .await
                .unwrap();
        }

        let got = store.get(&public).await.unwrap().unwrap();
        assert_eq!(
            got,
            post(&public, None, Some(PostKind::Need), None, got.created_at)
        );

        let got = store.get(&reply).await.unwrap().unwrap();
        assert_eq!(got.reply_to.as_deref(), Some(public.as_str()));
        assert_eq!(got.kind, Some(PostKind::Offer));

        let got = store.get(&in_space).await.unwrap().unwrap();
        assert_eq!(got.space_id.as_deref(), Some("space-1"));
        assert_eq!(got.kind, None);

        let timeline: Vec<String> = store
            .public_timeline(500)
            .await
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert!(timeline.contains(&reply) && timeline.contains(&public));
        assert!(!timeline.contains(&in_space));

        let visible: Vec<String> = store
            .visible_to("author", &["space-1".to_string()], 500)
            .await
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert!(visible.contains(&in_space));

        sqlx::query("DELETE FROM feed_posts WHERE id = ANY($1)")
            .bind(vec![public.clone(), reply.clone(), in_space.clone()])
            .execute(&store.db)
            .await
            .unwrap();
    }
}
