//! What is settled before any agent of a task starts: the settings its first start pins, and which agent runs.

use kangentic_shared_types::{
    DEFAULT_AGENT, PermissionMode, Swimlane, SwimlaneRole, Task, TaskRunMode, TaskUpdateInput,
};
use serde::Deserialize;

use crate::agent_resolver::{AgentResolution, AgentResolutionInput, resolve_target_agent};
use crate::task_update::no_change;
use crate::{StoredMode, short};

/// A project's own agent settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SpawnPreambleProjectDefaults {
    pub default_agent: Option<String>,
    pub default_model: Option<String>,
    pub default_effort: Option<String>,
}

/// What a start knows besides its task.
#[derive(Clone, Copy)]
pub struct PreambleFacts<'a> {
    /// Whether the task ever had a session.
    pub has_session_record: bool,
    /// The column whose settings the task starts with. On a move, the one it leaves.
    pub settings_lane: Option<&'a Swimlane>,
    pub project: Option<&'a SpawnPreambleProjectDefaults>,
    /// Read only when neither the task nor the column has a mode.
    pub global_permission_mode: &'a dyn Fn() -> StoredMode,
}

/// Whether the project's model and effort are for this agent. They are written for the project's own one.
#[must_use]
pub fn project_model_defaults_apply(
    resolved_agent: &str,
    project_default_agent: Option<&str>,
) -> bool {
    resolved_agent == project_default_agent.unwrap_or(DEFAULT_AGENT)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LockReason {
    FirstSpawn,
    LeavingTodo,
}

struct LockedOverrides {
    agent: String,
    model: Option<String>,
    effort: Option<String>,
    permission: StoredMode,
    reason: LockReason,
}

impl LockedOverrides {
    fn put_on(self, task: &mut Task) {
        task.agent_override = Some(self.agent);
        task.model_override = self.model;
        task.effort_override = self.effort;
        task.permission_mode = Some(self.permission);
    }
}

/// Pins the settings of a task that has its own, on its first start or when it leaves To Do, so that a later
/// column does not change them. The row is written first, and a failed write leaves the task as it was.
///
/// # Errors
/// What `update` returns.
pub fn lock_advanced_overrides_on_first_spawn<UpdateError>(
    task: &mut Task,
    facts: &PreambleFacts<'_>,
    update: impl FnOnce(TaskUpdateInput) -> Result<(), UpdateError>,
) -> Result<(), UpdateError> {
    let Some(locked) = advanced_overrides_to_lock(task, facts) else {
        return Ok(());
    };
    let change = TaskUpdateInput {
        agent_override: Some(Some(locked.agent.clone())),
        model_override: Some(locked.model.clone()),
        effort_override: Some(locked.effort.clone()),
        permission_mode: Some(Some(locked.permission.clone())),
        ..no_change(&task.id)
    };
    update(change)?;
    tracing::info!(
        "[spawn-preamble] Locked Advanced overrides for task {} {}: agent={} model={} effort={} permission={}",
        short(&task.id),
        match locked.reason {
            LockReason::FirstSpawn => "on first spawn",
            LockReason::LeavingTodo => "on leaving To Do",
        },
        locked.agent,
        locked.model.as_deref().unwrap_or("null"),
        locked.effort.as_deref().unwrap_or("null"),
        locked.permission
    );
    locked.put_on(task);
    Ok(())
}

fn advanced_overrides_to_lock(task: &Task, facts: &PreambleFacts<'_>) -> Option<LockedOverrides> {
    if task.profile_id.as_deref().is_some_and(|id| !id.is_empty()) {
        return None;
    }
    let lane = facts.settings_lane;
    let is_first_ever_spawn = !facts.has_session_record && task.agent.is_none();
    let is_leaving_todo = lane
        .and_then(|lane| lane.role.as_ref())
        .is_some_and(|role| *role == SwimlaneRole::Todo);
    if !(is_first_ever_spawn || is_leaving_todo) || task.run_mode != TaskRunMode::AgentOverride {
        return None;
    }
    let project_agent = facts
        .project
        .and_then(|project| project.default_agent.as_deref());
    let agent = task
        .agent_override
        .as_deref()
        .or(lane.and_then(|lane| lane.agent_override.as_deref()))
        .or(project_agent)
        .unwrap_or(DEFAULT_AGENT);
    let fallback = facts
        .project
        .filter(|_| project_model_defaults_apply(agent, project_agent));
    let model = task
        .model_override
        .as_ref()
        .or(lane.and_then(|lane| lane.model_override.as_ref()))
        .or(fallback.and_then(|project| project.default_model.as_ref()));
    let effort = task
        .effort_override
        .as_ref()
        .or(lane.and_then(|lane| lane.effort_override.as_ref()))
        .or(fallback.and_then(|project| project.default_effort.as_ref()));
    let permission = task
        .permission_mode
        .as_ref()
        .or(lane.and_then(|lane| lane.permission_mode.as_ref()));
    Some(LockedOverrides {
        agent: agent.to_owned(),
        model: model.cloned(),
        effort: effort.cloned(),
        permission: permission.map_or_else(facts.global_permission_mode, StoredMode::clone),
        reason: if is_first_ever_spawn {
            LockReason::FirstSpawn
        } else {
            LockReason::LeavingTodo
        },
    })
}

fn resolution_of(
    task: &Task,
    destination_lane: Option<&Swimlane>,
    project: Option<&SpawnPreambleProjectDefaults>,
) -> AgentResolution {
    resolve_target_agent(&AgentResolutionInput {
        task_agent_override: task.agent_override.as_deref(),
        column_agent: destination_lane.and_then(|lane| lane.agent_override.as_deref()),
        task_agent: task.agent.as_deref(),
        project_default_agent: project.and_then(|project| project.default_agent.as_deref()),
    })
}

/// What [`run_spawn_preamble`] would leave, with nothing written.
#[must_use]
pub fn preview_spawn_preamble(
    task: &Task,
    facts: &PreambleFacts<'_>,
    destination_lane: Option<&Swimlane>,
) -> (Task, AgentResolution) {
    let mut task = task.clone();
    if let Some(locked) = advanced_overrides_to_lock(&task, facts) {
        locked.put_on(&mut task);
    }
    let resolution = resolution_of(&task, destination_lane, facts.project);
    (task, resolution)
}

/// Pins the task's settings where its first start does, then names its agent in the column it goes to.
///
/// # Errors
/// What `update` returns.
pub fn run_spawn_preamble<UpdateError>(
    task: &mut Task,
    facts: &PreambleFacts<'_>,
    destination_lane: Option<&Swimlane>,
    update: impl FnOnce(TaskUpdateInput) -> Result<(), UpdateError>,
) -> Result<AgentResolution, UpdateError> {
    lock_advanced_overrides_on_first_spawn(task, facts, update)?;
    Ok(resolution_of(task, destination_lane, facts.project))
}

/// The mode an agent starts in. A plan column always plans. Otherwise the task's own mode comes first.
#[must_use]
pub fn resolve_effective_permission_mode(
    task_mode: Option<&StoredMode>,
    lane_mode: Option<&StoredMode>,
    global_mode: &StoredMode,
) -> StoredMode {
    if lane_mode.is_some_and(|mode| *mode == PermissionMode::Plan) {
        return PermissionMode::Plan.into();
    }
    task_mode.or(lane_mode).unwrap_or(global_mode).clone()
}

/// What decides whether a resumed agent keeps the mode its session was in.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepsModeInput {
    pub is_resume: bool,
    pub same_column_resume: bool,
    /// The agent's CLI restores the mode by itself.
    pub adapter_restores: bool,
    pub column_mode: StoredMode,
    pub last_launched_mode: Option<String>,
}

/// Whether a resume says nothing about the mode, because the CLI restores what the user last set. Only in the
/// column it was paused in, and only while that column still asks for what the session was started with.
#[must_use]
pub fn keeps_session_permission_mode(input: &KeepsModeInput) -> bool {
    input.is_resume
        && input.same_column_resume
        && input.adapter_restores
        && input.column_mode != PermissionMode::BypassPermissions
        && input.last_launched_mode.as_deref() == Some(input.column_mode.as_str())
}
