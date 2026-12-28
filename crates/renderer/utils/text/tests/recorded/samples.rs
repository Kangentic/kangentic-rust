//! Whole records from the few fields a recording gives, and the errors of a call to main.

use std::sync::LazyLock;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::reported_failure_marker::{
    has_reported_failure_marker, without_reported_failure_marker,
};
use kangentic_shared_types::{
    ActivityReason, ActivityState, OrUnknown, PermissionWaitKind, Project, ProjectPathProbe,
    Session, Swimlane, Task,
};
use kangentic_ui_utils_text::open::{AgentWaitKind, IpcErrorTexts};
use regex::Regex;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// `nulls` are the fields that have to be there and may be null.
fn filled<Record: DeserializeOwned>(mut record: Value, nulls: &[&str], fields: &Value) -> Record {
    for name in nulls {
        record[name] = Value::Null;
    }
    for (name, value) in fields.as_object().unwrap() {
        record[name] = value.clone();
    }
    serde_json::from_value(record).unwrap()
}

pub fn task(fields: &Value) -> Task {
    let whole = json!({
        "id": "t1", "display_id": 1, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "todo", "position": 0, "labels": [], "priority": 0, "run_mode": "agent",
        "automations_disabled": false, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        "attachment_count": 0, "created_at": "", "updated_at": "",
    });
    let nulls = [
        "agent",
        "session_id",
        "worktree_path",
        "worktree_folder",
        "worktree_skip_reason",
        "branch_name",
        "pr_number",
        "pr_url",
        "pr_state",
        "pr_merge_readiness",
        "pr_head_sha",
        "pr_head_branch",
        "pr_head_repository",
        "pr_maintainer_can_push",
        "pr_head_local_sha",
        "head_sha",
        "pushed_branch",
        "external_id",
        "external_source",
        "external_url",
        "base_branch",
        "resolved_base_branch",
        "use_worktree",
        "model_override",
        "effort_override",
        "agent_override",
        "permission_mode",
        "auto_command",
        "profile_id",
        "workflow_id",
        "workflow_project_id",
        "route_start_swimlane_id",
        "route_last_swimlane_id",
        "canvas_x",
        "canvas_y",
        "plan_approval",
        "auto_command_state",
        "auto_command_text",
        "auto_command_error",
        "auto_command_at",
        "detail_view_state",
        "archived_at",
    ];
    filled(whole, &nulls, fields)
}

pub fn session(fields: &Value) -> Session {
    let whole = json!({
        "id": "s1", "taskId": "t1", "projectId": "p", "pid": null, "status": "running", "shell": "sh",
        "cwd": "/", "startedAt": "", "exitCode": null, "resuming": false,
    });
    filled(whole, &["agentSessionId"], fields)
}

pub fn swimlane(fields: &Value) -> Swimlane {
    let whole = json!({
        "id": "a", "name": "", "position": 0, "color": "", "is_archived": false, "is_ghost": false,
        "auto_spawn": false, "auto_command_mode": "", "first_message_enabled": false, "plan_approval": "",
        "handoff_context": false, "session_target": "", "session_spawn_strategy": "", "created_at": "",
    });
    let nulls = [
        "description",
        "role",
        "icon",
        "permission_mode",
        "auto_command",
        "first_message",
        "first_message_filter",
        "first_message_condition",
        "plan_exit_target_id",
        "agent_override",
        "model_override",
        "effort_override",
        "max_agents",
    ];
    filled(whole, &nulls, fields)
}

pub fn project(fields: &Value) -> Project {
    let whole = json!({
        "id": "p", "name": "", "path": "", "default_agent": "", "position": 0, "last_opened": "",
        "created_at": "",
    });
    let nulls = ["github_url", "default_model", "default_effort", "group_id"];
    filled(whole, &nulls, fields)
}

pub fn probe(suggested_name: &str) -> ProjectPathProbe {
    let whole = json!({
        "exists": true, "isDirectory": true, "isGitRepo": true, "isInsideWorktree": false,
        "hasCommits": true, "currentBranch": null, "alreadyRegisteredProjectId": null,
    });
    filled(whole, &[], &json!({ "suggestedName": suggested_name }))
}

pub fn caught(name: &str, message: &str) -> CaughtError {
    CaughtError {
        name: Some(name.to_owned()),
        message: message.to_owned(),
        ..CaughtError::default()
    }
}

/// `agentWaitKind` in `src/renderer/components/board/agent-wait.ts`, which another crate ports.
pub fn wait_kind(
    state: Option<ActivityState>,
    reason: Option<&ActivityReason>,
) -> Option<AgentWaitKind> {
    if state != Some(ActivityState::Permission) {
        return None;
    }
    let Some(ActivityReason::Permission { wait_kind, .. }) = reason else {
        return Some(AgentWaitKind::Unknown);
    };
    Some(match wait_kind.as_ref().and_then(OrUnknown::known) {
        Some(PermissionWaitKind::Question) => AgentWaitKind::Question,
        Some(PermissionWaitKind::Approval) => AgentWaitKind::Approval,
        None => AgentWaitKind::Unknown,
    })
}

/// The three functions of `src/renderer/lib/ipc-error.ts`, which another crate ports.
pub const IPC_ERROR_TEXTS: IpcErrorTexts = IpcErrorTexts {
    describe,
    as_sentence,
    was_reported: |error| has_reported_failure_marker(&error.message),
};

fn describe(error: &CaughtError, fallback: Option<&str>) -> String {
    static CHANNEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^Error invoking remote method '[^']*':\s*").unwrap());
    static CLASS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:[A-Z][A-Za-z0-9_$]*)?Error:\s*").unwrap());
    let without_channel = CHANNEL.replace(&error.message, "");
    let without_marker = without_reported_failure_marker(&without_channel);
    let text = CLASS.replace(without_marker, "").trim().to_owned();
    if text.is_empty() {
        fallback.unwrap_or("Unknown error").to_owned()
    } else {
        text
    }
}

fn as_sentence(reason: &str) -> String {
    static LOWERCASE_WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-z]+(?:[\s,:;]|$)").unwrap());
    let reason = reason.trim();
    if reason.is_empty() {
        return "No reason was given.".to_owned();
    }
    let mut sentence = reason.to_owned();
    if LOWERCASE_WORD.is_match(reason) {
        sentence[..1].make_ascii_uppercase();
    }
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}
