//! `task-move.ts`: moves a task to a column, with all that follows from it.
//!
//! A move has three parts. The first writes the board and ends or changes the agent that runs, under the task's
//! lock ([`commit`]). The second makes the worktree without the lock, and the third starts the agent under it
//! again ([`start`]).

mod columns;
mod commit;
mod ends;
mod in_app;
mod live;
pub mod move_ends_agent;
pub mod outside;
pub mod parts_in_app;
mod start;
pub mod task_move_controllers;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::fmt;
use std::ops::Deref;
use std::pin::pin;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{Either, LocalBoxFuture, ready, select};
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_automations::app::AutomationNotices;
use kangentic_automations::held_messages::HeldMessages;
use kangentic_automations::turn_end::turn_app::{InjectionVerifiers, RowMove, RowMoves};
use kangentic_automations::turn_end::{AgentMessages, TurnEndPasses};
use kangentic_automations::{
    AbortController, AutomationFailureNotices, FailureWindow, SentMessageRuns, StoppedMarks,
};
use kangentic_db_repositories::{RepositoryError, SessionRepository};
use kangentic_diagnostics::logs::project_log::{ProjectLogTarget, with_project_log};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::app::Agents;
use kangentic_ipc_task_lifecycle::messages::exit_message_carry::CarriedExitMessages;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::BackgroundMessages;
use kangentic_ipc_task_lifecycle::projects::pending_conversation_expired::{
    PendingConversationExpired, keep_notices_for_live_tasks,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{ConversationExpiredNotice, Task, TaskMoveInput, WorkflowState};
use kangentic_transition_engine::messages::injection_plan::EffortReports;
use kangentic_transition_engine::sessions::session_lifecycle::BrowserHolds;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::turn::turn_app as workflow_app;
use kangentic_workflows::{ReopenRecord, WorkflowError, WorkflowMove};

use crate::app::{
    AppState, Background, Failure, KeptRepos, ProjectRepos, Reports, SenderPage, Settings,
    TaskBoardChange, TaskSessions, TaskWriteAnnouncer, Timers, filled,
};
use crate::sessions::launches::{AgentLaunches, TokenOf, detach};
use crate::sessions::own_call_turn_wait::{OwnCall, OwnCalls, OwnTurns};
use crate::task_move::task_move_controllers::{MoveInFlight, MovesInFlight};
use columns::EnterGroup;
use outside::{
    AgentFates, ColumnGroups, CommandOutcomes, Keystrokes, MoveAnalytics, MovePush, MoveSessions,
    MoveStarts, MoveVariables, MoveWindow, MoveWorkflows, SessionNumbers, SettingsRestarts,
    StaleWorktrees, TaskBelongings, TaskCleanups,
};
use start::StartPlan;

/// The source of `taskMoveReporter`.
const TASK_MOVE: &str = "task_move";

/// Told when the move is on the board, long before it is over.
pub type OnCommitted = Rc<dyn Fn() -> Result<(), Failure>>;

/// The options of `handleTaskMove`.
#[derive(Default)]
pub struct MoveOptions {
    /// What the agent is told when it goes on in the column.
    pub continuation_prompt: Option<String>,
    pub on_committed: Option<OnCommitted>,
    /// Goes into the log of moves.
    pub reason: Option<String>,
    /// The turn-end work of the column makes this move, so the move does not stop that work.
    pub from_turn_end_group: bool,
    pub mover_is_task_agent: bool,
    /// The session whose own call moves the task.
    pub mover_session_id: Option<String>,
    /// The move is refused when the task is not in this column any more.
    pub expected_from_swimlane_id: Option<String>,
    pub carries_message: bool,
    /// Whether the owner asked the agent for this move. No answer is a no.
    pub owner_requested: Option<LocalBoxFuture<'static, Result<bool, Failure>>>,
    /// `workflowSendBack`: the paused workflow that the task waits in again.
    pub sent_back_in: Option<String>,
}

/// The arguments of `handleTaskMove`.
pub struct MoveRequest {
    pub input: TaskMoveInput,
    pub origin: WorkflowMoveOrigin,
    /// The open project without it.
    pub project_id: Option<String>,
    /// `None` for the folder of the open project, and `Some(None)` for a project without one.
    pub project_path: Option<Option<String>>,
    pub options: MoveOptions,
}

/// What a move asks of the app.
pub struct MoveParts {
    pub repos: ProjectRepos,
    pub app: Rc<dyn AppState>,
    pub settings: Rc<dyn Settings>,
    pub timers: Rc<Timers>,
    pub platform: Platform,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
    pub announcer: TaskWriteAnnouncer,
    pub window: Rc<dyn MoveWindow>,
    pub analytics: Rc<dyn MoveAnalytics>,
    pub workflows: Rc<dyn MoveWorkflows>,

    pub moves: MovesInFlight,
    pub tasks: Rc<dyn TaskSessions>,
    pub sessions: Rc<dyn MoveSessions>,
    pub browser: Rc<dyn BrowserHolds>,
    pub numbers: Rc<dyn SessionNumbers>,
    pub own_calls: OwnCalls,
    pub own_turns: OwnTurns,
    pub progress: Rc<SpawnProgress>,
    pub launches: Rc<dyn AgentLaunches>,
    pub starts: Rc<dyn MoveStarts>,
    pub worktrees: Rc<dyn StaleWorktrees>,
    pub cleanups: Rc<dyn TaskCleanups>,
    pub belongings: Rc<dyn TaskBelongings>,

    pub fates: Rc<dyn AgentFates>,
    pub agents: Rc<dyn Agents>,
    pub efforts: Rc<dyn EffortReports>,
    pub variables: Rc<dyn MoveVariables>,
    pub restarts: Rc<dyn SettingsRestarts>,

    pub groups: Rc<dyn ColumnGroups>,
    pub turn_ends: Rc<TurnEndPasses>,
    pub stopped: StoppedMarks,
    pub notices: Rc<dyn AutomationNotices>,
    pub failures: Rc<AutomationFailureNotices>,
    pub failure_window: Option<Rc<dyn FailureWindow>>,
    pub sent_runs: Rc<SentMessageRuns>,

    pub held: Rc<HeldMessages>,
    pub carried: CarriedExitMessages,
    pub messages: Rc<AgentMessages>,
    pub in_background: Rc<dyn BackgroundMessages>,
    pub keystrokes: Rc<dyn Keystrokes>,
    pub verifiers: Rc<dyn InjectionVerifiers>,
    pub outcomes: Rc<dyn CommandOutcomes>,

    pub expired: Rc<PendingConversationExpired>,
}

impl MoveParts {
    /// Reads or writes the sessions of the project whose tables the move has taken.
    fn with_sessions<Answer>(
        &self,
        project_id: &str,
        work: impl FnOnce(&SessionRepository<'_>) -> Result<Answer, RepositoryError>,
    ) -> Result<Answer, Failure> {
        Ok(work(&self.repos.kept(project_id)?.sessions())?)
    }

    fn report(&self, stage: &'static str, error: &(dyn Error + 'static)) {
        self.reports
            .report(TASK_MOVE, error, &[("stage", stage)], &[]);
    }

    /// `workflowCheck`: whether workflows let the task go there.
    fn check_workflow(&self, asked: &Asked, task: &Task, project_id: &str) -> Result<(), Failure> {
        let number = task.display_id;
        if let Some(workflow_id) = &asked.sent_back_in {
            if task.workflow_id.as_ref() != Some(workflow_id) {
                let refusal = format!("#{number} is no longer in that workflow. Nothing changed.");
                return Err(RefusalError::new(refusal).into());
            }
            let state = self.workflows.state_of(task, project_id);
            if state.is_none_or(|state| state != WorkflowState::Paused) {
                let refusal = format!(
                    "#{number}'s workflow is no longer paused. Pause it, then send #{number} back to To Do."
                );
                return Err(RefusalError::new(refusal).into());
            }
            return Ok(());
        }
        let refusal = self.workflows.check_move(WorkflowMove {
            project_id,
            task,
            to_swimlane_id: &asked.input.target_swimlane_id,
            origin: asked.origin,
            mover_is_task_agent: asked.mover_is_task_agent,
        })?;
        refusal.map_or(Ok(()), |refusal| Err(RefusalError::new(refusal).into()))
    }
}

/// The first part of an id, as the log has it.
fn short(id: &str) -> &str {
    js::first_units(id, 8)
}

/// Moves tasks. A clone is the same one.
#[derive(Clone)]
pub struct TaskMover(Rc<MoveParts>);

impl Deref for TaskMover {
    type Target = MoveParts;

    fn deref(&self) -> &MoveParts {
        &self.0
    }
}

impl fmt::Debug for TaskMover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("TaskMover").finish_non_exhaustive()
    }
}

/// What was asked for, without the answer that is still to come.
struct Asked {
    input: TaskMoveInput,
    origin: WorkflowMoveOrigin,
    project_id: Option<String>,
    project_path: Option<Option<String>>,
    continuation_prompt: Option<String>,
    on_committed: Option<OnCommitted>,
    reason: Option<String>,
    from_turn_end_group: bool,
    mover_is_task_agent: bool,
    mover_session_id: Option<String>,
    expected_from_swimlane_id: Option<String>,
    carries_message: bool,
    sent_back_in: Option<String>,
}

/// What the move left for the time without the lock.
enum Planned {
    /// The agent runs on, ended, or stays paused. The rows of the new column run now.
    Settled(Option<Box<EnterGroup>>),
    /// An agent has to start.
    Start(Box<StartPlan>),
}

/// One move.
struct Move {
    parts: TaskMover,
    asked: Asked,
    /// The project that hears of the move.
    announced_to: Option<String>,
    controller: AbortController,
    /// Cancelled with `controller`, for what waits on a token.
    stop: TokenOf,
    /// The title of the task, once the move is on the board.
    committed: RefCell<Option<String>>,
    ran_under_running_workflow: Cell<bool>,
    /// The agent moves its own task, until the first part of the move is over.
    own_move: RefCell<Option<OwnCall>>,
}

impl Move {
    fn new(parts: TaskMover, asked: Asked, controller: AbortController) -> Self {
        let announced_to = asked.project_id.clone().or_else(|| parts.repos.open.id());
        Self {
            announced_to: announced_to.filter(|id| !id.is_empty()),
            parts,
            asked,
            stop: TokenOf::from(controller.signal()),
            controller,
            committed: RefCell::default(),
            ran_under_running_workflow: Cell::default(),
            own_move: RefCell::default(),
        }
    }

    fn task_id(&self) -> &str {
        &self.asked.input.task_id
    }

    fn is_aborted(&self) -> bool {
        self.controller.signal().is_aborted()
    }

    fn is_shutting_down(&self) -> bool {
        self.parts.app.is_shutting_down()
    }

    /// `emitBoardChanged`
    fn board_changed(&self) {
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids: vec![self.task_id().to_owned()],
        };
        self.parts
            .announcer
            .board_change(self.announced_to.as_deref(), &change);
    }

    /// `MOVE_COMMIT_PUSH_BY_ORIGIN`: the main window hears that the board changed. The renderer that moved the task
    /// knows it already.
    fn push_commit(&self, project_id: &str) -> Result<(), Failure> {
        let push = match self.asked.origin {
            WorkflowMoveOrigin::Renderer => return Ok(()),
            WorkflowMoveOrigin::Agent | WorkflowMoveOrigin::AutoMove => MovePush::Reload,
            WorkflowMoveOrigin::Mobile => MovePush::MovedByMobile,
            WorkflowMoveOrigin::Automation | WorkflowMoveOrigin::Workflow => {
                MovePush::MovedByAutomation
            }
        };
        self.parts.window.push(project_id, push)
    }

    /// `MOVE_PUSH_BY_ORIGIN`: the main window hears who moved the task, once the move is over.
    fn push_settled(&self, project_id: &str, title: &str) -> Result<(), Failure> {
        let task_id = self.task_id();
        let push = match self.asked.origin {
            WorkflowMoveOrigin::Renderer => return Ok(()),
            WorkflowMoveOrigin::Agent => MovePush::UpdatedByAgent { task_id, title },
            WorkflowMoveOrigin::Mobile => MovePush::MovedByMobile,
            WorkflowMoveOrigin::AutoMove => MovePush::AutoMoved {
                task_id,
                to_swimlane_id: &self.asked.input.target_swimlane_id,
                title,
            },
            WorkflowMoveOrigin::Automation | WorkflowMoveOrigin::Workflow => {
                MovePush::MovedByAutomation
            }
        };
        self.parts.window.push(project_id, push)
    }

    /// `ownerAnswerUnlessAborted`
    async fn owner_answer(&self, answer: LocalBoxFuture<'static, Result<bool, Failure>>) -> bool {
        let signal = self.controller.signal();
        match select(pin!(signal.aborted()), answer).await {
            Either::Left(_) => false,
            Either::Right((answer, _)) => answer.unwrap_or(false),
        }
    }

    /// `runMove`
    async fn run(
        &self,
        owner_requested: Option<LocalBoxFuture<'static, Result<bool, Failure>>>,
        _in_flight: MoveInFlight,
    ) -> Result<(), Failure> {
        let mut is_asked_by_owner = false;
        if self.asked.origin == WorkflowMoveOrigin::Agent
            && let Some(answer) = owner_requested
        {
            is_asked_by_owner = self.owner_answer(answer).await;
            if self.is_aborted() {
                let task = short(self.task_id());
                tracing::info!(
                    "[TASK_MOVE] A newer move replaced task {task}'s agent move while it read the turn"
                );
                return Ok(());
            }
        }
        let planned = {
            let _lock = self.parts.tasks.lock(self.task_id()).await;
            self.commit(is_asked_by_owner).await
        };
        self.own_move.take();
        self.parts.sessions.drain_queue();
        match planned? {
            Planned::Settled(enter) => {
                if let Some(enter) = enter.filter(|_| !self.is_shutting_down()) {
                    self.run_enter(*enter).await;
                }
                Ok(())
            }
            Planned::Start(plan) => self.start(*plan).await,
        }
    }

    /// What every move does at its end, however it ended.
    fn settle(&self, has_succeeded: bool) {
        let committed = self.committed.borrow();
        let (Some(title), Some(project_id)) = (committed.as_deref(), self.announced_to.as_deref())
        else {
            return;
        };
        if self.is_shutting_down() {
            return;
        }
        self.board_changed();
        if let Err(error) = self.push_settled(project_id, title) {
            self.parts.report("settle_announce", &*error);
            let task = short(self.task_id());
            tracing::error!("[TASK_MOVE] Announce failed for task {task}: {error}");
        }
        if has_succeeded {
            self.parts
                .belongings
                .auto_link_pr(project_id, self.task_id());
        }
    }
}

impl TaskMover {
    #[must_use]
    pub fn new(parts: MoveParts) -> Self {
        Self(Rc::new(parts))
    }

    /// `handleTaskMove`. It begins with this call, and it goes on when nobody waits for its answer any more.
    #[must_use = "the answer says whether the task was moved"]
    pub fn move_task(&self, request: MoveRequest) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let mover = self.clone();
        let mut work: LocalBoxFuture<'static, _> =
            Box::pin(async move { mover.carry_out(request).await });
        // The original runs up to its first wait before it returns.
        match (&mut work).now_or_never() {
            Some(answer) => Box::pin(ready(answer)),
            None => detach(&*self.background, work),
        }
    }

    async fn carry_out(self, request: MoveRequest) -> Result<(), Failure> {
        let MoveRequest {
            input,
            origin,
            project_id,
            project_path,
            options,
        } = request;
        let owner_requested = options.owner_requested;
        let asked = Asked {
            input,
            origin,
            project_id,
            project_path,
            continuation_prompt: options.continuation_prompt,
            on_committed: options.on_committed,
            reason: options.reason,
            from_turn_end_group: options.from_turn_end_group,
            mover_is_task_agent: options.mover_is_task_agent,
            mover_session_id: options.mover_session_id,
            expected_from_swimlane_id: options.expected_from_swimlane_id,
            carries_message: options.carries_message,
            sent_back_in: options.sent_back_in,
        };
        let checked = asked.project_id.clone().or_else(|| self.repos.open.id());
        let checked = checked.filter(|id| !id.is_empty());
        let reopened = match &checked {
            Some(project_id) => self.check_first(&asked, project_id).await?,
            None => Vec::new(),
        };
        let task_id = asked.input.task_id.clone();
        self.moves.abort(&task_id);
        self.belongings.abort_promotion(&task_id);
        let controller = AbortController::new();
        let in_flight = self.moves.register(&task_id, controller.clone());
        let this = Move::new(self.clone(), asked, controller);
        let project = match &this.announced_to {
            Some(project_id) => match self.repos.projects.get(project_id) {
                Ok(project) => project,
                Err(error) => {
                    // Kept from the original: the move never lets go of its controller then.
                    in_flight.leave();
                    return Err(error.into());
                }
            },
            None => None,
        };
        let run = this.run(owner_requested, in_flight);
        let ended = match project.filter(|project| !project.name.is_empty()) {
            Some(project) => {
                with_project_log(ProjectLogTarget::new(&project.name, None), run).await
            }
            None => run.await,
        };
        if let Some(project_id) = checked.filter(|_| !reopened.is_empty()) {
            self.workflows.undo_reopen(&project_id, &reopened).await;
        }
        this.settle(ended.is_ok());
        ended
    }

    /// Refuses what workflows do not allow before anything changes. A move out of Done pauses the workflow first.
    async fn check_first(
        &self,
        asked: &Asked,
        project_id: &str,
    ) -> Result<Vec<ReopenRecord>, Failure> {
        let Some(task) = self
            .workflows
            .task_for_precheck(project_id, &asked.input.task_id)
        else {
            return Ok(Vec::new());
        };
        self.check_workflow(asked, &task, project_id)?;
        let target = &asked.input.target_swimlane_id;
        if !self
            .workflows
            .is_reopen_move(project_id, &task, target, asked.origin)
        {
            return Ok(Vec::new());
        }
        self.workflows.pause_for_reopen(project_id, &task).await
    }

    /// `IPC.TASK_MOVE`
    ///
    /// # Errors
    /// A refusal, or what failed. While the app shuts down nothing fails.
    pub async fn move_from_page(
        &self,
        sender: Option<SenderPage>,
        input: TaskMoveInput,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let context = self.repos.context(project_id);
        let resolved = context
            .as_ref()
            .ok()
            .and_then(|context| context.project_id.clone());
        let ended = match context {
            Ok(context) => {
                let (mover, moved_in) = (self.clone(), context.project_id.clone());
                let request = MoveRequest {
                    input,
                    origin: WorkflowMoveOrigin::Renderer,
                    project_id: context.project_id,
                    project_path: Some(context.project_path),
                    options: MoveOptions {
                        on_committed: Some(Rc::new(move || {
                            mover.announcer.to_main_window(sender, moved_in.as_deref());
                            Ok(())
                        })),
                        ..MoveOptions::default()
                    },
                };
                self.move_task(request).await
            }
            Err(error) => Err(error),
        };
        // The database is closed by then, and the user has quit.
        let ended = if self.app.is_shutting_down() {
            Ok(())
        } else {
            ended
        };
        self.announcer.task_write(sender, resolved.as_deref(), None);
        ended
    }

    /// `IPC.TASK_GET_SPAWN_PROGRESS`: what each card shows whose agent starts.
    #[must_use]
    pub fn spawn_progress(&self) -> IndexMap<String, String> {
        self.progress.in_flight()
    }

    /// `IPC.TASK_TAKE_CONVERSATION_EXPIRED`: what the project's window has not been told yet.
    #[must_use]
    pub fn take_conversation_expired(
        &self,
        project_id: Option<&str>,
    ) -> Vec<ConversationExpiredNotice> {
        let Some(project_id) = project_id else {
            return Vec::new();
        };
        let notices = self.expired.take(project_id);
        if notices.is_empty() {
            return notices;
        }
        keep_notices_for_live_tasks(&*self.reports, &self.repos, Some(project_id), notices)
    }
}

/// What failed in the app, as workflows hear it.
#[must_use]
pub fn workflow_error_of(error: Failure) -> WorkflowError {
    match error.downcast::<WorkflowError>() {
        Ok(error) => *error,
        Err(error) if error.is::<RefusalError>() => WorkflowError::Refused(error.to_string()),
        Err(error) => WorkflowError::App(error),
    }
}

impl workflow_app::TaskMoves for TaskMover {
    fn move_task<'a>(
        &'a self,
        task_move: workflow_app::TaskMove<'a>,
    ) -> LocalBoxFuture<'a, Result<(), WorkflowError>> {
        let moving = Self::move_task(
            self,
            MoveRequest {
                input: TaskMoveInput {
                    task_id: task_move.task_id.to_owned(),
                    target_swimlane_id: task_move.to_swimlane_id.to_owned(),
                    target_position: None,
                },
                origin: task_move.origin,
                project_id: Some(task_move.project_id.to_owned()),
                project_path: Some(task_move.project_path.map(str::to_owned)),
                options: MoveOptions {
                    reason: Some(task_move.reason.to_owned()),
                    from_turn_end_group: task_move.from_turn_end_group,
                    sent_back_in: task_move.sent_back_in.map(str::to_owned),
                    ..MoveOptions::default()
                },
            },
        );
        Box::pin(async move { moving.await.map_err(workflow_error_of) })
    }
}

impl RowMoves for TaskMover {
    fn move_task(&self, row_move: RowMove) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let request = MoveRequest {
            input: TaskMoveInput {
                task_id: row_move.task_id,
                target_swimlane_id: row_move.to_swimlane_id,
                target_position: None,
            },
            origin: WorkflowMoveOrigin::Automation,
            project_id: Some(row_move.project_id),
            project_path: Some(row_move.project_path),
            options: MoveOptions {
                reason: Some(row_move.reason),
                from_turn_end_group: row_move.from_turn_end_group,
                expected_from_swimlane_id: Some(row_move.expected_from_swimlane_id),
                carries_message: row_move.carries_message,
                ..MoveOptions::default()
            },
        };
        Self::move_task(self, request)
    }
}
