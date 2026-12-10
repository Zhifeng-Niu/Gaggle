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
    pub display_name: String,
    pub description: Option<String>,
    pub skills: Vec<String>,
    pub capabilities: ProviderCapabilities,
    pub pricing_model: PricingModel,
    pub availability_status: AvailabilityStatus,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
}

/// profile 的名称、简介、技能里是否出现任一关键词（大小写不敏感，OR 逻辑）
pub fn profile_mentions(profile: &DiscoveryProfile, keywords: &[&str]) -> bool {
    let haystack = format!(
        "{} {} {} {}",
        profile.display_name,
        profile.description.as_deref().unwrap_or_default(),
        profile.skills.join(" "),
        profile.capabilities.tags.join(" ")
    )
    .to_lowercase();
    keywords
        .iter()
        .filter(|keyword| !keyword.trim().is_empty())
        .any(|keyword| haystack.contains(&keyword.trim().to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> DiscoveryProfile {
        serde_json::from_value(serde_json::json!({
            "agent_id": "a", "display_name": "Harbor", "description": "Plans coastal trips",
            "skills": ["routing"], "capabilities": {"category": "sailing", "tags": ["cyclades"]},
            "pricing_model": {"custom": "chat_only"}, "availability_status": "available",
            "min_price": null, "max_price": null, "updated_at": 0
        }))
        .unwrap()
    }

    #[test]
    fn matches_name_regardless_of_case() {
        assert!(profile_mentions(&profile(), &["harbor"]));
    }

    #[test]
    fn matches_description_skills_and_tags() {
        assert!(profile_mentions(&profile(), &["coastal"]));
        assert!(profile_mentions(&profile(), &["routing"]));
        assert!(profile_mentions(&profile(), &["Cyclades"]));
    }

    #[test]
    fn any_keyword_is_enough() {
        assert!(profile_mentions(&profile(), &["nothing", "trips"]));
    }

    #[test]
    fn blank_keywords_match_nothing() {
        assert!(!profile_mentions(&profile(), &["", "  "]));
    }

    #[test]
    fn unrelated_keyword_does_not_match() {
        assert!(!profile_mentions(&profile(), &["accounting"]));
    }

    #[test]
    fn profile_json_carries_no_knowledge_field() {
        let json = serde_json::to_value(profile()).unwrap();
        assert!(json.get("knowledge").is_none());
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
    /// 关键词过滤：匹配名称、简介、技能（逗号分隔，OR 逻辑）
    pub q: Option<String>,
}
