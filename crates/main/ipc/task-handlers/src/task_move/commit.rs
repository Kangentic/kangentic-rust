//! The first part of a move: the task's new place on the board, and what that does to its agent.

use std::borrow::Cow;

use crate::task_move::move_ends_agent::{MoveEndsAgent, move_ends_agent};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::is_liftable_idle_pause;
use kangentic_ipc_task_lifecycle::agents::live_session_fate::{LiveMove, LiveSessionFate};
use kangentic_shared_content::board::task_move_origin::is_move_by_a_person;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    BoardProfile, Project, Swimlane, SwimlaneRole, Task, TaskMoveProvenance, TaskMoveRecordOrigin,
    TaskUpdateInput, WorkflowState,
};
use kangentic_transition_engine::resume::held_pause::is_held_pause;
use kangentic_transition_engine::spawn::column_strategy::{
    apply_profile_to_lane, is_move_between_agent_columns,
};
use kangentic_workflows::remap_route_to_board;

use super::columns::EnterGroup;
use super::start::StartPlan;
use super::{Move, Planned, filled, short};
use crate::app::{Failure, KeptRepos};
use crate::sessions::launches::TaskProject;

/// A move into another column that is on the board.
pub(super) struct Moved {
    pub(super) project: TaskProject,
    /// The task as it was before the move.
    pub(super) task: Task,
    pub(super) from_lane: Option<Swimlane>,
    /// With the task's profile on it.
    pub(super) to_lane: Swimlane,
    /// The session that moved its own task.
    pub(super) own_session: Option<String>,
    /// `resolveDefaultBaseBranch`
    pub(super) base_branch: String,
    /// The owner asked the agent for this move.
    pub(super) is_asked_by_owner: bool,
}

/// The session that ran when the task was moved.
pub(super) struct Live {
    pub(super) session_id: String,
    pub(super) fate: LiveSessionFate,
    pub(super) project: Option<Project>,
}

pub(super) fn has_role(lane: Option<&Swimlane>, role: SwimlaneRole) -> bool {
    lane.and_then(|lane| lane.role.as_ref())
        .is_some_and(|has| *has == role)
}

/// Whether the task was in a Done before, and has the day it finished. The Done of another board keeps that day, and
/// does not count the task again.
fn was_already_finished(task: &Task, from_lane: Option<&Swimlane>) -> bool {
    has_role(from_lane, SwimlaneRole::Done) && filled(task.archived_at.as_deref()).is_some()
}

impl Moved {
    pub(super) fn session_id(&self) -> Option<&str> {
        filled(self.task.session_id.as_deref())
    }

    /// The rows of the new column, to run after this part.
    pub(super) fn enter(&self) -> EnterGroup {
        EnterGroup {
            project: self.project.clone(),
            task: self.task.clone(),
            from_lane: self.from_lane.clone(),
            to_lane: self.to_lane.clone(),
            delivered: None,
            is_agent_paused: false,
        }
    }

    pub(super) fn settled(&self) -> Planned {
        Planned::Settled(Some(Box::new(self.enter())))
    }

    /// `suppressAutoCommand`: a task that comes back from Done is not sent the column's message.
    pub(super) fn is_from_done(&self) -> bool {
        has_role(self.from_lane.as_ref(), SwimlaneRole::Done)
    }

    pub(super) fn start(&self, task: Task, continuation_prompt: Option<String>) -> StartPlan {
        StartPlan {
            project: self.project.clone(),
            from_swimlane_id: self.task.swimlane_id.clone(),
            from_position: self.task.position,
            from_lane: self.from_lane.clone(),
            to_lane: self.to_lane.clone(),
            skip_prompt_template: !has_role(self.from_lane.as_ref(), SwimlaneRole::Todo),
            suppress_auto_command: self.is_from_done(),
            continuation_prompt,
            lifts_idle_pause: false,
            task,
        }
    }
}

impl Move {
    /// What the original does under its first `withTaskLock`.
    pub(super) async fn commit(&self, is_asked_by_owner: bool) -> Result<Planned, Failure> {
        let Some(moved) = self.write_move(is_asked_by_owner)? else {
            return Ok(Planned::Settled(None));
        };
        let task = &moved.task;
        self.parts.turn_ends.supersede_deliveries(&task.id);
        let ending = move_ends_agent(Some(&moved.to_lane), moved.from_lane.as_ref());
        let live = match moved.session_id().filter(|_| ending.is_none()) {
            Some(session_id) => Some(self.live(&moved, session_id)?),
            None => None,
        };
        let carried = self.run_exit(&moved, ending, live.as_ref()).await;
        let moved = Moved {
            base_branch: self
                .parts
                .variables
                .default_base_branch(moved.project.path.as_deref()),
            ..moved
        };
        if has_role(Some(&moved.to_lane), SwimlaneRole::Done)
            && !was_already_finished(&moved.task, moved.from_lane.as_ref())
        {
            self.track_complete(&moved)?;
        }
        match ending {
            Some(MoveEndsAgent::Todo) => return self.reset(&moved).await,
            Some(MoveEndsAgent::Done) => return self.complete(&moved).await,
            Some(MoveEndsAgent::Parked) => return self.park(&moved).await,
            None => {}
        }
        if let Some(live) = live
            && let Some(planned) = self.change_live(&moved, live, carried).await?
        {
            return Ok(planned);
        }
        self.plan_start(&moved)
    }

    fn project(&self) -> Result<TaskProject, Failure> {
        let open = &self.parts.repos.open;
        let id = self.asked.project_id.clone().or_else(|| open.id());
        let path = self
            .asked
            .project_path
            .clone()
            .unwrap_or_else(|| open.path());
        let id = id
            .filter(|id| !id.is_empty())
            .ok_or_else(|| RefusalError::new("No project is currently open"))?;
        Ok(TaskProject { id, path })
    }

    /// Writes the move, and does all that goes with it at once. `None` when the task stays in its column.
    fn write_move(&self, is_asked_by_owner: bool) -> Result<Option<Moved>, Failure> {
        let parts = &self.parts;
        let project = self.project()?;
        // A project that cannot be read fails before its sessions are looked at.
        parts.repos.of(Some(&project.id))?;
        let (task, _) = parts.tasks.reconcile(&project.id, self.task_id())?;
        let own_session = filled(self.asked.mover_session_id.as_deref())
            .filter(|session| task.session_id.as_deref() == Some(*session))
            .map(str::to_owned);
        let target = &self.asked.input.target_swimlane_id;
        let leaves_column = task.swimlane_id != *target;
        let (from_lane, target_lane) = {
            let repos = parts.repos.of(Some(&project.id))?;
            let lanes = repos.swimlanes();
            if let Some(expected) = &self.asked.expected_from_swimlane_id
                && *expected != task.swimlane_id
            {
                let lane = lanes.get_by_id(expected)?;
                let name = lane.map_or_else(|| "its column".to_owned(), |lane| lane.name);
                let refusal = format!("The task left {name} before it could be moved.");
                return Err(RefusalError::new(refusal).into());
            }
            (
                lanes.get_by_id(&task.swimlane_id)?,
                lanes.get_by_id(target)?,
            )
        };
        let profile = parts.launches.profile(&project, &task);
        parts.check_workflow(&self.asked, &task, &project.id)?;
        let is_run_by_workflow = !is_move_by_a_person(self.asked.origin.into())
            && parts
                .workflows
                .state_of(&task, &project.id)
                .is_some_and(|state| state == WorkflowState::Running);
        self.ran_under_running_workflow.set(is_run_by_workflow);
        if leaves_column {
            let except_own_group = self.asked.from_turn_end_group;
            parts.turn_ends.supersede(self.task_id(), except_own_group);
        }
        let provenance = TaskMoveProvenance {
            origin: TaskMoveRecordOrigin::from(self.asked.origin).into(),
            reason: Some(self.asked.reason.clone()),
            owner_requested: is_asked_by_owner.then_some(true),
        };
        {
            let repos = parts.repos.of(Some(&project.id))?;
            let tasks = repos.tasks();
            tasks.move_to(&self.asked.input, &provenance)?;
            // At once, so that nobody reads the task on one board with the route of another.
            remap_route_to_board(&tasks, &task, &repos.swimlanes().list_all()?, target)?;
        }
        // The database refuses a column that is not there.
        let Some(target_lane) = target_lane else {
            return Ok(None);
        };
        if leaves_column {
            self.leave_column(&project.id);
        }
        let to_lane = apply_profile_to_lane(Some(&target_lane), profile.as_ref(), None);
        let to_lane = to_lane.map_or_else(|| target_lane.clone(), Cow::into_owned);
        if leaves_column {
            self.follow_ends(&project.id, &task, from_lane.as_ref(), &to_lane)?;
        } else if !has_role(Some(&to_lane), SwimlaneRole::Done) {
            self.leave_archive(&project.id, &task)?;
        }
        *self.committed.borrow_mut() = Some(task.title.clone());
        if leaves_column {
            let own_move = own_session
                .as_deref()
                .map(|session| parts.own_calls.mark(session));
            *self.own_move.borrow_mut() = own_move;
        }
        self.board_changed();
        parts
            .workflows
            .notify_of_task(&task, self.announced_to.as_deref());
        self.tell_committed(
            &project.id,
            from_lane.as_ref(),
            &target_lane,
            profile.as_ref(),
            &task,
        );
        Ok(leaves_column.then_some(Moved {
            project,
            task,
            from_lane,
            to_lane,
            own_session,
            base_branch: String::new(),
            is_asked_by_owner,
        }))
    }

    fn leave_column(&self, project_id: &str) {
        let parts = &self.parts;
        let task_id = self.task_id();
        parts.stopped.refresh(project_id, task_id);
        parts.belongings.forget_design_browser(task_id);
        let stopping = parts
            .belongings
            .stop_design_serve(task_id, &self.asked.input.target_swimlane_id);
        let reports = parts.reports.clone();
        parts.background.spawn(Box::pin(async move {
            if let Err(error) = stopping.await {
                reports.report("design_serve", &*error, &[("stage", "column_exit")], &[]);
            }
        }));
    }

    /// Archives a task that goes to Done and brings one back that leaves it. In both ends of the board the task
    /// begins or ends its life, so what waited for its agent goes. From one board's To Do to another's it does neither.
    fn follow_ends(
        &self,
        project_id: &str,
        task: &Task,
        from_lane: Option<&Swimlane>,
        to_lane: &Swimlane,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let task_id = self.task_id();
        let is_done = has_role(Some(to_lane), SwimlaneRole::Done);
        let starts_over =
            has_role(Some(to_lane), SwimlaneRole::Todo) && !has_role(from_lane, SwimlaneRole::Todo);
        if !is_done {
            self.leave_archive(project_id, task)?;
        } else if !was_already_finished(task, from_lane) {
            parts.repos.of(Some(project_id))?.tasks().archive(task_id)?;
            tracing::info!(
                "[TASK_MOVE] Auto-archived task {} (moved to Done)",
                short(task_id)
            );
        }
        if starts_over {
            self.forget_pr_link(project_id, task);
        }
        if is_done || starts_over {
            parts.held.clear(project_id, task_id);
        }
        Ok(())
    }

    /// For a task that is not in a Done any more.
    fn leave_archive(&self, project_id: &str, task: &Task) -> Result<(), Failure> {
        if filled(task.archived_at.as_deref()).is_none() {
            return Ok(());
        }
        let repos = self.parts.repos.of(Some(project_id))?;
        repos.tasks().clear_archived(self.task_id())?;
        tracing::info!(
            "[TASK_MOVE] Unarchived task {} (moved out of Done)",
            short(self.task_id())
        );
        Ok(())
    }

    pub(super) fn forget_pr_link(&self, project_id: &str, task: &Task) {
        if let Err(error) = self.parts.belongings.forget_pr_link(project_id, task) {
            self.parts.report("pr_forget", &*error);
            let task = short(&task.id);
            tracing::error!("[TASK_MOVE] Forgetting the PR link failed for task {task}: {error}");
        }
    }

    /// Who hears of the move as soon as it is on the board. None of them can make it fail.
    fn tell_committed(
        &self,
        project_id: &str,
        from_lane: Option<&Swimlane>,
        target_lane: &Swimlane,
        profile: Option<&BoardProfile>,
        task: &Task,
    ) {
        let parts = &self.parts;
        let short_id = short(self.task_id());
        if let Some(announced_to) = self
            .announced_to
            .as_deref()
            .filter(|_| !self.is_shutting_down())
            && let Err(error) = self.push_commit(announced_to)
        {
            parts.report("commit_push", &*error);
            tracing::error!("[TASK_MOVE] Commit-time push failed for task {short_id}: {error}");
        }
        if !self.is_shutting_down()
            && is_move_between_agent_columns(from_lane, Some(target_lane), profile)
            && let Err(error) = parts.belongings.close_artifacts_view(project_id, &task.id)
        {
            parts.report("close_artifacts_view", &*error);
            tracing::error!(
                "[TASK_MOVE] Closing the Artifacts view failed for task {short_id}: {error}"
            );
        }
        if let Some(on_committed) = &self.asked.on_committed
            && let Err(error) = on_committed()
        {
            parts.report("on_committed", &*error);
            tracing::error!("[TASK_MOVE] onCommitted callback threw for task {short_id}: {error}");
        }
    }

    /// What becomes of the session that runs.
    fn live(&self, moved: &Moved, session_id: &str) -> Result<Live, Failure> {
        let settings = &self.parts.settings;
        let project = self.parts.repos.projects.get(&moved.project.id)?;
        let global_permission_mode = || {
            let config = match filled(moved.project.path.as_deref()) {
                Some(path) => settings.effective(path),
                None => settings.global(),
            };
            config.agent.permission_mode.clone()
        };
        let fate = self.parts.fates.read(LiveMove {
            project_id: &moved.project.id,
            project: project.as_ref(),
            task: &moved.task,
            live_session_id: session_id,
            to_lane: Some(&moved.to_lane),
            global_permission_mode: &global_permission_mode,
        })?;
        Ok(Live {
            session_id: session_id.to_owned(),
            fate,
            project,
        })
    }

    /// The start of a task whose agent does not run, unless its pause holds it.
    fn plan_start(&self, moved: &Moved) -> Result<Planned, Failure> {
        let parts = &self.parts;
        let task = self.forget_overrides_of_other_agent(moved)?;
        let latest = parts.with_sessions(&moved.project.id, |sessions| {
            sessions.get_latest_for_task(&moved.task.id)
        })?;
        let is_held = !moved.is_from_done() && is_held_pause(latest.as_ref());
        let is_move_of_owner = is_move_by_a_person(self.asked.origin.into())
            || (self.asked.origin == WorkflowMoveOrigin::Agent && moved.is_asked_by_owner);
        let lifts_idle_pause = is_held
            && is_move_of_owner
            && is_liftable_idle_pause(
                &*parts.workflows,
                &*parts.reports,
                &moved.task,
                &moved.project.id,
                latest.as_ref(),
            );
        let (short_id, column) = (short(&moved.task.id), &moved.to_lane.name);
        if is_held && !lifts_idle_pause {
            parts.progress.clear(&moved.task.id);
            tracing::info!(
                "[TASK_MOVE] Task {short_id} stays paused in {column} until the user resumes it"
            );
            return Ok(Planned::Settled(Some(Box::new(EnterGroup {
                is_agent_paused: true,
                ..moved.enter()
            }))));
        }
        if lifts_idle_pause {
            tracing::info!(
                "[TASK_MOVE] Task {short_id}: the owner's move ends its idle pause in {column}"
            );
        }
        Ok(Planned::Start(Box::new(StartPlan {
            lifts_idle_pause,
            ..moved.start(task, self.asked.continuation_prompt.clone())
        })))
    }

    /// The model and effort that were picked for the task belong to the agent it had.
    fn forget_overrides_of_other_agent(&self, moved: &Moved) -> Result<Task, Failure> {
        let task = &moved.task;
        let has = |text: &Option<String>| filled(text.as_deref()).is_some();
        if has(&task.agent_override) || !(has(&task.model_override) || has(&task.effort_override)) {
            return Ok(task.clone());
        }
        let project = self.parts.repos.projects.get(&moved.project.id)?;
        let project_default = project.map(|project| project.default_agent);
        let source = task.agent.as_deref().or(project_default.as_deref());
        let target = moved.to_lane.agent_override.as_deref();
        let target = target.or(project_default.as_deref());
        let (Some(source), Some(target)) = (filled(source), filled(target)) else {
            return Ok(task.clone());
        };
        if source == target {
            return Ok(task.clone());
        }
        let repos = self.parts.repos.kept(&moved.project.id)?;
        let tasks = repos.tasks();
        tasks.update(TaskUpdateInput {
            model_override: Some(None),
            effort_override: Some(None),
            ..TaskUpdateInput::no_change(&task.id)
        })?;
        tracing::info!(
            "[TASK_MOVE] Cleared model/effort overrides on task {} (cross-agent move {source} -> {target}, no live \
             session).",
            short(&task.id)
        );
        Ok(tasks.get_by_id(&task.id)?.unwrap_or_else(|| task.clone()))
    }
}
