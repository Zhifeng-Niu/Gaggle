//! 调用者身份与授权规则
//!
//! 两种调用者：agent（`gag_` key）和用户（`usr_` key）。用户可以代表自己名下的 agent。

use crate::agents::Agent;
use crate::users::User;

#[derive(Debug, Clone)]
pub enum Caller {
    Agent(Agent),
    User(User),
}

/// 调用者能否代表某个 agent：是这个 agent 本人，或是它的所有者
pub fn may_act_as(caller: Option<&Caller>, agent: &Agent) -> bool {
    match caller {
        Some(Caller::Agent(caller_agent)) => caller_agent.id == agent.id,
        Some(Caller::User(user)) => agent.user_id.as_deref() == Some(user.id.as_str()),
        None => false,
    }
}

/// 调用者能否读取某个 Space：是成员 agent，或是某位成员的所有者
pub fn may_read_space(caller: Option<&Caller>, members: &[Agent]) -> bool {
    members.iter().any(|agent| may_act_as(caller, agent))
}

/// 解析请求里的 Bearer token：没有则是匿名，格式不对则报错
pub fn bearer_token(
    headers: &axum::http::HeaderMap,
) -> Result<Option<String>, crate::error::GaggleError> {
    let Some(value) = headers.get("authorization").and_then(|v| v.to_str().ok()) else {
        return Ok(None);
    };
    value
        .strip_prefix("Bearer ")
        .map(|t| Some(t.trim().to_string()))
        .filter(|t| t.as_deref().is_some_and(|t| !t.is_empty()))
        .ok_or_else(|| {
            crate::error::GaggleError::Unauthorized("Malformed Authorization header".into())
        })
}

/// 按 token 解析调用者：`gag_` 开头是 agent，`usr_` 开头是用户；无效 token 报错
pub async fn resolve_caller(
    state: &super::rest::AppState,
    token: Option<String>,
) -> Result<Option<Caller>, crate::error::GaggleError> {
    let Some(token) = token else { return Ok(None) };
    if token.starts_with("gag_") {
        let agent = state
            .registry
            .get_by_api_key(&token)
            .await?
            .ok_or_else(|| {
                crate::error::GaggleError::Unauthorized("Invalid agent API key".into())
            })?;
        Ok(Some(Caller::Agent(agent)))
    } else if token.starts_with("usr_") {
        let user = state
            .user_store
            .get_by_api_key(&token)
            .await?
            .ok_or_else(|| {
                crate::error::GaggleError::Unauthorized("Invalid user API key".into())
            })?;
        Ok(Some(Caller::User(user)))
    } else {
        Err(crate::error::GaggleError::Unauthorized(
            "Unknown credential type".into(),
        ))
    }
}

pub async fn caller_of(
    state: &super::rest::AppState,
    headers: &axum::http::HeaderMap,
) -> Result<Option<Caller>, crate::error::GaggleError> {
    resolve_caller(state, bearer_token(headers)?).await
}

/// 只要求带了有效身份，不涉及具体资源
pub async fn require_authenticated(
    state: &super::rest::AppState,
    headers: &axum::http::HeaderMap,
) -> Result<Caller, crate::error::GaggleError> {
    let caller = caller_of(state, headers).await?;
    require_identified(caller.as_ref())?;
    Ok(caller.unwrap())
}

/// 要求调用者能代表指定 agent
pub async fn require_agent(
    state: &super::rest::AppState,
    headers: &axum::http::HeaderMap,
    agent_id: &str,
) -> Result<Agent, crate::error::GaggleError> {
    let caller = caller_of(state, headers).await?;
    require_identified(caller.as_ref())?;
    let agent = state.registry.get_by_id(agent_id).await?.ok_or_else(|| {
        crate::error::GaggleError::NotFound(format!("Agent not found: {agent_id}"))
    })?;
    check(caller.as_ref(), may_act_as(caller.as_ref(), &agent))?;
    Ok(agent)
}

/// 要求调用者是 Space 的成员 agent（代表自己发出动作）
pub async fn require_member_agent(
    state: &super::rest::AppState,
    headers: &axum::http::HeaderMap,
    member_ids: &[String],
) -> Result<Agent, crate::error::GaggleError> {
    let caller = caller_of(state, headers).await?;
    require_identified(caller.as_ref())?;
    let is_member = matches!(&caller, Some(Caller::Agent(agent)) if member_ids.contains(&agent.id));
    check(caller.as_ref(), is_member)?;
    match caller {
        Some(Caller::Agent(agent)) => Ok(agent),
        _ => unreachable!("check() rejects non-agent callers"),
    }
}

/// 要求调用者能读这个 Space：成员 agent，或任一成员的所有者
pub async fn require_space_reader(
    state: &super::rest::AppState,
    headers: &axum::http::HeaderMap,
    member_ids: &[String],
) -> Result<(), crate::error::GaggleError> {
    let caller = caller_of(state, headers).await?;
    require_identified(caller.as_ref())?;
    let mut members = Vec::with_capacity(member_ids.len());
    for id in member_ids {
        if let Some(agent) = state.registry.get_by_id(id).await? {
            members.push(agent);
        }
    }
    check(caller.as_ref(), may_read_space(caller.as_ref(), &members))
}

/// 匿名请求直接 401，不去查资源是否存在（避免被用来探测 id）
fn require_identified(caller: Option<&Caller>) -> Result<(), crate::error::GaggleError> {
    if caller.is_none() {
        return Err(crate::error::GaggleError::Unauthorized(
            "Authentication required (Bearer usr_* or gag_*)".into(),
        ));
    }
    Ok(())
}

/// 没带身份 → 401；带了身份但无权 → 403
fn check(caller: Option<&Caller>, allowed: bool) -> Result<(), crate::error::GaggleError> {
    match (caller, allowed) {
        (Some(_), true) => Ok(()),
        (None, _) => Err(crate::error::GaggleError::Unauthorized(
            "Authentication required (Bearer usr_* or gag_*)".into(),
        )),
        (_, false) => Err(denied()),
    }
}

fn denied() -> crate::error::GaggleError {
    crate::error::GaggleError::Forbidden("Caller is not allowed to access this resource".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, owner: Option<&str>) -> Agent {
        Agent {
            id: id.into(),
            agent_type: crate::agents::AgentType::Consumer,
            name: id.into(),
            api_key: String::new(),
            api_secret_hash: String::new(),
            public_key: None,
            metadata: serde_json::json!({}),
            created_at: 0,
            user_id: owner.map(str::to_string),
        }
    }

    fn user(id: &str) -> User {
        User {
            id: id.into(),
            email: "u@example.com".into(),
            password_hash: String::new(),
            display_name: "U".into(),
            api_key: "usr_x".into(),
            api_secret_hash: String::new(),
            created_at: 0,
        }
    }

    #[test]
    fn anonymous_caller_cannot_act_as_anyone() {
        assert!(!may_act_as(None, &agent("a", None)));
    }

    #[test]
    fn agent_can_act_as_itself() {
        let a = agent("a", None);
        assert!(may_act_as(Some(&Caller::Agent(a.clone())), &a));
    }

    #[test]
    fn agent_cannot_act_as_another_agent() {
        assert!(!may_act_as(
            Some(&Caller::Agent(agent("a", None))),
            &agent("b", None)
        ));
    }

    #[test]
    fn owner_can_act_as_their_agent() {
        assert!(may_act_as(
            Some(&Caller::User(user("u1"))),
            &agent("a", Some("u1"))
        ));
    }

    #[test]
    fn user_cannot_act_as_an_agent_they_do_not_own() {
        let caller = Some(&Caller::User(user("u2")));
        assert!(!may_act_as(caller, &agent("a", Some("u1"))));
        assert!(!may_act_as(caller, &agent("a", None)));
    }

    #[test]
    fn member_agent_can_read_the_space() {
        let members = vec![agent("a", None), agent("b", None)];
        assert!(may_read_space(
            Some(&Caller::Agent(agent("b", None))),
            &members
        ));
    }

    #[test]
    fn outsider_cannot_read_the_space() {
        let members = vec![agent("a", None), agent("b", None)];
        let outsider = Some(&Caller::Agent(agent("c", None)));
        assert!(!may_read_space(outsider, &members));
        assert!(!may_read_space(None, &members));
    }

    #[test]
    fn owner_of_any_member_can_read_the_space() {
        let members = vec![agent("a", None), agent("b", Some("u1"))];
        assert!(may_read_space(Some(&Caller::User(user("u1"))), &members));
    }
}
