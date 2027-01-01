//! What a column says about the agent that starts in it.

use kangentic_shared_domain::js;
use kangentic_shared_types::{AutoCommandMode, DEFAULT_AGENT, OrUnknown, Swimlane, Task};
use kangentic_transition_engine::resume::resume_prompt_delivery::IsSlashCommand;
use kangentic_transition_engine::sessions::session_isolation::{
    resolve_force_fresh, resolve_isolated_swimlane_id,
};
use kangentic_transition_engine::spawn::spawn_preamble::{
    SpawnPreambleProjectDefaults, project_model_defaults_apply,
};

/// `laneMaySpawn`: To Do and Done never run an agent.
pub(super) fn may_spawn(lane: &Swimlane) -> bool {
    !matches!(&lane.role, Some(OrUnknown::Known(role)) if role.never_auto_spawns())
}

/// `laneStartsAgent`: the column starts agents by itself, or the user asked for one.
pub(super) fn starts_agent(lane: &Swimlane, explicit_start: bool) -> bool {
    (lane.auto_spawn || explicit_start) && may_spawn(lane)
}

/// What an agent is started with: the task's own choice, then the column's, then the project's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSpawn {
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The column whose own conversation this is.
    pub isolated_swimlane_id: Option<String>,
    pub force_fresh: bool,
}

/// `resolveSpawnOverrides`
#[must_use]
pub fn resolve_spawn_overrides(
    task: &Task,
    lane: Option<&Swimlane>,
    project: Option<&SpawnPreambleProjectDefaults>,
) -> ResolvedSpawn {
    let project_agent = project.and_then(|project| project.default_agent.as_deref());
    let agent = task
        .agent_override
        .as_deref()
        .or(lane.and_then(|lane| lane.agent_override.as_deref()))
        .or(project_agent)
        .unwrap_or(DEFAULT_AGENT);
    let project = project.filter(|_| project_model_defaults_apply(agent, project_agent));
    let model = task
        .model_override
        .as_ref()
        .or(lane.and_then(|lane| lane.model_override.as_ref()))
        .or(project.and_then(|project| project.default_model.as_ref()));
    let effort = task
        .effort_override
        .as_ref()
        .or(lane.and_then(|lane| lane.effort_override.as_ref()))
        .or(project.and_then(|project| project.default_effort.as_ref()));
    ResolvedSpawn {
        agent: agent.to_owned(),
        model: model.cloned(),
        effort: effort.cloned(),
        isolated_swimlane_id: resolve_isolated_swimlane_id(lane).map(str::to_owned),
        force_fresh: resolve_force_fresh(lane),
    }
}

/// `setupStillRunningNote`: what an agent is told that starts before its worktree's setup script has ended.
#[must_use]
pub fn setup_still_running_note(init_script: &str) -> String {
    format!(
        "The worktree's setup script is still running in the background: `{init_script}`. Do not run it \
         yourself. Commands that need what it installs or builds may fail until it finishes, and you will be told \
         if it fails."
    )
}

/// `canFollowTemplate`: the message can stand under the column's first message, in one prompt.
pub(super) fn can_follow_template(
    message: Option<&str>,
    mode: Option<&OrUnknown<AutoCommandMode>>,
    template: Option<&str>,
    is_slash_command: &IsSlashCommand,
) -> bool {
    let is_immediate = matches!(mode, Some(OrUnknown::Known(AutoCommandMode::Immediate)));
    message.is_some_and(|message| {
        !js::trim(message).is_empty() && is_immediate && !is_slash_command(message)
    }) && !template.is_some_and(is_slash_command)
}
