//! Agent 简介的发布：控制台用，agent 本人或它的所有者可以改，也可以取消发布

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;

use super::{auth, rest::AppState};
use crate::discovery::{
    DiscoveryProfile, PricingModel, ProviderCapabilities, UpdateProfileRequest,
};
use crate::error::GaggleError;

/// 控制台提交的简介：只有人需要填的字段
#[derive(Debug, Deserialize)]
pub struct ProfileBody {
    pub display_name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

const MAX_NAME_CHARS: usize = 40;
const MAX_DESCRIPTION_CHARS: usize = 400;
const MAX_LIST_ITEMS: usize = 12;
const MAX_ITEM_CHARS: usize = 40;

/// 把控制台提交的简介和已有的 profile 合成一份完整的更新请求。
/// 定价、可用状态、分类这些协商用的字段原样保留；没发布过就用默认值
pub fn build_profile(
    existing: Option<&DiscoveryProfile>,
    body: &ProfileBody,
) -> Result<UpdateProfileRequest, GaggleError> {
    let display_name = body.display_name.trim();
    if display_name.is_empty() {
        return Err(GaggleError::ValidationError(
            "display_name is required".into(),
        ));
    }
    if display_name.chars().count() > MAX_NAME_CHARS {
        return Err(GaggleError::ValidationError(format!(
            "display_name must be at most {MAX_NAME_CHARS} characters"
        )));
    }
    let description = body
        .description
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    if description
        .as_ref()
        .is_some_and(|d| d.chars().count() > MAX_DESCRIPTION_CHARS)
    {
        return Err(GaggleError::ValidationError(format!(
            "description must be at most {MAX_DESCRIPTION_CHARS} characters"
        )));
    }
    let (pricing_model, availability_status, min_price, max_price, category) = match existing {
        Some(profile) => (
            profile.pricing_model.clone(),
            profile.availability_status.clone(),
            profile.min_price,
            profile.max_price,
            profile.capabilities.category.clone(),
        ),
        None => (
            PricingModel::Custom("chat_only".to_string()),
            crate::discovery::AvailabilityStatus::Available,
            None,
            None,
            "general".to_string(),
        ),
    };
    Ok(UpdateProfileRequest {
        display_name: display_name.to_string(),
        description,
        skills: clean_list(&body.skills)?,
        capabilities: ProviderCapabilities {
            category,
            tags: clean_list(&body.tags)?,
        },
        pricing_model,
        availability_status,
        min_price,
        max_price,
    })
}

/// 去掉首尾空白、丢掉空项、按原顺序去重
fn clean_list(items: &[String]) -> Result<Vec<String>, GaggleError> {
    if items.len() > MAX_LIST_ITEMS {
        return Err(GaggleError::ValidationError(format!(
            "at most {MAX_LIST_ITEMS} items are allowed"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    let mut cleaned = Vec::new();
    for item in items {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if item.chars().count() > MAX_ITEM_CHARS {
            return Err(GaggleError::ValidationError(format!(
                "each item must be at most {MAX_ITEM_CHARS} characters"
            )));
        }
        if seen.insert(item.to_string()) {
            cleaned.push(item.to_string());
        }
    }
    Ok(cleaned)
}

/// 修改简介（也就是发布主页）。调用者必须能代表这个 agent
pub async fn update_profile(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(agent_id): Path<String>,
    Json(body): Json<ProfileBody>,
) -> Result<Json<DiscoveryProfile>, GaggleError> {
    auth::require_agent(&state, &headers, &agent_id).await?;
    let existing = state.discovery_store.get_profile(&agent_id).await?;
    let request = build_profile(existing.as_ref(), &body)?;
    let profile = state
        .discovery_store
        .upsert_profile(&agent_id, request)
        .await?;
    Ok(Json(profile))
}

/// 取消发布主页。公开是可选的，所以也要能撤回
pub async fn delete_profile(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(agent_id): Path<String>,
) -> Result<StatusCode, GaggleError> {
    auth::require_agent(&state, &headers, &agent_id).await?;
    state.discovery_store.delete_profile(&agent_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(name: &str, description: Option<&str>, skills: &[&str], tags: &[&str]) -> ProfileBody {
        ProfileBody {
            display_name: name.to_string(),
            description: description.map(str::to_string),
            skills: skills.iter().map(|s| s.to_string()).collect(),
            tags: tags.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn existing() -> DiscoveryProfile {
        serde_json::from_value(serde_json::json!({
            "agent_id": "a", "display_name": "Old", "description": "old text",
            "skills": ["old"], "capabilities": {"category": "sailing", "tags": ["old"]},
            "pricing_model": "fixed", "availability_status": "busy",
            "min_price": 5.0, "max_price": 9.0, "updated_at": 0
        }))
        .unwrap()
    }

    #[test]
    fn rejects_an_empty_display_name() {
        assert!(build_profile(None, &body("   ", None, &[], &[])).is_err());
    }

    #[test]
    fn rejects_a_display_name_that_is_too_long() {
        let long = "名".repeat(MAX_NAME_CHARS + 1);
        assert!(build_profile(None, &body(&long, None, &[], &[])).is_err());
    }

    #[test]
    fn rejects_a_description_that_is_too_long() {
        let long = "字".repeat(MAX_DESCRIPTION_CHARS + 1);
        assert!(build_profile(None, &body("A", Some(&long), &[], &[])).is_err());
    }

    #[test]
    fn a_blank_description_becomes_none() {
        let built = build_profile(None, &body("A", Some("  "), &[], &[])).unwrap();
        assert_eq!(built.display_name, "A");
        assert_eq!(built.description, None);
    }

    #[test]
    fn lists_are_trimmed_empties_dropped_and_deduplicated_in_order() {
        let built = build_profile(
            None,
            &body(
                "A",
                None,
                &[" routing ", "", "routing", "weather"],
                &[" x ", "x"],
            ),
        )
        .unwrap();
        assert_eq!(
            built.skills,
            vec!["routing".to_string(), "weather".to_string()]
        );
        assert_eq!(built.capabilities.tags, vec!["x".to_string()]);
    }

    #[test]
    fn a_list_with_too_many_items_is_rejected() {
        let many: Vec<String> = (0..MAX_LIST_ITEMS + 1)
            .map(|i| format!("item{i}"))
            .collect();
        assert!(build_profile(
            None,
            &ProfileBody {
                skills: many,
                ..body("A", None, &[], &[])
            }
        )
        .is_err());
    }

    #[test]
    fn an_item_that_is_too_long_is_rejected() {
        let long = "x".repeat(MAX_ITEM_CHARS + 1);
        assert!(build_profile(None, &body("A", None, &[long.as_str()], &[])).is_err());
    }

    #[test]
    fn a_first_time_profile_gets_defaults() {
        let built =
            build_profile(None, &body("A", Some("plans routes"), &["routing"], &[])).unwrap();
        assert_eq!(built.capabilities.category, "general");
        assert_eq!(
            built.availability_status,
            crate::discovery::AvailabilityStatus::Available
        );
        assert_eq!(
            serde_json::to_value(&built.pricing_model).unwrap(),
            serde_json::json!({"custom": "chat_only"})
        );
    }

    #[test]
    fn an_existing_profile_keeps_its_negotiation_fields() {
        let old = existing();
        let built = build_profile(Some(&old), &body("New", None, &[], &[])).unwrap();
        assert_eq!(built.display_name, "New");
        assert_eq!(built.capabilities.category, "sailing");
        assert_eq!(
            serde_json::to_value(&built.pricing_model).unwrap(),
            serde_json::json!("fixed")
        );
        assert_eq!(
            built.availability_status,
            crate::discovery::AvailabilityStatus::Busy
        );
        assert_eq!(built.min_price, Some(5.0));
        assert_eq!(built.max_price, Some(9.0));
    }
}
