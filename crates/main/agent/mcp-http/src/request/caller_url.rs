//! `caller-url.ts`: who calls, written as the last part of the server's address.

use url::Url;

/// What the id of an answer chat starts with.
pub const ANSWER_CALLER_PREFIX: &str = "answer-";
/// What the id of a workflow agent starts with.
pub const WORKFLOW_AGENT_CALLER_PREFIX: &str = "workflow-";

/// The address a session's agent calls, or `None` when the server is not running.
#[must_use]
pub fn append_caller_session(project_url: Option<&str>, caller_session_id: &str) -> Option<String> {
    let project_url = project_url.filter(|url| !url.is_empty())?;
    Some(format!("{project_url}/{caller_session_id}"))
}

#[must_use]
pub fn append_answer_caller(project_url: &str, chat_id: &str) -> String {
    format!("{project_url}/{ANSWER_CALLER_PREFIX}{chat_id}")
}

#[must_use]
pub fn is_answer_caller(caller_session_id: Option<&str>) -> bool {
    caller_session_id.is_some_and(|caller| caller.starts_with(ANSWER_CALLER_PREFIX))
}

#[must_use]
pub fn append_workflow_agent_caller(
    project_url: Option<&str>,
    workflow_id: &str,
) -> Option<String> {
    let project_url = project_url.filter(|url| !url.is_empty())?;
    Some(format!(
        "{project_url}/{WORKFLOW_AGENT_CALLER_PREFIX}{workflow_id}"
    ))
}

/// The workflow a caller plans, when it is a workflow agent.
#[must_use]
pub fn workflow_id_of_caller(caller_session_id: Option<&str>) -> Option<&str> {
    caller_session_id?
        .strip_prefix(WORKFLOW_AGENT_CALLER_PREFIX)
        .filter(|workflow_id| !workflow_id.is_empty())
}

/// Whether the address names a session, and not an answer chat or a workflow agent.
#[must_use]
pub fn url_names_task_session_caller(mcp_server_url: Option<&str>) -> bool {
    let Some(address) = mcp_server_url.and_then(|address| Url::parse(address).ok()) else {
        return false;
    };
    let mut segments = address
        .path()
        .split('/')
        .filter(|segment| !segment.is_empty());
    let (Some("mcp"), Some(_), Some(caller)) = (segments.next(), segments.next(), segments.next())
    else {
        return false;
    };
    !is_answer_caller(Some(caller)) && workflow_id_of_caller(Some(caller)).is_none()
}
