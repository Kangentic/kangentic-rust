//! The Branch row of a task's form: `useBranchConfig.tsx`.

use std::ops::Deref;

use kangentic_shared_types::{AgentProjectExecutionMode, DEFAULT_AGENT, Number, OrUnknown, Task};
use kangentic_ui_hooks::git::use_branch_settings::{
    BranchChoice, BranchSettingsOptions, BranchSettingsState, use_branch_settings,
};

use crate::task_detail_host::{TaskDetailHost, use_task_detail_host};
use crate::use_task_actions::has_worktree;

/// The row as it is drawn, with what the task itself says.
pub struct BranchConfigState {
    row: BranchSettingsState,
    of_task: BranchChoice,
    /// Whether the task can still get a worktree after it left To Do.
    pub offers_worktree_past_todo: bool,
}

/// Each drawing of the window has a row of its own.
impl PartialEq for BranchConfigState {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Deref for BranchConfigState {
    type Target = BranchSettingsState;

    fn deref(&self) -> &BranchSettingsState {
        &self.row
    }
}

impl BranchConfigState {
    /// Forgets what the person set.
    pub fn reset_to_task(&self) {
        self.settings.reset(self.of_task.clone());
    }
}

/// Whether the task's agent runs on a server.
fn runs_on_server(task: &Task, host: &TaskDetailHost) -> bool {
    let lane = host
        .swimlanes
        .iter()
        .find(|lane| lane.id == task.swimlane_id);
    let agent = task
        .agent_override
        .as_deref()
        .or_else(|| lane?.agent_override.as_deref())
        .or(host.default_agent.as_deref())
        .unwrap_or(DEFAULT_AGENT);
    let execution = host.config.agent_execution.get(agent);
    execution.is_some_and(|execution| {
        execution.mode == OrUnknown::Known(AgentProjectExecutionMode::Remote)
    })
}

/// What the row is asked with.
pub struct BranchConfig {
    pub of_task: BranchChoice,
    pub options: BranchSettingsOptions,
    pub offers_worktree_past_todo: bool,
}

/// `title` is the one in the form.
#[must_use]
pub fn branch_config(
    task: &Task,
    title: &str,
    is_in_todo: bool,
    is_editing: bool,
    host: &TaskDetailHost,
) -> BranchConfig {
    let offers_worktree_past_todo = host.config.worktrees_enabled && !has_worktree(task);
    BranchConfig {
        of_task: BranchChoice {
            base_branch: task.base_branch.clone().unwrap_or_default(),
            custom_branch_name: task.branch_name.clone().unwrap_or_default(),
            use_worktree: task.use_worktree.map(|uses| uses != Number::ZERO),
        },
        options: BranchSettingsOptions {
            title: title.to_owned(),
            worktrees_enabled: host.config.worktrees_enabled,
            default_base_branch: host.config.default_base_branch.clone(),
            active: is_in_todo,
            probes_folder: Some(is_in_todo || (is_editing && offers_worktree_past_todo)),
            project_path: Some(host.project_path.clone()).filter(|path| !path.is_empty()),
            remote_agent: runs_on_server(task, host),
            project_id: Some(host.project_id.clone()),
        },
        offers_worktree_past_todo,
    }
}

/// [`branch_config`] of the window's host, and the row itself.
#[must_use]
pub fn use_branch_config(
    task: &Task,
    title: &str,
    is_in_todo: bool,
    is_editing: bool,
) -> BranchConfigState {
    let config = branch_config(task, title, is_in_todo, is_editing, &use_task_detail_host());
    BranchConfigState {
        row: use_branch_settings(config.of_task.clone(), &config.options),
        of_task: config.of_task,
        offers_worktree_past_todo: config.offers_worktree_past_todo,
    }
}
