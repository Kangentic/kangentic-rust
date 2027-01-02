//! `task-archive.ts`: the tasks that are done, and how they come back to the board.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::SpawnRequest;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::tasks::task_profile::{BoardProfileList, load_task_profile};
use kangentic_ipc_task_lifecycle::worktrees::task_git::SharedTask;
use kangentic_ipc_task_lifecycle::worktrees::task_git::notices::SpawnNotices;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_content::board::restore_lane_order::restored_lane_order;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::columns_on_same_board;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    BoardArchivedPreview, LaunchStartPath, Number, OrUnknown, Swimlane, SwimlaneRole, Task,
    TaskUnarchiveInput,
};
use kangentic_transition_engine::sessions::session_lifecycle::SessionRows;
use kangentic_transition_engine::spawn::column_strategy::apply_profile_to_lane;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::{ReopenRecord, WorkflowMove, remap_route_to_board};

use crate::app::{
    Failure, HANDLER_STEP, KeptRepos, ProjectContext, ProjectRepos, Reports, Repos, SenderPage,
    TaskBoardChange, TaskLocks, TaskWriteAnnouncer,
};
use crate::task_parts::{HeldForTasks, TaskAgents, TaskEnds, TaskStarts, TaskWorkflows, filled};

/// `registerTaskArchiveHandlers`
#[derive(Clone)]
pub struct TaskArchiveMessages {
    pub repos: ProjectRepos,
    pub reports: Rc<dyn Reports>,
    pub announcer: TaskWriteAnnouncer,
    pub locks: Rc<dyn TaskLocks>,
    pub profiles: Rc<dyn BoardProfileList>,
    pub starts: Rc<dyn TaskStarts>,
    pub progress: Rc<SpawnProgress>,
    pub notices: Rc<SpawnNotices>,
    pub agents: Rc<dyn TaskAgents>,
    pub workflows: Rc<dyn TaskWorkflows>,
    pub ends: Rc<dyn TaskEnds>,
    pub held: Rc<dyn HeldForTasks>,
}

/// The project that a task comes back in.
struct Place {
    id: String,
    context: ProjectContext,
}

/// The settings of the column that a task comes back to.
#[derive(Clone, Copy)]
enum Column<'a> {
    /// As they are once the task is in it.
    Now,
    /// As they were before the first of several tasks was.
    Before(Option<&'a Swimlane>),
}

/// A task that comes back.
#[derive(Clone, Copy)]
struct Restore<'a> {
    task_id: &'a str,
    to_swimlane_id: &'a str,
    /// The end of the column without it.
    position: Option<Number>,
    column: Column<'a>,
    /// What the log calls the message.
    message: &'static str,
}

/// The task was deleted before it could come back. The original fails with this text, because it reads the task.
#[derive(Debug, thiserror::Error)]
#[error("Cannot read properties of undefined (reading 'profile_id')")]
struct TaskGoneError;

/// A task that is back in its column.
struct PutBack {
    task: Task,
    /// The column, with the task's profile on it.
    lane: Option<Swimlane>,
    /// The Done it came from.
    from_swimlane_id: Option<String>,
}

/// The Done that a restore leaves. An archived task is in Done whichever column its row names, so for a row that names
/// another it is the Done of the board the task goes to.
fn done_left_by<'a>(
    columns: &'a [Swimlane],
    archived: Option<&Task>,
    to_swimlane_id: &str,
) -> Option<&'a Swimlane> {
    let is_done = |lane: &&Swimlane| {
        lane.role.as_ref().and_then(OrUnknown::known) == Some(SwimlaneRole::Done)
    };
    let archived_in = archived.and_then(|task| {
        let mut named = columns.iter().filter(|lane| lane.id == task.swimlane_id);
        named.find(is_done)
    });
    archived_in.or_else(|| {
        let on_board = columns_on_same_board(columns, Some(to_swimlane_id));
        on_board.into_iter().find(is_done)
    })
}

fn is_to_do(lane: Option<&Swimlane>) -> bool {
    lane.and_then(|lane| lane.role.as_ref())
        .and_then(OrUnknown::known)
        == Some(SwimlaneRole::Todo)
}

impl TaskArchiveMessages {
    /// `IPC.TASK_LIST_ARCHIVED`, of the project that is open.
    ///
    /// # Errors
    /// When no project is open, or its tasks cannot be read.
    pub fn list(&self) -> Result<Vec<Task>, Failure> {
        Ok(self.repos.of(None)?.tasks().list_archived()?)
    }

    /// `IPC.TASK_LIST_ARCHIVED_PREVIEW`
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub fn preview(&self, limit: Number) -> Result<BoardArchivedPreview, Failure> {
        Ok(self.repos.of(None)?.tasks().list_archived_preview(limit)?)
    }

    fn place(&self, project_id: Option<&str>) -> Result<Place, Failure> {
        let context = self.repos.context(project_id)?;
        let id = context.project_id.clone();
        let id = id.ok_or_else(|| RefusalError::new("No project is currently open"))?;
        Ok(Place { id, context })
    }

    fn rows(&self, place: &Place) -> Result<Repos<'_>, Failure> {
        self.repos.of(Some(&place.id))
    }

    /// `IPC.TASK_UNARCHIVE`
    ///
    /// # Errors
    /// A refusal, or that the task cannot be read or written. An agent that does not start is told another way.
    pub async fn restore(
        &self,
        sender: Option<SenderPage>,
        input: &TaskUnarchiveInput,
        project_id: Option<&str>,
    ) -> Result<Option<Task>, Failure> {
        let place = self.place(project_id)?;
        let ids = std::slice::from_ref(&input.id);
        let reopened = self.guard(&place, ids, &input.target_swimlane_id).await?;
        let restore = Restore {
            task_id: &input.id,
            to_swimlane_id: &input.target_swimlane_id,
            position: input.position,
            column: Column::Now,
            message: "TASK_UNARCHIVE",
        };
        let restored = self.restore_locked(&place, restore).await;
        // Restoring several reads none of them again.
        let restored = restored.and_then(|()| {
            let repos = self.repos.kept(&place.id)?;
            Ok(repos.tasks().get_by_id(&input.id)?)
        });
        if restored.is_err() {
            self.undo_reopen(&place, &reopened).await;
        }
        self.announce(sender, &place, ids.to_vec());
        self.agents.drain_queue();
        restored
    }

    /// `IPC.TASK_BULK_UNARCHIVE`: one after the other. The first that fails ends it.
    ///
    /// # Errors
    /// See [`restore`](Self::restore).
    pub async fn restore_all(
        &self,
        sender: Option<SenderPage>,
        ids: Vec<String>,
        to_swimlane_id: &str,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let place = self.place(project_id)?;
        let lane = self.rows(&place)?.swimlanes().get_by_id(to_swimlane_id)?;
        let reopened = self.guard(&place, &ids, to_swimlane_id).await?;
        let mut restored = Ok(());
        for task_id in &ids {
            let restore = Restore {
                task_id,
                to_swimlane_id,
                position: None,
                column: Column::Before(lane.as_ref()),
                message: "TASK_BULK_UNARCHIVE",
            };
            restored = self.restore_locked(&place, restore).await;
            if restored.is_err() {
                self.undo_reopen(&place, &reopened).await;
                break;
            }
        }
        self.announce(sender, &place, ids);
        restored
    }

    fn announce(&self, sender: Option<SenderPage>, place: &Place, ids: Vec<String>) {
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids,
        };
        self.announcer
            .task_write(sender, Some(&place.id), Some(&change));
    }

    /// `guardRestore`: refuses what workflows do not allow before anything changes. A workflow whose finished task
    /// comes back pauses first.
    async fn guard(
        &self,
        place: &Place,
        task_ids: &[String],
        to_swimlane_id: &str,
    ) -> Result<Vec<ReopenRecord>, Failure> {
        let mut reopened = Vec::new();
        for task_id in task_ids {
            let task = self.rows(place)?.tasks().get_by_id(task_id)?;
            let Some(task) = task.filter(|task| filled(task.workflow_id.as_deref()).is_some())
            else {
                continue;
            };
            self.refuse_locked(place, Some(&task), to_swimlane_id)?;
            if self
                .workflows
                .is_reopen_move(&place.id, &task, to_swimlane_id)
            {
                reopened.push(task);
            }
        }
        if reopened.is_empty() {
            return Ok(Vec::new());
        }
        self.workflows.pause_for_reopen(&place.id, &reopened).await
    }

    /// `refuseLockedRestore`
    fn refuse_locked(
        &self,
        place: &Place,
        task: Option<&Task>,
        to_swimlane_id: &str,
    ) -> Result<(), Failure> {
        let Some(task) = task.filter(|task| filled(task.workflow_id.as_deref()).is_some()) else {
            return Ok(());
        };
        let refusal = self.workflows.check_move(WorkflowMove {
            project_id: &place.id,
            task,
            to_swimlane_id,
            origin: WorkflowMoveOrigin::Renderer,
            mover_is_task_agent: false,
        })?;
        refusal
            .filter(|refusal| !refusal.is_empty())
            .map_or(Ok(()), |refusal| Err(RefusalError::new(refusal).into()))
    }

    /// `undoRestoreReopen`
    async fn undo_reopen(&self, place: &Place, records: &[ReopenRecord]) {
        if !records.is_empty() {
            self.workflows.undo_reopen(&place.id, records).await;
        }
    }

    /// Puts one task back while nothing else works on it, and starts its agent when the column does that.
    async fn restore_locked(&self, place: &Place, restore: Restore<'_>) -> Result<(), Failure> {
        let _lock = self.locks.lock(restore.task_id).await;
        let PutBack {
            task,
            lane,
            from_swimlane_id,
        } = self.put_back(place, restore)?;
        match lane {
            Some(lane) if lane.auto_spawn => {
                self.progress.callback(&task.id)("resuming");
                let task_id = task.id.clone();
                let shared = Rc::new(RefCell::new(task));
                let started = self
                    .start(place, restore, &shared, lane, from_swimlane_id)
                    .await;
                self.progress.clear(&task_id);
                started?;
            }
            lane if is_to_do(lane.as_ref()) => self.reset_session(place, &task).await,
            _ => self.end_kept_fresh_start(place, &task.id)?,
        }
        Ok(())
    }

    fn put_back(&self, place: &Place, restore: Restore<'_>) -> Result<PutBack, Failure> {
        let repos = self.repos.kept(&place.id)?;
        let tasks = repos.tasks();
        let before = tasks.get_by_id(restore.task_id)?;
        self.refuse_locked(place, before.as_ref(), restore.to_swimlane_id)?;
        // Before the change, because the task's row names its Done only until then.
        let columns = repos.swimlanes().list_all()?;
        let from_swimlane_id = done_left_by(&columns, before.as_ref(), restore.to_swimlane_id)
            .map(|done| done.id.clone());
        let in_lane = tasks.list(Some(restore.to_swimlane_id))?;
        let in_lane: Vec<String> = in_lane.into_iter().map(|task| task.id).collect();
        let task = tasks.unarchive(
            restore.task_id,
            restore.to_swimlane_id,
            in_lane.len().into(),
        )?;
        if let Some(before) = &before {
            remap_route_to_board(&tasks, before, &columns, restore.to_swimlane_id)?;
        }
        let order = restored_lane_order(&in_lane, restore.task_id, restore.position);
        tasks.reorder_within_swimlane(restore.to_swimlane_id, &order)?;
        let read;
        let lane = match restore.column {
            Column::Before(lane) => lane,
            Column::Now => {
                read = repos.swimlanes().get_by_id(restore.to_swimlane_id)?;
                read.as_ref()
            }
        };
        let task = task.ok_or(TaskGoneError)?;
        let profile = load_task_profile(
            &*self.profiles,
            &task.id,
            task.profile_id.as_deref(),
            place.context.project_path.as_deref(),
        );
        let lane =
            apply_profile_to_lane(lane, profile.as_ref(), None).map(std::borrow::Cow::into_owned);
        Ok(PutBack {
            task,
            lane,
            from_swimlane_id,
        })
    }

    /// `resetSessionForTodoRestore`: a task in To Do starts over.
    async fn reset_session(&self, place: &Place, task: &Task) {
        self.held.clear(&place.id, &task.id);
        if let Err(error) = self.ends.end_session(&place.context, task).await {
            self.report(&error, "session_reset");
            let short_id = js::first_units(&task.id, 8);
            tracing::error!("[TASK_UNARCHIVE] Session reset failed for task {short_id}: {error}");
        }
    }

    /// `endKeptFreshStartForRestore`
    fn end_kept_fresh_start(&self, place: &Place, task_id: &str) -> Result<(), Failure> {
        let repos = self.rows(place)?;
        let sessions = repos.sessions();
        if let Some(record) = sessions.get_latest_for_task(task_id)? {
            let rows = SessionRows {
                sessions: &sessions,
                stamps: &*self.repos.stamps,
            };
            rows.end_kept_fresh_start(&record)?;
        }
        Ok(())
    }

    /// The worktree, the branch and the agent of a task that comes back. The agent goes on where it was, so it gets
    /// no message of the column. What fails is told on the task's card.
    async fn start(
        &self,
        place: &Place,
        restore: Restore<'_>,
        shared: &SharedTask,
        lane: Swimlane,
        from_swimlane_id: Option<String>,
    ) -> Result<(), Failure> {
        let message = restore.message;
        // Only the message for several tasks says which one it was.
        let which = match restore.column {
            Column::Before(_) => format!(" for task {}", js::first_units(restore.task_id, 8)),
            Column::Now => String::new(),
        };
        let blocked = |step, error: &Failure| {
            let (task, start) = (shared.borrow().clone(), LaunchStartPath::Board);
            self.notices
                .spawn_blocked(&task, step, &**error, Some(&place.id), start);
        };
        let on_progress = self.progress.callback(restore.task_id);
        let made = self
            .starts
            .ensure_worktree(&place.context, shared, Some(on_progress.clone()));
        if let Err(error) = made.await {
            tracing::error!("[{message}] Worktree creation failed{which}: {error}");
            blocked(SpawnFailureStep::Worktree, &error);
            return Ok(());
        }
        let task = shared.borrow().clone();
        let checked_out = self
            .starts
            .ensure_branch(&place.context, &task, Some(on_progress));
        if let Err(error) = checked_out.await {
            tracing::error!("[{message}] Branch checkout failed{which}: {error}");
            blocked(SpawnFailureStep::Checkout, &error);
            return Ok(());
        }
        let Some(path) = filled(place.context.project_path.as_deref()) else {
            return Ok(());
        };
        if from_swimlane_id.is_none() {
            return Ok(());
        }
        let request = SpawnRequest {
            from_swimlane_id,
            skip_prompt_template: true,
            suppress_auto_command: true,
            ..SpawnRequest::new(&place.id, Some(path), task, lane)
        };
        if let Err(error) = self.starts.spawn(request).await {
            self.report(&error, "unarchive_spawn");
            tracing::error!("[{message}] Failed to start session: {error}");
        }
        Ok(())
    }

    fn report(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "archive"), ("step", step)];
        self.reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }
}

impl fmt::Debug for TaskArchiveMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskArchiveMessages")
            .finish_non_exhaustive()
    }
}
