//! Whether an agent's start continues the task's conversation or begins one, and what it opens on.

use kangentic_agent_launch::prompt::{TemplateVars, interpolate_task_template};
use kangentic_config::databases::recorded_pty_grid;
use kangentic_db_repositories::{RepositoryError, SessionRepository, TerminalGrid};
use kangentic_shared_types::{SessionRecord, SessionRecordStatus};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SpawnMode {
    Resume,
    Fresh,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpawnIntent {
    pub mode: SpawnMode,
    /// The conversation to continue.
    pub agent_session_id: Option<String>,
    pub prompt: Option<String>,
    /// The session this start takes the place of.
    pub retire_record_id: Option<String>,
    /// The folder that session ran in.
    pub resume_from_cwd: Option<String>,
    /// The terminal size it last had.
    pub restored_grid: Option<TerminalGrid>,
    /// The permission mode it was started in.
    pub retired_permission_mode: Option<String>,
}

#[derive(Clone, Copy)]
pub struct SpawnIntentOptions<'a> {
    pub task_id: &'a str,
    pub session_type: &'a str,
    /// The column whose own conversation this is. `None` for the task's.
    pub isolated_swimlane_id: Option<&'a str>,
    pub prompt_template: Option<&'a str>,
    pub template_vars: &'a TemplateVars,
    pub resume_prompt: Option<&'a str>,
    /// Begins a new conversation even when there is one to continue.
    pub force_fresh: bool,
}

/// Whether the session has a conversation that a start can continue.
#[must_use]
pub fn is_resume_eligible(record: Option<&SessionRecord>) -> bool {
    record.is_some_and(|record| {
        record
            .agent_session_id
            .as_deref()
            .is_some_and(|id| !id.is_empty())
            && record.session_type != "run_script"
            && record.status != SessionRecordStatus::Queued
    })
}

/// # Errors
/// When the task's sessions cannot be read.
pub fn resolve_spawn_intent(
    sessions: Option<&SessionRepository<'_>>,
    options: &SpawnIntentOptions<'_>,
) -> Result<SpawnIntent, RepositoryError> {
    let latest = match sessions {
        Some(sessions) => sessions.get_latest_for_task_by_type_and_isolation(
            options.task_id,
            options.session_type,
            options.isolated_swimlane_id,
        )?,
        None => None,
    };
    let grid = latest
        .as_ref()
        .and_then(|record| recorded_pty_grid(record.last_pty_cols, record.last_pty_rows));
    let resume_prompt = options.resume_prompt.map(str::to_owned);
    if !options.force_fresh && is_resume_eligible(latest.as_ref()) {
        return Ok(SpawnIntent {
            mode: SpawnMode::Resume,
            prompt: resume_prompt,
            agent_session_id: latest
                .as_ref()
                .and_then(|record| record.agent_session_id.clone()),
            retire_record_id: latest.as_ref().map(|record| record.id.clone()),
            resume_from_cwd: latest.as_ref().map(|record| record.cwd.clone()),
            restored_grid: grid,
            retired_permission_mode: latest.and_then(|record| record.permission_mode),
        });
    }
    let replaced = latest.filter(|_| options.force_fresh);
    let template = options
        .prompt_template
        .filter(|template| !template.is_empty());
    Ok(SpawnIntent {
        mode: SpawnMode::Fresh,
        agent_session_id: None,
        prompt: match template {
            Some(template) => Some(interpolate_task_template(template, options.template_vars)),
            None => resume_prompt,
        },
        restored_grid: grid.filter(|_| replaced.is_some()),
        retire_record_id: replaced.map(|record| record.id),
        resume_from_cwd: None,
        retired_permission_mode: None,
    })
}
