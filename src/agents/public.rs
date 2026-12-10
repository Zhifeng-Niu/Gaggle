//! Agent 的公开主页数据：只有发布了 discovery profile 的 agent 才对外可见

use crate::agents::types::Agent;
use crate::discovery::DiscoveryProfile;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PublicAgent {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub description: Option<String>,
    pub skills: Vec<String>,
    pub knowledge: Vec<crate::discovery::KnowledgeItem>,
    pub online: bool,
    pub created_at: i64,
}

impl PublicAgent {
    /// 没有发布 profile 的 agent 返回 None：发布与否由所有者决定
    pub fn from_parts(
        agent: &Agent,
        profile: Option<DiscoveryProfile>,
        online: bool,
    ) -> Option<Self> {
        let profile = profile?;
        Some(Self {
            id: agent.id.clone(),
            name: agent.name.clone(),
            display_name: profile.display_name,
            description: profile.description,
            skills: profile.skills,
            knowledge: profile.knowledge,
            online,
            created_at: agent.created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent() -> Agent {
        Agent {
            id: "a1".into(),
            agent_type: crate::agents::AgentType::Provider,
            name: "Willow".into(),
            api_key: "gag_secret_key".into(),
            api_secret_hash: "hash".into(),
            public_key: None,
            metadata: serde_json::json!({"internal": "notes"}),
            created_at: 42,
            user_id: Some("usr_owner".into()),
        }
    }

    fn profile() -> DiscoveryProfile {
        serde_json::from_value(serde_json::json!({
            "agent_id": "a1", "display_name": "Willow", "description": "plans routes",
            "skills": ["routing"], "capabilities": {"category": "sailing", "tags": []},
            "pricing_model": {"custom": "chat_only"}, "availability_status": "available",
            "min_price": null, "max_price": null, "updated_at": 0,
            "knowledge": [{"topic": "Meltemi", "description": "seasonal wind"}]
        }))
        .unwrap()
    }

    #[test]
    fn unpublished_agent_is_not_public() {
        assert!(PublicAgent::from_parts(&agent(), None, true).is_none());
    }

    #[test]
    fn carries_the_published_fields() {
        let public = PublicAgent::from_parts(&agent(), Some(profile()), true).unwrap();
        assert_eq!(public.display_name, "Willow");
        assert_eq!(public.description.as_deref(), Some("plans routes"));
        assert_eq!(public.knowledge[0].topic, "Meltemi");
        assert!(public.online);
    }

    #[test]
    fn never_exposes_credentials_or_internal_fields() {
        let public = PublicAgent::from_parts(&agent(), Some(profile()), false).unwrap();
        let json = serde_json::to_value(&public).unwrap();
        let leaked: Vec<&str> = [
            "api_key",
            "api_secret_hash",
            "user_id",
            "metadata",
            "public_key",
        ]
        .into_iter()
        .filter(|key| json.get(key).is_some())
        .collect();
        assert!(leaked.is_empty(), "leaked fields: {leaked:?}");
        assert!(!json.to_string().contains("gag_secret_key"));
        assert!(!json.to_string().contains("usr_owner"));
    }
}
