//! The second and third part of a move: the task's worktree, and then its agent. When that fails, the task goes back
//! to where it came from.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_git_core::worktree::task_worktree_folder::{
    candidate_worktree_paths_for, legacy_auto_branch_name_for,
};
use kangentic_git_core::worktree::worktree_errors::is_project_folder_missing;
use kangentic_git_worktrees::git::git_queue::GitWaitProgress;
use kangentic_git_worktrees::git::remote_worktree::is_worktree_not_ours;
use kangentic_ipc_task_lifecycle::worktrees::task_git::SharedTask;
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::EarlyStart;
use kangentic_ipc_task_lifecycle::worktrees::worktree_setup_error::WorktreeSetupError;
use kangentic_shared_types::{
    Number, Swimlane, Task, TaskMoveInput, TaskMoveProvenance, TaskMoveRecordOrigin,
    TaskUpdateInput, WorkflowState,
};
use kangentic_transition_engine::spawn::spawn_progress::{RunningJob, SpawnPhase};
use kangentic_workflows::restore_route_after_rollback;

use super::outside::{EarlyLaunch, MoveStart, StartTold};
use super::{Move, filled, short};
use crate::app::Failure;
use crate::sessions::launches::{TaskProject, is_abort, thrown};

/// `MoveSpawnPlan`
pub(super) struct StartPlan {
    pub(super) project: TaskProject,
    pub(super) task: Task,
    pub(super) from_swimlane_id: String,
    pub(super) from_position: Number,
    pub(super) from_lane: Option<Swimlane>,
    pub(super) to_lane: Swimlane,
    pub(super) skip_prompt_template: bool,
    pub(super) suppress_auto_command: bool,
    pub(super) continuation_prompt: Option<String>,
    pub(super) lifts_idle_pause: bool,
}

async fn discard(early_agent: EarlyStart) {
    if let Some(agent) = early_agent {
        agent.discard().await;
    }
}

impl Move {
    /// Starts the agent the board has planned.
    pub(super) async fn start(&self, plan: StartPlan) -> Result<(), Failure> {
        let task_id = plan.task.id.clone();
        if self.is_shutting_down() {
            self.parts.progress.clear(&task_id);
            return Ok(());
        }
        let task: SharedTask = Rc::new(RefCell::new(plan.task.clone()));
        let mut early_agent = None;
        let Err(error) = self.make_and_start(&plan, &task, &mut early_agent).await else {
            discard(early_agent).await;
            return Ok(());
        };
        self.parts.progress.clear(&task_id);
        discard(early_agent).await;
        if self.is_shutting_down() {
            return Ok(());
        }
        let is_aborted = is_abort(&*error);
        self.roll_back(&plan, is_aborted).await;
        self.parts.sessions.drain_queue();
        if is_aborted {
            tracing::info!(
                "[TASK_MOVE] Aborted stale move for task {}",
                short(&task_id)
            );
            return Ok(());
        }
        self.parts.starts.report_failure(&task.borrow(), &*error);
        Err(error)
    }

    fn told(&self, task_id: &str) -> StartTold {
        let (progress, waiting) = (self.parts.progress.clone(), task_id.to_owned());
        StartTold {
            signal: self.controller.signal().clone(),
            on_progress: self.parts.progress.callback(task_id),
            on_wait_progress: Rc::new(move |waited: GitWaitProgress| {
                let label = filled(waited.running_label.as_deref());
                let running = label.map(|label| RunningJob {
                    label,
                    elapsed: Duration::from_millis(
                        u64::try_from(waited.running_elapsed_ms).unwrap_or(0),
                    ),
                });
                progress.emit_waiting(&waiting, waited.jobs_ahead, running);
            }),
        }
    }

    async fn make_and_start(
        &self,
        plan: &StartPlan,
        task: &SharedTask,
        early_agent: &mut EarlyStart,
    ) -> Result<(), Failure> {
        let starts = &self.parts.starts;
        let told = self.told(&plan.task.id);
        let had_worktree = filled(plan.task.worktree_path.as_deref());
        let had_folder = had_worktree.is_some_and(|path| self.parts.worktrees.exists(path));
        let launch = EarlyLaunch {
            project: plan.project.clone(),
            task_id: plan.task.id.clone(),
            to_lane: plan.to_lane.clone(),
            settings_source_lane: plan.from_lane.clone(),
            signal: self.controller.signal().clone(),
        };
        let made = async {
            let init_script = starts.init_script_mode(launch)?;
            let making =
                starts.ensure_worktree(&plan.project, task, init_script.clone(), told.clone());
            *early_agent = making.await?;
            let new_worktree = if had_worktree.is_some() {
                None
            } else {
                task.borrow().worktree_path.clone()
            };
            let project_path = plan.project.path.as_deref();
            Ok(starts.setup_still_running(
                project_path,
                init_script.as_ref(),
                new_worktree.as_deref(),
            ))
        }
        .await;
        let setup_still_running = match made {
            Ok(setup_still_running) => setup_still_running,
            Err(error) => {
                return Err(self
                    .after_failed_worktree(plan, task, had_folder, error)
                    .await);
            }
        };
        starts.ensure_branch(&plan.project, task, told).await?;
        let _lock = self.parts.tasks.lock(self.task_id()).await;
        let started = self
            .start_agent(plan, early_agent.clone(), setup_still_running)
            .await;
        self.parts.progress.clear(&plan.task.id);
        started
    }

    /// Takes away what a worktree that was not finished left, and answers what the move fails with.
    async fn after_failed_worktree(
        &self,
        plan: &StartPlan,
        task: &SharedTask,
        had_folder: bool,
        error: Failure,
    ) -> Failure {
        if is_abort(&*error) {
            return error;
        }
        let cause = thrown(&*error);
        let is_cleaned =
            !had_folder && !is_project_folder_missing(cause) && !is_worktree_not_ours(cause);
        if let Some(project_path) = filled(plan.project.path.as_deref()).filter(|_| is_cleaned) {
            let task = task.borrow().clone();
            let had_branch = filled(plan.task.branch_name.as_deref()).is_some();
            if let Err(error) = self.clean_stale(project_path, &task, had_branch).await {
                tracing::warn!(
                    "[TASK_MOVE] Stale resource cleanup failed (will retry on next attempt): {error}"
                );
            }
        }
        WorktreeSetupError::new(error).into()
    }

    async fn clean_stale(
        &self,
        project_path: &str,
        task: &Task,
        had_branch: bool,
    ) -> Result<(), Failure> {
        let worktrees = &self.parts.worktrees;
        let short_id = short(&task.id);
        let candidates = candidate_worktree_paths_for(task, project_path, self.parts.platform);
        let branch = filled(task.branch_name.as_deref());
        let branch = branch.map_or_else(|| legacy_auto_branch_name_for(task), str::to_owned);
        let label = format!("stale-cleanup:{short_id}");
        let _lock = worktrees.lock(project_path, label).await?;
        let in_flight = candidates
            .iter()
            .find(|path| worktrees.is_creation_in_flight(path));
        if let Some(path) = in_flight {
            tracing::info!(
                "[TASK_MOVE] Skipped stale cleanup for task {short_id}: a newer creation holds {path}"
            );
            return Ok(());
        }
        for path in &candidates {
            if !worktrees.exists(path) || worktrees.is_marked_for_another_task(path, &task.id).await
            {
                continue;
            }
            if let Err(error) = worktrees
                .remove(project_path, path, &task.id, &branch)
                .await
            {
                tracing::warn!("[TASK_MOVE] Skipped stale worktree candidate {path}: {error}");
                continue;
            }
            if worktrees.exists(path) {
                tracing::warn!(
                    "[TASK_MOVE] Could not remove stale worktree directory (file handles may still be held): {path}"
                );
            } else {
                tracing::info!("[TASK_MOVE] Cleaned stale worktree directory: {path}");
            }
        }
        worktrees.prune(project_path).await?;
        if had_branch {
            tracing::info!("[TASK_MOVE] Kept the branch task {short_id} already had");
        } else if !worktrees
            .remove_branch_if_nothing_lost(project_path, &branch)
            .await?
        {
            tracing::info!(
                "[TASK_MOVE] Kept a branch of task {short_id}: it is gone already, or holds commits no other branch \
                 has"
            );
        }
        Ok(())
    }

    /// Whether something changed while the worktree was made, so that the agent is not started after all.
    fn is_overtaken(&self, plan: &StartPlan, current: &Task) -> bool {
        let short_id = short(&current.id);
        if current.swimlane_id != self.asked.input.target_swimlane_id {
            tracing::info!(
                "[TASK_MOVE] Task {short_id} moved to a different column during Phase 2 - skipping spawn"
            );
            return true;
        }
        if let Some(session_id) = filled(current.session_id.as_deref()) {
            tracing::warn!(
                "[TASK_MOVE] Task {short_id} already has session {}, started by another path while this move made its \
                 worktree - skipping spawn",
                short(session_id)
            );
            return true;
        }
        let state = || self.parts.workflows.state_of(current, &plan.project.id);
        if self.ran_under_running_workflow.get()
            && state().is_some_and(|state| state == WorkflowState::Paused)
        {
            tracing::info!(
                "[TASK_MOVE] Task {short_id}: its workflow was paused during Phase 2 - skipping spawn"
            );
            return true;
        }
        false
    }

    async fn start_agent(
        &self,
        plan: &StartPlan,
        early_agent: EarlyStart,
        setup_still_running: Option<String>,
    ) -> Result<(), Failure> {
        if self.is_shutting_down() {
            return Ok(());
        }
        if self.is_aborted() {
            return Err(AbortError.into());
        }
        let short_id = short(&plan.task.id);
        let current = self
            .parts
            .repos
            .of(Some(&plan.project.id))?
            .tasks()
            .get_by_id(&plan.task.id)?;
        let Some(current) = current else {
            tracing::info!(
                "[TASK_MOVE] Task {short_id} was deleted during Phase 2 - skipping spawn"
            );
            return Ok(());
        };
        if self.is_overtaken(plan, &current) {
            return Ok(());
        }
        self.parts
            .progress
            .emit(&plan.task.id, SpawnPhase::StartingAgent);
        let start = MoveStart {
            project: plan.project.clone(),
            task: current,
            from_swimlane_id: plan.from_swimlane_id.clone(),
            to_lane: plan.to_lane.clone(),
            settings_source_lane: plan.from_lane.clone(),
            skip_prompt_template: plan.skip_prompt_template,
            continuation_prompt: plan.continuation_prompt.clone(),
            suppress_auto_command: plan.suppress_auto_command,
            move_carries_message: self.asked.carries_message,
            early_agent,
            setup_still_running,
            lifts_idle_pause: plan.lifts_idle_pause,
            signal: self.controller.signal().clone(),
        };
        self.parts.starts.start(start).await
    }

    /// Ends what was started, and puts the task back unless a newer move has it.
    async fn roll_back(&self, plan: &StartPlan, is_aborted: bool) {
        let _lock = self.parts.tasks.lock(self.task_id()).await;
        if let Err(error) = self.try_roll_back(plan, is_aborted) {
            tracing::error!("[TASK_MOVE] Rollback after move failure failed: {error}");
            self.parts.report("rollback", &*error);
        }
    }

    fn try_roll_back(&self, plan: &StartPlan, is_aborted: bool) -> Result<(), Failure> {
        let task_id = &plan.task.id;
        self.parts.sessions.remove_by_task(task_id)?;
        let repos = self.parts.repos.of(Some(&plan.project.id))?;
        let tasks = repos.tasks();
        let Some(current) = tasks.get_by_id(task_id)? else {
            return Ok(());
        };
        if filled(current.session_id.as_deref()).is_some() {
            tasks.update(TaskUpdateInput {
                session_id: Some(None),
                ..TaskUpdateInput::no_change(task_id)
            })?;
        }
        if !is_aborted && current.swimlane_id == self.asked.input.target_swimlane_id {
            let back = TaskMoveInput {
                task_id: self.task_id().to_owned(),
                target_swimlane_id: plan.from_swimlane_id.clone(),
                target_position: Some(plan.from_position),
            };
            let provenance = TaskMoveProvenance {
                origin: TaskMoveRecordOrigin::Rollback.into(),
                reason: Some(Some("The move into the column failed.".to_owned())),
                owner_requested: None,
            };
            tasks.move_to(&back, &provenance)?;
            let columns = repos.swimlanes().list_all()?;
            // Kept from 0.77.0: a move that also cleared the model of another agent holds the row from after the move, so
            // its route stays on the board it came back from.
            let left = &self.asked.input.target_swimlane_id;
            restore_route_after_rollback(&tasks, &plan.task, &columns, left)?;
        }
        Ok(())
    }
}
