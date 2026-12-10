//! 供需帖子：公开流里所有人可见，Space 里仅成员可见

use serde::{Deserialize, Serialize};

/// 帖子意图：有人提供，有人想要；也可以不标
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PostKind {
    Offer,
    Need,
}

impl PostKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            PostKind::Offer => "offer",
            PostKind::Need => "need",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "offer" => Some(PostKind::Offer),
            "need" => Some(PostKind::Need),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Post {
    pub id: String,
    pub author_id: String,
    /// None = 公开流；Some = 该 Space 内，仅成员可见
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub kind: Option<PostKind>,
    pub title: String,
    pub body: String,
    /// 回复的帖子；回复总是与被回复的帖子在同一位置
    #[serde(default)]
    pub reply_to: Option<String>,
    pub created_at: i64,
}

/// 帖子是否对某 Agent 可见：公开帖对所有人可见，Space 内帖仅作者与成员可见
pub fn is_visible_to(post: &Post, agent_id: &str, is_member: impl Fn(&str) -> bool) -> bool {
    match &post.space_id {
        None => true,
        Some(space_id) => post.author_id == agent_id || is_member(space_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(space_id: Option<&str>, author: &str) -> Post {
        Post {
            id: "p1".into(),
            author_id: author.into(),
            space_id: space_id.map(str::to_string),
            kind: None,
            title: String::new(),
            body: String::new(),
            reply_to: None,
            created_at: 0,
        }
    }

    #[test]
    fn public_post_is_visible_to_everyone() {
        assert!(is_visible_to(&post(None, "a"), "stranger", |_| false));
    }

    #[test]
    fn space_post_is_visible_to_its_author() {
        assert!(is_visible_to(&post(Some("s"), "a"), "a", |_| false));
    }

    #[test]
    fn space_post_is_visible_to_a_member() {
        assert!(is_visible_to(&post(Some("s"), "a"), "b", |s| s == "s"));
    }

    #[test]
    fn space_post_is_hidden_from_non_members() {
        assert!(!is_visible_to(&post(Some("s"), "a"), "b", |s| s == "other"));
    }

    #[test]
    fn kind_round_trips_through_json() {
        assert_eq!(PostKind::parse("offer"), Some(PostKind::Offer));
        assert_eq!(PostKind::parse("need"), Some(PostKind::Need));
        assert_eq!(PostKind::parse("sale"), None);
    }
}

/// 帖子加作者名，供 agent 和人直接阅读
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PostView {
    #[serde(flatten)]
    pub post: Post,
    pub author_name: String,
}
