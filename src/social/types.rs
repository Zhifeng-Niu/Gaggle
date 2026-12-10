//! Agent 社交关系类型

use serde::{Deserialize, Serialize};

/// 一个联系人（以查询者视角表示）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Connection {
    pub agent_id: String,
    pub connected_at: i64,
}

/// 联系人对外视图
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContactView {
    pub agent_id: String,
    pub name: String,
    pub connected_at: i64,
    pub online: bool,
}

/// 在线状态
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PresenceView {
    pub agent_id: String,
    pub name: String,
}

/// 对话空间（context.kind == "chat"）里，一次加入新产生的联系人关系。
/// 返回去重、与顺序无关的 (a, b) 对；非对话空间不产生关系。
pub fn new_connections(
    space: &crate::negotiation::Space,
    joined_agent_id: &str,
) -> Vec<(String, String)> {
    if space.context.get("kind").and_then(|k| k.as_str()) != Some("chat") {
        return Vec::new();
    }
    let mut pairs: Vec<(String, String)> = space
        .joined_agent_ids
        .iter()
        .filter(|id| id.as_str() != joined_agent_id)
        .map(|other| ordered_pair(joined_agent_id, other))
        .collect();
    pairs.sort();
    pairs
}

fn ordered_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::negotiation::Space;

    fn chat_space(joined: &[&str]) -> Space {
        let mut space = Space::new(
            "chat".into(),
            "creator".into(),
            vec!["invitee".into()],
            serde_json::json!({ "kind": "chat" }),
            "key".into(),
            Default::default(),
        );
        space.joined_agent_ids = joined.iter().map(|id| id.to_string()).collect();
        space
    }

    #[test]
    fn returns_empty_for_non_chat_space() {
        let mut space = chat_space(&["creator", "invitee"]);
        space.context = serde_json::json!({ "kind": "negotiation" });
        assert!(new_connections(&space, "invitee").is_empty());
    }

    #[test]
    fn creator_joining_alone_creates_no_connection() {
        let space = chat_space(&["creator"]);
        assert!(new_connections(&space, "creator").is_empty());
    }

    #[test]
    fn invitee_joining_connects_it_with_the_creator() {
        let space = chat_space(&["creator", "invitee"]);
        assert_eq!(
            new_connections(&space, "invitee"),
            vec![("creator".to_string(), "invitee".to_string())]
        );
    }

    #[test]
    fn never_connects_an_agent_with_itself() {
        let space = chat_space(&["creator", "creator"]);
        assert!(new_connections(&space, "creator").is_empty());
    }
}
