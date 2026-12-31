//! What the agents' tools ask about the agents of tasks. The parts that need no session are the same in every core.
//!
//! A tool changes the board for real here. What it would say to a running agent waits for the task's next one, and what
//! would start an agent gives the task its worktree and its branch, where no agent can run. Where agents start, the
//! sessions come from `live.rs`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_commands::CommandError;
use kangentic_agent_commands::app::{
    DesignGuide, GuideEdit, MovedSettings, RunGroupOf, TaskReportOptions, TaskRunningWork,
};
use kangentic_agent_core::project_context::{
    AgentMessages, AgentMove, AgentSlotSessions, Approvals, ContextError, RunningAgents,
    TaskServices, TaskWork,
};
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_artifacts::artifacts::design_guide_source::DesignGuideSource;
use kangentic_artifacts::artifacts::design_guide_store::DesignGuideStore;
use kangentic_artifacts::error::Result as StoreResult;
use kangentic_artifacts::notes_relay::RelayDesigner;
use kangentic_automations::held_messages::{HeldMessages, HoldOutcome, HoldTaskMessage};
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_config::config::Values;
use kangentic_config::databases::Databases;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{DevPortListeners, DevPortRepository};
use kangentic_git_core::Git;
use kangentic_ipc_handlers::board::{BoardMessages, typed_profiles};
use kangentic_ipc_handlers::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_ipc_handlers::task_runtime_override::{SettingsFieldsChanged, TaskSettings};
use kangentic_ipc_helpers::app::{Failure, TaskLocks as _};
use kangentic_ipc_helpers::column_run_groups::RunGroups;
use kangentic_ipc_helpers::project_repos::ProjectContext;
use kangentic_ipc_helpers::spawn_failure::SpawnFailureStep;
use kangentic_ipc_helpers::task_git::SharedTask;
use kangentic_ipc_helpers::task_profile::load_task_profile;
use kangentic_ipc_helpers::task_report::{TaskReportReadOptions, TaskReports};
use kangentic_ipc_helpers::task_running_work::read_task_running_work;
use kangentic_ipc_session_handlers::task_parts::{AppTaskStarts, TaskStarts};
use kangentic_ipc_task_handlers::git_diff::GitDiffMessages;
use kangentic_ipc_task_handlers::task_move::{MoveOptions, MoveRequest, TaskMover};
use kangentic_pty_host::dev_ports::DevPortLedger;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    AutomationRunAgainResult, DesignGuideChange, DevPortLease, GitTaskChangesInput,
    GitTaskChangesResult, LaunchStartPath, OrUnknown, Swimlane, SwimlaneRole, Task, TaskReport,
    TaskSetRuntimeOverrideResult,
};
use kangentic_transition_engine::column_strategy::apply_profile_to_lane;

use super::no_agents::{NO_SESSION, NoAgents};
use crate::artifacts::no_design_agent::NoDesignAgent;
use crate::outside::Log;

impl AgentSlotSessions for NoAgents {
    fn slots_in_use(&self) -> usize {
        0
    }

    fn queued(&self) -> usize {
        0
    }

    fn work_turn_started_at(&self, _session_id: &str) -> Option<i64> {
        None
    }

    fn drain_queue(&self) {}
}

/// The owner's yes is read from a session, and there is none to read.
impl Approvals for NoAgents {
    fn resolve<'a>(
        &'a self,
        _caller_session_id: &'a str,
        _tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, OwnerApproval> {
        Box::pin(async { OwnerApproval::Refused })
    }
}

impl RelayDesigner for NoDesignAgent {
    fn refusal(&self, _project_id: &str, _task_id: &str) -> StoreResult<Option<String>> {
        Ok(Some(NO_SESSION.to_owned()))
    }

    fn is_up(&self, _task_id: &str) -> bool {
        false
    }

    fn session(
        &self,
        _project_id: &str,
        _task_id: &str,
    ) -> BoxFuture<'static, StoreResult<Option<String>>> {
        Box::pin(async { Ok(None) })
    }
}

/// What agents are told waits for them.
pub struct WaitingMessages(pub Rc<HeldMessages>);

impl AgentMessages for WaitingMessages {
    fn agent_state(
        &self,
        project_id: &str,
        task: &Task,
        role: Option<SwimlaneRole>,
    ) -> Result<TaskAgentState, ContextError> {
        let state = self.0.agent_state(project_id, task, Some(role));
        state.map_err(ContextError::App)
    }

    fn note_edit(
        &self,
        project_id: &str,
        task: &Task,
        note: &str,
    ) -> Result<TaskAgentState, ContextError> {
        let told = self.0.deliver_edit_note(project_id, task, note);
        told.map_err(ContextError::App)
    }

    fn deliver_after_move(
        &self,
        project_id: &str,
        task_id: &str,
        _column_name: &str,
        message: &str,
    ) {
        let message = HoldTaskMessage {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            message: message.to_owned(),
            ..HoldTaskMessage::default()
        };
        match self.0.hold(&message, None) {
            Ok(HoldOutcome::Held { .. }) => {}
            Ok(HoldOutcome::Refused { error }) => {
                tracing::error!("[tools] a message was not kept: {error}")
            }
            Err(error) => tracing::error!("[tools] a message was not kept: {error}"),
        }
    }

    /// With no session the call comes from a program of the owner's own. The turns of a session are not known here, so
    /// what one asks for never counts as the owner's.
    fn is_owners_call(&self, session_id: Option<String>) -> LocalBoxFuture<'static, bool> {
        let is_owners = session_id.is_none_or(|id| id.is_empty());
        Box::pin(std::future::ready(is_owners))
    }
}

/// The settings of agents that run. The parts are the real ones and find no agent.
pub struct ChangedSettings {
    pub board: Rc<BoardMessages>,
    pub settings: Rc<TaskSettings>,
}

fn logged(what: &str, done: Result<(), Failure>) {
    if let Err(error) = done {
        tracing::error!("[tools] {what}: {error}");
    }
}

impl RunningAgents for ChangedSettings {
    fn profiles_changed(&self, previous: &[Values], profiles: &[Values], project_id: &str) {
        let (previous, next) = (typed_profiles(previous), typed_profiles(profiles));
        let propagation = &self.board.propagation;
        let spread = propagation.propagate_profiles(&previous, &next, Some(project_id));
        logged("the profiles did not reach the agents", spread);
    }

    fn column_changed(&self, project_id: &str, before: &Swimlane, after: &Swimlane) {
        let (propagation, project) = (&self.board.propagation, Some(project_id));
        let changes = propagation.column_changes(project, Some(before), after);
        let spread = changes
            .and_then(|changes| propagation.propagate("MCP_UPDATE_COLUMN", &changes, project));
        logged("the column did not reach the agents", spread);
    }

    fn apply_task_settings<'a>(
        &'a self,
        project_id: &'a str,
        project_path: &'a str,
        task_id: &'a str,
        moved: MovedSettings,
    ) -> LocalBoxFuture<'a, Result<TaskSetRuntimeOverrideResult, ContextError>> {
        Box::pin(async move {
            let changed = SettingsFieldsChanged {
                model: moved.model,
                effort: moved.effort,
            };
            let applied =
                self.settings
                    .apply_to_live_session(project_id, project_path, task_id, changed);
            applied.await.map_err(ContextError::App)
        })
    }
}

/// The moves that an agent asks for, with the one mover of the app.
pub struct MovesOfAgents {
    pub moves: Rc<TaskMover>,
    pub diffs: Rc<GitDiffMessages>,
}

impl TaskWork for MovesOfAgents {
    fn move_task(&self, asked: AgentMove) -> LocalBoxFuture<'static, Result<(), ContextError>> {
        let owner_requested = asked.owner_requested;
        let moving = self.moves.move_task(MoveRequest {
            input: asked.input,
            origin: WorkflowMoveOrigin::Agent,
            project_id: Some(asked.project_id),
            project_path: Some(Some(asked.project_path)),
            options: MoveOptions {
                mover_is_task_agent: asked.mover_is_task_agent,
                mover_session_id: asked.mover_session_id,
                carries_message: asked.carries_message,
                owner_requested: Some(Box::pin(async move { Ok(owner_requested.await) })),
                ..MoveOptions::default()
            },
        });
        Box::pin(async move { moving.await.map_err(ContextError::App) })
    }

    fn changes<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<GitTaskChangesResult, ContextError>> {
        Box::pin(async move {
            let input = GitTaskChangesInput {
                project_id: project_id.to_owned(),
                task_id: task_id.to_owned(),
            };
            let changes = self.diffs.read_task_changes(&input, false).await;
            changes.map_err(ContextError::App)
        })
    }
}

/// What the app does for its tasks, without their agents.
#[derive(Clone)]
pub struct AgentlessServices {
    pub starts: Rc<AppTaskStarts>,
    pub locks: TaskLifecycleLocks,
    pub reports: TaskReports,
    pub git: Git,
}

impl AgentlessServices {
    /// `readAutoSpawnGates`: the task, when it still waits in this column for an agent, and its project's folder.
    async fn waiting_task(
        &self,
        project_id: &str,
        task_id: &str,
        column_id: &str,
    ) -> Result<Option<(Task, String)>, Failure> {
        let _lock = self.locks.lock(task_id).await;
        let git = &self.starts.git;
        let project = git.repos.projects.get(project_id)?;
        let Some(project_path) = project
            .map(|project| project.path)
            .filter(|path| !path.is_empty())
        else {
            return Ok(None);
        };
        let (lane, task) = {
            let repos = git.repos.of(Some(project_id))?;
            let lane = repos.swimlanes().get_by_id(column_id)?;
            (lane, repos.tasks().get_by_id(task_id)?)
        };
        let Some(task) = task.filter(|task| task.swimlane_id == column_id) else {
            return Ok(None);
        };
        let profile = load_task_profile(
            &*git.profiles,
            task_id,
            task.profile_id.as_deref(),
            Some(&project_path),
        );
        let lane = apply_profile_to_lane(lane.as_ref(), profile.as_ref(), None);
        let starts_agents = lane.is_some_and(|lane| {
            let never =
                matches!(&lane.role, Some(OrUnknown::Known(role)) if role.never_auto_spawns());
            lane.auto_spawn && !never
        });
        Ok(starts_agents.then_some((task, project_path)))
    }

    /// `autoSpawnForTask` up to the agent.
    async fn prepare(
        &self,
        project_id: &str,
        task_id: &str,
        column_id: &str,
    ) -> Result<(), Failure> {
        let Some((task, project_path)) = self.waiting_task(project_id, task_id, column_id).await?
        else {
            return Ok(());
        };
        let git = &self.starts.git;
        let project = ProjectContext {
            project_id: Some(project_id.to_owned()),
            project_path: Some(project_path),
        };
        let progress = git.progress.callback(task_id);
        let task: SharedTask = Rc::new(RefCell::new(task));
        let mut step = SpawnFailureStep::Worktree;
        let mut done = self
            .starts
            .ensure_worktree(&project, &task, Some(progress.clone()))
            .await;
        if done.is_ok() {
            step = SpawnFailureStep::Checkout;
            let current = task.borrow().clone();
            done = self
                .starts
                .ensure_branch(&project, &current, Some(progress))
                .await;
        }
        git.progress.clear(task_id);
        if let Err(error) = done {
            let task = task.borrow().clone();
            git.notices.spawn_blocked(
                &task,
                step,
                &*error,
                Some(project_id),
                LaunchStartPath::Board,
            );
        }
        Ok(())
    }
}

impl TaskServices for AgentlessServices {
    fn start_agent(
        &self,
        project_id: &str,
        task: &Task,
        column_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), ContextError>> {
        let services = self.clone();
        let (project_id, task_id, column_id) =
            (project_id.to_owned(), task.id.clone(), column_id.to_owned());
        Box::pin(async move {
            let prepared = services.prepare(&project_id, &task_id, &column_id).await;
            prepared.map_err(ContextError::App)
        })
    }

    fn run_automation<'a>(
        &'a self,
        _project_id: &'a str,
        _task_id: &'a str,
        _automation_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<AutomationRunAgainResult, ContextError>> {
        Box::pin(async { Err(ContextError::App(NO_SESSION.into())) })
    }

    fn run_groups(&self, project_id: &str) -> RunGroupOf {
        let groups = RunGroups::read(&NoAgents, &self.starts.git.progress, project_id);
        Box::new(move |task_id| groups.of(task_id))
    }

    fn report<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        options: TaskReportOptions,
    ) -> LocalBoxFuture<'a, Result<TaskReport, ContextError>> {
        Box::pin(async move {
            let usual = TaskReportReadOptions::default();
            let options = TaskReportReadOptions {
                commit_limit: options.commit_limit.map_or(usual.commit_limit, |limit| {
                    u32::try_from(limit).unwrap_or(u32::MAX).into()
                }),
                include_ledger: !options.without_ledger,
                include_index: !options.without_index,
            };
            let report = self.reports.read(project_id, task_id, options).await;
            report.map_err(ContextError::App)
        })
    }

    fn running_work<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, TaskRunningWork> {
        Box::pin(read_task_running_work(
            &self.git,
            task,
            |task| self.starts.git.effective_base_branch(task, project_path),
            |_| false,
        ))
    }
}

/// The design guide. Nobody asks from a Command Terminal here, so nobody may change it.
pub struct GuideForTools(pub Arc<DesignGuideStore>);

impl DesignGuide for GuideForTools {
    fn changes(&self) -> Vec<DesignGuideChange> {
        self.0.stored()
    }

    fn save(&self, summary: &str, edit: GuideEdit<'_>) -> Result<bool, CommandError> {
        edit(&self.0.stored())?;
        // As in `SavedDesignGuide`: a save of the settings meanwhile can leave no place for this one.
        self.0.save_agent_change(summary, |current| edit(&current))
    }

    fn source_of<'a>(&'a self, _session_id: &'a str) -> LocalBoxFuture<'a, DesignGuideSource> {
        Box::pin(async { DesignGuideSource::NotTerminal })
    }
}

/// The ports that tasks hold, in the app's own database.
pub struct PortsOfTasks {
    pub databases: Arc<Databases>,
    pub listeners: Arc<DevPortListeners>,
}

impl PortsOfTasks {
    fn ask<T>(&self, work: impl FnOnce(&dyn DevPortLedger) -> T) -> T {
        let global = self.databases.global_when_needed();
        work(&DevPortRepository::new(
            &global,
            &SystemStamps,
            &self.listeners,
            &Log,
        ))
    }
}

impl DevPortLedger for PortsOfTasks {
    fn list_for_task(&self, task_id: &str) -> Vec<DevPortLease> {
        self.ask(|ports| ports.list_for_task(task_id))
    }

    fn get_by_port(&self, port: u16) -> Option<DevPortLease> {
        self.ask(|ports| ports.get_by_port(port))
    }

    fn claim(&self, port: u16, project_id: &str, task_id: &str) -> bool {
        self.ask(|ports| ports.claim(port, project_id, task_id))
    }

    fn release_by_task_id(&self, task_id: &str) {
        self.ask(|ports| ports.release_by_task_id(task_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifacts::design_app::gone::gone;

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn what_does_not_reach_an_agent_is_in_the_log() {
        let gone = gone().await;
        let waiting = WaitingMessages(Rc::clone(&gone.shared.messaging.held));
        let lines = crate::log::tests::logged(|| {
            waiting.deliver_after_move(&gone.project.id, "t", "Done", "Hi");
            logged("the column stays", Err("no room".into()));
        });
        for words in ["was not kept: No task found", "the column stays: no room"] {
            assert!(lines.contains(words), "{lines}");
        }
    }
}
