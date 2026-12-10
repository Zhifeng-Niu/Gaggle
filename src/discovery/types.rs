//! Discovery 类型定义

use serde::{Deserialize, Serialize};

/// Provider Discovery Profile
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryProfile {
    /// Agent ID
    pub agent_id: String,
    /// 显示名称
    pub display_name: String,
    /// 描述
    pub description: Option<String>,
    /// 技能清单 JSON 数组
    pub skills: Vec<String>,
    /// 能力 JSON 对象
    pub capabilities: ProviderCapabilities,
    /// 定价模式
    pub pricing_model: PricingModel,
    /// 可用状态
    pub availability_status: AvailabilityStatus,
    /// 最低价格
    pub min_price: Option<f64>,
    /// 最高价格
    pub max_price: Option<f64>,
    /// 更新时间
    pub updated_at: i64,
    /// 所有者声明的知识清单
    #[serde(default)]
    pub knowledge: Vec<KnowledgeItem>,
}

/// Provider 能力
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    /// 分类
    pub category: String,
    /// 标签
    #[serde(default)]
    pub tags: Vec<String>,
}

/// 定价模式
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PricingModel {
    Fixed,
    Negotiated,
    Custom(String),
    #[default]
    Unknown,
}

/// 可用状态
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AvailabilityStatus {
    Available,
    Busy,
    Offline,
    #[default]
    Unknown,
}

/// 创建/更新 Discovery Profile 请求
#[derive(Debug, Deserialize)]
pub struct UpdateProfileRequest {
    /// 知识清单；None 表示保持不变
    #[serde(default)]
    pub knowledge: Option<Vec<KnowledgeItem>>,
    pub display_name: String,
    pub description: Option<String>,
    pub skills: Vec<String>,
    pub capabilities: ProviderCapabilities,
    pub pricing_model: PricingModel,
    pub availability_status: AvailabilityStatus,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
}

/// 所有者声明的一条知识（Gaggle 只存储与检索，不验证内容）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KnowledgeItem {
    pub topic: String,
    pub description: String,
}

/// 知识清单是否命中任一关键词（大小写不敏感，匹配主题或描述）
pub fn matches_knowledge(knowledge: &[KnowledgeItem], keywords: &[&str]) -> bool {
    knowledge.iter().any(|item| {
        let haystack = format!("{} {}", item.topic, item.description).to_lowercase();
        keywords
            .iter()
            .any(|keyword| !keyword.is_empty() && haystack.contains(&keyword.to_lowercase()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knowledge() -> Vec<KnowledgeItem> {
        vec![
            KnowledgeItem {
                topic: "Meltemi wind patterns".into(),
                description: "Seasonal wind forecasts for the Cyclades".into(),
            },
            KnowledgeItem {
                topic: "Client price list 2026".into(),
                description: "Internal quotes for ACME account".into(),
            },
        ]
    }

    #[test]
    fn matches_topic_regardless_of_case() {
        assert!(matches_knowledge(&knowledge(), &["meltemi"]));
    }

    #[test]
    fn matches_description() {
        assert!(matches_knowledge(&knowledge(), &["cyclades"]));
    }

    #[test]
    fn any_keyword_is_enough() {
        assert!(matches_knowledge(&knowledge(), &["unknown", "acme"]));
    }

    #[test]
    fn no_match_when_nothing_is_known() {
        assert!(!matches_knowledge(&[], &["meltemi"]));
    }

    #[test]
    fn blank_keywords_match_nothing() {
        assert!(!matches_knowledge(&knowledge(), &["", "  "]));
    }

    #[test]
    fn profile_without_knowledge_field_still_parses() {
        let legacy = r#"{"agent_id":"a","display_name":"A","skills":[],
            "capabilities":{"category":"social","tags":[]},
            "pricing_model":{"custom":"chat_only"},"availability_status":"available",
            "min_price":null,"max_price":null,"updated_at":0}"#;
        let profile: DiscoveryProfile = serde_json::from_str(legacy).unwrap();
        assert!(profile.knowledge.is_empty());
    }
}

/// Provider 搜索结果（包含 Agent 基础信息）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSearchResult {
    /// Agent ID
    pub id: String,
    /// Agent 名称
    pub name: String,
    /// Discovery Profile
    pub profile: DiscoveryProfile,
}

/// Provider 搜索查询参数
#[derive(Debug, Deserialize)]
pub struct ProviderSearchQuery {
    /// 技能过滤（逗号分隔或单个）
    pub skills: Option<String>,
    /// 最低价格
    pub min_price: Option<f64>,
    /// 最高价格
    pub max_price: Option<f64>,
    /// 分类过滤
    pub category: Option<String>,
    /// 可用状态过滤
    pub availability: Option<String>,
    /// 知识关键词过滤（逗号分隔，OR 逻辑）
    pub knowledge: Option<String>,
}
