//! What workflows ask of the rest of the app: one trait for each part that owns the answers.

use std::collections::HashSet;
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{OpenWork, Timers};
use kangentic_agent_common::Platform;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::plan_approval::AgentChoice;
use kangentic_database::Stamps;
use kangentic_db_repositories::{AutomationRunRepository, FailureLog};
use kangentic_shared_domain::workflows::Route;
use kangentic_shared_types::{
    ActivityReason, ActivityState, BoardProfile, ColumnAutomation, HostMemorySample, Number, Project,
    Session, SpawnSessionInput, StoredCliTarget, Swimlane, WorkflowCompletedEvent, WorkflowReopenNoticeEvent,
    WorkflowStalledEvent, WorkflowStepPlan,
};
use rusqlite::Connection;

use crate::agent_app::{
    Accounts, AgentAdapters, Background, Folders, Hosts, LaunchRules, McpServer, Messages, Settings, Spending,
};
use crate::engine_app::{ColumnLimits, EngineCore, EventLoop, Fetches, TaskStarts};
use crate::error::Result;
use crate::service_app::{PlannedAgents, Selectors, TaskAgents, TaskRemovals};
use crate::turn_app::{Branches, Judge, Nudges, PhoneTaskNotice, Replies, TaskMoves, TaskNotice};

/// Every part of the app that workflows use.
#[derive(Clone)]
pub struct App {
    pub timers: Rc<Timers>,
    pub stamps: Rc<dyn Stamps>,
    pub failure_log: Rc<dyn FailureLog>,
    pub reports: Rc<dyn Reports>,
    pub projects: Rc<dyn Projects>,
    pub databases: Rc<dyn Databases>,
    pub sessions: Rc<dyn Sessions>,
    pub deliveries: Rc<dyn Deliveries>,
    pub notices: Rc<dyn Notices>,
    pub automation_rules: Rc<dyn AutomationRules>,
    pub board_profiles: Rc<dyn BoardProfiles>,
    pub agents: Rc<dyn Agents>,
    /// The system this runs on, for the paths of this computer.
    pub platform: Platform,
    pub background: Rc<dyn Background>,
    pub settings: Rc<dyn Settings>,
    pub folders: Rc<dyn Folders>,
    pub mcp_server: Rc<dyn McpServer>,
    pub adapters: Rc<dyn AgentAdapters>,
    pub accounts: Rc<dyn Accounts>,
    pub hosts: Rc<dyn Hosts>,
    pub launch_rules: Rc<dyn LaunchRules>,
    pub spending: Rc<dyn Spending>,
    pub messages: Rc<dyn Messages>,
    pub host_memory: Rc<dyn HostMemory>,
    pub judge: Rc<dyn Judge>,
    pub moves: Rc<dyn TaskMoves>,
    pub branches: Rc<dyn Branches>,
    pub replies: Rc<dyn Replies>,
    pub nudges: Rc<dyn Nudges>,
    pub engine_core: Rc<dyn EngineCore>,
    pub selectors: Rc<dyn Selectors>,
    pub planned_agents: Rc<dyn PlannedAgents>,
    pub task_agents: Rc<dyn TaskAgents>,
    pub task_removals: Rc<dyn TaskRemovals>,
    pub column_limits: Rc<dyn ColumnLimits>,
    pub fetches: Rc<dyn Fetches>,
    pub task_starts: Rc<dyn TaskStarts>,
    pub event_loop: Rc<dyn EventLoop>,
}

impl fmt::Debug for App {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("App").finish_non_exhaustive()
    }
}

/// `workflowEngineReporter`: the chokepoint `workflow_engine` of `src/main/analytics/handled-report.ts`.
pub trait Reports {
    /// Sends a failure that was caught here. `stage` is one of a few fixed words.
    fn report(&self, error: &crate::WorkflowError, stage: &'static str);

    /// `isExpectedFailure`: a refusal, or the user's own environment, and not a defect.
    fn is_expected(&self, error: &crate::WorkflowError) -> bool;

    /// `reportPreflightFailure` with the cause `workflow_agent` and the start path `workflow`.
    fn report_preflight_failure(&self, error: &crate::WorkflowError);
}

/// `projectRepo`: the projects of the app.
pub trait Projects {
    /// # Errors
    /// When the global database cannot be read, here and below.
    fn list(&self) -> Result<Vec<Project>>;

    /// `listHidden`: the projects whose SSH host was removed.
    ///
    /// # Errors
    /// See [`Projects::list`].
    fn list_hidden(&self) -> Result<Vec<Project>>;

    /// `getById`, which does not find a hidden one.
    ///
    /// # Errors
    /// See [`Projects::list`].
    fn get(&self, project_id: &str) -> Result<Option<Project>>;

    /// # Errors
    /// See [`Projects::list`].
    fn is_hidden(&self, project_id: &str) -> Result<bool>;

    /// `listIncludingHidden`
    ///
    /// # Errors
    /// See [`Projects::list`].
    fn list_including_hidden(&self) -> Result<Vec<Project>>;

    /// `resolveProjectContext(context, projectId).projectPath`: the folder the app has open when it is this
    /// project, and the project's own otherwise.
    ///
    /// # Errors
    /// See [`Projects::list`].
    fn context_path(&self, project_id: &str) -> Result<Option<String>>;
}

/// A project's database, for as long as this value is there. Other threads wait for it meanwhile, so it is let go
/// of before every `.await`. Work that comes back to it after one keeps a [`KeptDatabase`].
pub struct Database {
    connection: Box<dyn Deref<Target = Connection>>,
    kept: KeptDatabase,
}

/// The same database for later, without holding it.
#[derive(Clone)]
pub struct KeptDatabase(Rc<dyn Fn() -> Result<Database>>);

impl Database {
    /// `again` answers the same connection, or [`DatabaseClosed`](crate::WorkflowError::DatabaseClosed) when it
    /// was closed since. It never opens one.
    pub fn new(
        connection: impl Deref<Target = Connection> + 'static,
        again: impl Fn() -> Result<Self> + 'static,
    ) -> Self {
        Self {
            connection: Box::new(connection),
            kept: KeptDatabase(Rc::new(again)),
        }
    }

    pub(crate) fn keep(&self) -> KeptDatabase {
        self.kept.clone()
    }
}

impl KeptDatabase {
    pub(crate) fn again(&self) -> Result<Database> {
        self.0()
    }
}

impl Deref for Database {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Database").finish_non_exhaustive()
    }
}

/// The databases of the projects: `src/main/db/database.ts`.
pub trait Databases {
    /// `getProjectDb`: opens it, and makes one where there is none.
    ///
    /// # Errors
    /// When the database does not open. [`DatabaseClosed`](crate::WorkflowError::DatabaseClosed) when the app has
    /// closed it, on its way out.
    fn get(&self, project_id: &str) -> Result<Database>;

    /// `getExistingProjectDb`: `None` when the project has no database file.
    ///
    /// # Errors
    /// When the database is there and does not open.
    fn existing(&self, project_id: &str) -> Result<Option<Database>>;

    /// `getOpenProjectDb`: only when the app has it open.
    fn open(&self, project_id: &str) -> Option<Database>;

    /// `peekProjectDb`: reads a database that stays closed. `read` does not run when there is no file.
    ///
    /// # Errors
    /// When the database is there and does not open, or `read` fails.
    fn peek(&self, project_id: &str, read: &mut dyn FnMut(&Connection) -> Result<()>) -> Result<()>;
}

/// `sessionManager`, as far as workflows ask it. Whoever has it tells the workflows what the sessions of their
/// agents do: [`Workflows::agent_activity`](crate::Workflows::agent_activity) and the methods beside it.
pub trait Sessions {
    /// `listSessions`
    fn list(&self) -> Vec<Session>;

    /// `getActivityCache()[sessionId]`
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// `currentWorkSerial`
    fn current_work_serial(&self, session_id: &str) -> Option<f64>;

    /// `findLiveSessionByTaskId`
    fn find_live_by_task(&self, task_id: &str) -> Option<Session>;

    /// `hasLiveOrStartingSession`
    fn has_live_or_starting(&self, task_id: &str) -> bool;

    /// `automatedKeysBlocker(sessionId) !== null`: keys the app types would answer something else.
    fn is_blocked_for_automated_keys(&self, session_id: &str) -> bool;

    /// `getSession`
    fn get(&self, session_id: &str) -> Option<Session>;

    /// `getSessionAgentName`
    fn agent_name(&self, session_id: &str) -> Option<String>;

    /// `getSessionCliTarget`
    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget>;

    /// `getReportedTranscriptPath`
    fn reported_transcript_path(&self, session_id: &str) -> Option<String>;

    /// `getShell`
    fn shell(&self) -> LocalBoxFuture<'_, Result<String>>;

    /// `spawn`. The adapter is the one that `agent_name` names.
    fn spawn(&self, input: SpawnSessionInput) -> LocalBoxFuture<'_, Result<Session>>;

    /// `suspend`
    fn suspend<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<()>>;

    /// `kill`
    fn kill(&self, session_id: &str);

    /// `awaitExit`. Looks the session up when it is called, because a caller removes it next.
    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, ()>;

    /// `remove`
    fn remove(&self, session_id: &str);

    /// `getRawScrollback`
    fn raw_scrollback<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<String>>;

    /// `markIdleAuthoritative`
    fn mark_idle(&self, session_id: &str);

    /// `isLatestTurn`: no turn of the session began after this one.
    fn is_latest_turn(&self, session_id: &str, work_serial: f64) -> bool;

    /// `isTurnHeldByBackgroundWork`: the turn is over, and only what it left running keeps the session busy.
    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool;

    /// `getOpenWork`
    fn open_work(&self, session_id: &str) -> OpenWork;

    /// `getHeldBackgroundShellIds`: the background commands that hold the session's turn.
    fn held_background_shell_ids(&self, session_id: &str) -> Vec<String>;

    /// `currentTurnAnchor`
    fn current_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor>;

    /// `getPendingDraft`: what the user typed and did not send.
    fn pending_draft(&self, session_id: &str) -> Option<String>;

    /// `getLastUserInputAt`
    fn last_user_input_at(&self, session_id: &str) -> Option<f64>;

    /// `reportsBackgroundCommands`
    fn reports_background_commands(&self, session_id: &str) -> bool;

    /// `getBackgroundShellOutputBytes`: `None` also when the output cannot be read.
    fn background_shell_output_bytes<'a>(
        &'a self,
        session_id: &'a str,
        shell_id: &'a str,
    ) -> LocalBoxFuture<'a, Option<f64>>;

    /// `getActivityReason`
    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;

    /// `write`
    fn write(&self, session_id: &str, keys: &str);

    /// `signalUserInterrupt`: what was written interrupts the turn, as the user's own key does.
    fn signal_user_interrupt(&self, session_id: &str);

    /// `isSessionInOwnCall`: the session moves its own task, or pauses its own workflow, right now.
    fn is_in_own_call(&self, session_id: &str) -> bool;

    /// `automatedKeysRefusal(sessionId, source) !== null`: the same as
    /// [`is_blocked_for_automated_keys`](Self::is_blocked_for_automated_keys), and it writes a refusal to the
    /// log. `source` is who asks.
    fn refuses_automated_keys(&self, session_id: &str, source: &str) -> bool;

    /// `getFreeAgentSlots`
    fn free_agent_slots(&self) -> f64;

    /// `listColumnClaims`: the tasks of a project that hold an agent slot or wait for one.
    fn column_claims(&self, project_id: &str) -> HashSet<String>;
}

/// What is about to reach a task's agent.
pub trait Deliveries {
    /// `hasTurnEndGroup`: a column's On agent turn end automations run for the task.
    fn has_turn_end_group(&self, task_id: &str) -> bool;

    /// `hasMoveFollowUp`: a message goes to the agent after the move that comes.
    fn has_move_follow_up(&self, task_id: &str) -> bool;

    /// `hasPendingMessageDelivery`
    fn has_pending_message(&self, task_id: &str) -> bool;

    /// `terminalSubmitScheduler.hasPending`
    fn has_pending_submit(&self, task_id: &str) -> bool;

    /// `taskId in getInFlightSpawnProgress()`: an agent starts for the task.
    fn is_starting(&self, task_id: &str) -> bool;

    /// `supersedeTurnEndWork`: stops what a finished turn of the task still has under way.
    fn supersede_turn_end_work(&self, task_id: &str);
}

/// Who hears what a workflow did.
pub trait Notices {
    /// `boardEvents.emitBoardChanged` with the change `task-updated` and no ids.
    ///
    /// # Errors
    /// When a listener failed.
    fn board_changed(&self, project_id: &str) -> Result<()>;

    /// Sends `task:movedByAutomation` to the main window.
    fn task_moved_by_automation(&self, project_id: &str);

    /// Sends `workflow:completed` to the main window, then tells the paired phones
    /// (`mobileBridgeService.notifyWorkflowComplete`).
    fn workflow_completed(&self, event: &WorkflowCompletedEvent);

    /// `refreshStoppedMark`: the board shows anew whether the task waits for a person.
    fn stopped_mark_changed(&self, project_id: &str, task_id: &str);

    /// Sends `workflow:stalled` to the main window.
    fn workflow_stalled(&self, event: &WorkflowStalledEvent);

    /// `desktopNotifier.notifyWorkflowTask`
    ///
    /// # Errors
    /// When the system does not show it.
    fn task_on_desktop(&self, notice: &TaskNotice) -> Result<()>;

    /// `mobileBridgeService.notifyWorkflowTask`
    ///
    /// # Errors
    /// When it cannot be sent.
    fn task_on_phones(&self, notice: &PhoneTaskNotice) -> Result<()>;

    /// `announceTaskBoardChange` with the change `task-deleted`. It reports a listener that fails itself.
    fn tasks_deleted(&self, project_id: &str, task_ids: &[String]);

    /// Sends `workflow:reopenNotice` to the main window.
    fn workflow_reopened(&self, event: &WorkflowReopenNoticeEvent);
}

/// The rules of a column's automations: `src/main/automations/`.
pub trait AutomationRules {
    /// `hasFinalLine`: whether the row runs at a turn end and has a Text match with text in it.
    fn has_final_line(&self, row: &ColumnAutomation) -> bool;

    /// `hasCondition`: whether the Automation agent judges the row before it runs.
    fn has_condition(&self, row: &ColumnAutomation) -> bool;

    /// `frequencyLimitReason(...) !== null`: the row ran as often as it may for the task.
    ///
    /// # Errors
    /// When the runs cannot be read.
    fn is_frequency_spent(
        &self,
        row: &ColumnAutomation,
        runs: &AutomationRunRepository<'_>,
        task_id: &str,
    ) -> Result<bool>;

    /// `resolveMoveTarget`: the column a row moves the task to. `requested` is `None` for the next column.
    ///
    /// # Errors
    /// Why there is no such column, as the original words it.
    fn resolve_move_target(
        &self,
        columns: &[Swimlane],
        from_column_id: &str,
        requested: Option<&str>,
        route: Option<Route<'_>>,
    ) -> std::result::Result<Swimlane, String>;
}

/// What a board profile changes in a column, for a task that has one.
pub trait BoardProfiles {
    /// `getBoardProfiles`
    ///
    /// # Errors
    /// When the board's file cannot be read.
    fn list(&self, project_path: &str) -> Result<Vec<BoardProfile>>;

    /// `loadTaskProfile`
    fn task_profile(
        &self,
        task_id: &str,
        profile_id: Option<&str>,
        project_path: Option<&str>,
    ) -> Option<BoardProfile>;

    /// `applyProfileToLane`, for a column that exists.
    fn with_profile(
        &self,
        column: &Swimlane,
        profile: Option<&BoardProfile>,
        columns: &[Swimlane],
    ) -> Swimlane;

    /// `resolveSessionTarget(lane) === 'isolated'`: the column's agent has a conversation of its own.
    fn is_isolated(&self, column: &Swimlane) -> bool;
}

/// The agents the app can run: `agentRegistry`.
pub trait Agents {
    /// `resolveTargetAgent`
    fn target(&self, choice: AgentChoice<'_>) -> String;

    /// The agent's display name, and whether the app can approve its plans. `None` for one the app does not
    /// have.
    fn plans(&self, agent: &str) -> Option<WorkflowStepPlan>;
}

/// How much memory the computer has left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemoryHeadroom {
    Bytes {
        remaining_bytes: Number,
        limit_bytes: Number,
    },
    /// The system says only whether it is low.
    Level { low: bool },
}

/// `src/main/diagnostics/host-memory.ts`
pub trait HostMemory {
    /// `memoryHeadroom`. `None` when the sample does not say.
    fn headroom(&self, sample: &HostMemorySample) -> Option<MemoryHeadroom>;

    /// `updateLowMemoryLatch`: whether memory counts as low now, when it did (`was_low`) or did not before.
    fn is_low(&self, headroom: MemoryHeadroom, was_low: bool) -> bool;
}
