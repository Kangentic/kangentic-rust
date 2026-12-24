//! What a move asks of the rest of the app: one trait for each part that owns the answers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::prompt::{TemplateMove, TemplateVars};
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::umami::UmamiProps;
use kangentic_analytics_push::analytics::usage::OnboardingMilestone;
use kangentic_app_services::exit_message_carry::CarryingFate;
use kangentic_app_services::idle_pause_lift::WorkflowHolds;
use kangentic_app_services::reap_verdict::ReapVerdict;
use kangentic_automations::turn_app::AgentMessage;
use kangentic_automations::{AbortSignal, AutomationRunSummary, Call, MessageDelivery};
use kangentic_git_worktrees::git_queue::GitWaitProgress;
use kangentic_pty_lifecycle::terminal_submit::InjectionCommand;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    AutomationTrigger, NotificationInput, OrUnknown, Project, SessionRecord, Swimlane, Task, WorkflowState,
};
use kangentic_transitions::StoredMode;
use kangentic_transitions::early_agent::EarlyAgentHandle;
use kangentic_transitions::injection_plan::InjectionRestartReason;
use kangentic_transitions::terminal_submit_scheduler::{
    InjectionReport, ScheduleKeystrokesOptions, TerminalSubmitScheduler,
};
use kangentic_workflow_core::{ReopenRecord, WorkflowMove, Workflows};
use tokio_util::sync::CancellationToken;

use crate::app::{Failure, Held, SessionManager};
use crate::launches::TaskProject;

/// Work that is waited for.
pub type Work<'a, Answer> = LocalBoxFuture<'a, Result<Answer, Failure>>;

/// What a move asks of workflows.
pub trait MoveWorkflows: WorkflowHolds {
    /// `readTaskForWorkflowPrecheck`
    fn task_for_precheck(&self, project_id: &str, task_id: &str) -> Option<Task>;

    /// `checkWorkflowMove`: why the move is refused.
    ///
    /// # Errors
    /// When the board cannot be read.
    fn check_move(&self, asked: WorkflowMove<'_>) -> Result<Option<String>, Failure>;

    /// `isReopenMove`
    fn is_reopen_move(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        origin: WorkflowMoveOrigin,
    ) -> bool;

    /// `pauseForReopen`, for one task.
    fn pause_for_reopen<'a>(&'a self, project_id: &'a str, task: &'a Task) -> Work<'a, Vec<ReopenRecord>>;

    /// `undoReopen`
    fn undo_reopen<'a>(&'a self, project_id: &'a str, records: &'a [ReopenRecord]) -> LocalBoxFuture<'a, ()>;

    /// `taskWorkflowState`
    fn state_of(&self, task: &Task, project_id: &str) -> Option<OrUnknown<WorkflowState>>;

    /// `notifyWorkflowOfTask`
    fn notify_of_task(&self, task: &Task, project_id: Option<&str>);
}

impl MoveWorkflows for Workflows {
    fn task_for_precheck(&self, project_id: &str, task_id: &str) -> Option<Task> {
        self.read_task_for_precheck(project_id, task_id)
    }

    fn check_move(&self, asked: WorkflowMove<'_>) -> Result<Option<String>, Failure> {
        Ok(Self::check_move(self, asked)?)
    }

    fn is_reopen_move(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        origin: WorkflowMoveOrigin,
    ) -> bool {
        Self::is_reopen_move(self, project_id, task, to_swimlane_id, origin)
    }

    fn pause_for_reopen<'a>(&'a self, project_id: &'a str, task: &'a Task) -> Work<'a, Vec<ReopenRecord>> {
        Box::pin(
            async move { Ok(Self::pause_for_reopen(self, project_id, std::slice::from_ref(task)).await?) },
        )
    }

    fn undo_reopen<'a>(&'a self, project_id: &'a str, records: &'a [ReopenRecord]) -> LocalBoxFuture<'a, ()> {
        Box::pin(Self::undo_reopen(self, project_id, records))
    }

    fn state_of(&self, task: &Task, project_id: &str) -> Option<OrUnknown<WorkflowState>> {
        self.task_workflow_state(task, project_id)
    }

    fn notify_of_task(&self, task: &Task, project_id: Option<&str>) {
        self.notify_workflow_of_task(Some(task), project_id);
    }
}

/// What a move asks of `sessionManager` beside [`SessionManager`].
pub trait MoveSessions: SessionManager {
    /// `drainQueue`: agents that wait may start.
    fn drain_queue(&self);

    /// `killByTaskId`
    ///
    /// # Errors
    /// When a terminal cannot be ended.
    fn kill_by_task(&self, task_id: &str) -> Result<(), Failure>;

    /// `removeByTaskId(taskId, { keepShellPanes: true })`
    ///
    /// # Errors
    /// When a terminal cannot be ended.
    fn remove_by_task(&self, task_id: &str) -> Result<(), Failure>;
}

/// `session-metrics.ts` and `git-stats-capture.ts`: what a session used, kept before it ends.
pub trait SessionNumbers {
    /// `captureSessionMetrics`
    ///
    /// # Errors
    /// When the board cannot be read or written.
    fn capture(&self, project_id: &str, session_id: &str, record: &SessionRecord) -> Result<(), Failure>;

    /// `refineTranscriptTokens`
    fn refine_tokens(&self, project_id: &str, session_id: &str, record_id: &str);

    /// `refineTranscriptToolCounts`
    fn refine_tool_counts(&self, project_id: &str, session_id: &str, record_id: &str);

    /// `captureGitChurn`. It goes on by itself.
    fn capture_churn(&self, project: &TaskProject, task: &Task, record_id: &str, base_branch: &str);
}

/// `terminalSubmitScheduler`
pub trait Keystrokes {
    /// `cancel`
    fn cancel(&self, task_id: &str);

    /// `scheduleKeystrokes`
    fn schedule(
        &self,
        task_id: &str,
        session_id: &str,
        commands: &[InjectionCommand],
        options: ScheduleKeystrokesOptions,
    );
}

impl Keystrokes for TerminalSubmitScheduler {
    fn cancel(&self, task_id: &str) {
        Self::cancel(self, task_id);
    }

    fn schedule(
        &self,
        task_id: &str,
        session_id: &str,
        commands: &[InjectionCommand],
        options: ScheduleKeystrokesOptions,
    ) {
        self.schedule_keystrokes(task_id, session_id, commands, options);
    }
}

/// Hears what became of a message. What it fails with is only logged.
pub type OnMessageOutcome = Rc<dyn Fn(InjectionReport) -> Result<(), Failure>>;

/// `deliverAgentMessageInBackground`, with everything its report says.
pub trait BackgroundMessages {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome);
}

/// `reportAutoCommandOutcome`
pub trait CommandOutcomes {
    /// # Errors
    /// When the page is gone.
    fn report(&self, project_id: &str, task: &Task, report: &InjectionReport) -> Result<(), Failure>;
}

/// The rows of a column that run as a task goes in or out.
pub struct ColumnGroup {
    pub project: TaskProject,
    pub task: Task,
    pub lane: Swimlane,
    pub trigger: AutomationTrigger,
    pub from_column: Option<Swimlane>,
    pub to_column: Option<Swimlane>,
    pub signal: AbortSignal,
    /// Why no row may message the agent.
    pub agent_ending_reason: Option<String>,
    /// The run of the row whose message the move has sent, by row.
    pub already_delivered: HashMap<String, String>,
    pub agent_paused: bool,
    pub deliver_to_agent: Call<MessageDelivery, Option<String>>,
    pub show_notification: Rc<dyn Fn(NotificationInput) -> Result<(), Failure>>,
    pub on_progress: Rc<dyn Fn(&str)>,
}

/// `createTransitionEngine(...).executeTransition(...)`
pub trait ColumnGroups {
    fn run(&self, group: ColumnGroup) -> Work<'static, AutomationRunSummary>;
}

/// `MoveEndsAgent`: the kind of column that stops the agent of a card that arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveEndsAgent {
    Todo,
    Done,
    /// The column starts no agent.
    Parked,
}

/// `LiveSessionFate`: what a move does to the session that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSessionFate {
    /// Another session of the task comes to the front, or a new one starts.
    Switch,
    /// Another agent takes over.
    Handoff {
        target_agent: String,
    },
    Restart(InjectionRestartReason),
    /// The column is full, so the agent waits there.
    Yield,
    Keep,
}

impl LiveSessionFate {
    /// `fateCarriesExitMessages`: what a message for the agent waits for, when the agent is stopped and comes back.
    #[must_use]
    pub const fn carrying(&self) -> Option<CarryingFate> {
        match self {
            Self::Restart(reason) => Some(CarryingFate::Restart(*reason)),
            Self::Yield => Some(CarryingFate::Yield),
            Self::Switch | Self::Handoff { .. } | Self::Keep => None,
        }
    }
}

/// A move of a task whose session runs.
#[derive(Clone, Copy)]
pub struct LiveMove<'a> {
    pub project_id: &'a str,
    pub project: Option<&'a Project>,
    pub task: &'a Task,
    pub live_session_id: &'a str,
    /// With the task's profile on it.
    pub to_lane: Option<&'a Swimlane>,
    /// Read only when the session has reported whether it plans.
    pub global_permission_mode: &'a dyn Fn() -> StoredMode,
}

/// What a move does to the task's agent.
pub trait AgentFates {
    /// `moveEndsAgent`
    fn ends_agent(&self, to_lane: Option<&Swimlane>) -> Option<MoveEndsAgent>;

    /// `exitAgentEndingReason`: why a "leaves" message is not sent.
    fn exit_ending_reason(
        &self,
        ending: Option<MoveEndsAgent>,
        to_lane: Option<&Swimlane>,
        fate: Option<&LiveSessionFate>,
    ) -> Option<String>;

    /// `readLiveSessionFate`
    ///
    /// # Errors
    /// When the task's sessions cannot be read.
    fn read(&self, live: LiveMove<'_>) -> Result<LiveSessionFate, Failure>;
}

/// What a column's message can say about the task it goes to.
pub trait MoveVariables {
    /// `resolveDefaultBaseBranch`
    fn default_base_branch(&self, project_path: Option<&str>) -> String;

    /// `resolveTaskTemplateVars`
    ///
    /// # Errors
    /// When the board cannot be read.
    fn of_move(
        &self,
        project: &TaskProject,
        task: &Task,
        attachment_paths: &[String],
        base_branch: &str,
        task_move: Option<&TemplateMove>,
    ) -> Result<TemplateVars, Failure>;

    /// `withAttachmentsOnHost`
    fn with_attachments_on_host<'a>(
        &'a self,
        project_path: Option<&'a str>,
        attachment_paths: &'a [String],
        vars: TemplateVars,
        signal: &'a CancellationToken,
    ) -> Work<'a, TemplateVars>;
}

/// `restartSessionForSettingsChange`, for commands that did not reach the agent.
pub trait SettingsRestarts {
    /// Answers whether the agent was restarted.
    fn resend<'a>(
        &'a self,
        project: &'a TaskProject,
        task_id: &'a str,
        resume_prompt: String,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>>;
}

/// `task-cleanup.ts`
pub trait TaskCleanups {
    /// `cleanupTaskResources`
    fn clean_up<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        signal: &'a AbortSignal,
        keep_shell_panes: bool,
    ) -> Work<'a, ()>;

    /// `reapTaskLeftovers`, for a move to Done.
    fn reap<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        signal: &'a AbortSignal,
    ) -> Work<'a, ReapVerdict>;

    /// `deleteTaskWorktree`, for a move to Done. Answers whether it is gone.
    fn delete_worktree<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        reap_left_running: bool,
    ) -> Work<'a, bool>;

    /// `scheduleDoneWorktreeRemovalRetry`
    fn retry_removal(&self, project_path: Option<&str>, task_id: &str, reap_left_running: bool);
}

/// `WorktreeManager`, for what a start that failed left behind.
pub trait StaleWorktrees {
    /// `fs.existsSync`
    fn exists(&self, path: &str) -> bool;

    /// `isWorktreeCreationInFlight`
    fn is_creation_in_flight(&self, worktree_path: &str) -> bool;

    /// `isMarkedForAnotherTask`
    fn is_marked_for_another_task<'a>(
        &'a self,
        worktree_path: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, bool>;

    /// `withLock`: nothing else of the project's git work runs while the answer is held.
    fn lock<'a>(&'a self, project_path: &'a str, label: String) -> Work<'a, Held>;

    /// `removeWorktree`, with the moderate profile and the caller `stale_cleanup`.
    fn remove<'a>(
        &'a self,
        project_path: &'a str,
        worktree_path: &'a str,
        task_id: &'a str,
        branch: &'a str,
    ) -> Work<'a, ()>;

    /// `pruneWorktrees`
    fn prune<'a>(&'a self, project_path: &'a str) -> Work<'a, ()>;

    /// `removeBranchIfNothingLost`
    fn remove_branch_if_nothing_lost<'a>(&'a self, project_path: &'a str, branch: &'a str) -> Work<'a, bool>;

    /// `scheduleBackgroundPrune`
    fn schedule_prune(&self, project_path: &str);
}

/// The caller's task. What a start learns about it is written there too, as in the original.
pub type SharedTask = Rc<RefCell<Task>>;

/// The agent that a start began during the setup script, if it did.
pub type EarlyStart = Option<Rc<EarlyAgentHandle>>;

/// Starts the task's agent in its worktree, before the setup script has ended.
pub type LaunchEarly = Rc<dyn Fn(&str) -> LocalBoxFuture<'static, Result<EarlyStart, Failure>>>;

/// What a start does while the project's setup script runs. Without one it waits.
#[derive(Clone)]
pub enum InitScriptMode {
    /// The agent starts beside the script, and gets its prompt after it.
    HoldPrompt(LaunchEarly),
    /// The start does not wait for the script.
    Background,
}

/// What a start tells on the way, and what calls it off.
#[derive(Clone)]
pub struct StartTold {
    pub signal: CancellationToken,
    pub on_progress: Rc<dyn Fn(&str)>,
    pub on_wait_progress: Rc<dyn Fn(GitWaitProgress)>,
}

/// The arguments of `createEarlyAgentLauncher`.
pub struct EarlyLaunch {
    pub project: TaskProject,
    pub task_id: String,
    pub to_lane: Swimlane,
    pub settings_source_lane: Option<Swimlane>,
    pub signal: CancellationToken,
}

/// The arguments of `spawnAgent`, for a move.
pub struct MoveStart {
    pub project: TaskProject,
    pub task: Task,
    pub from_swimlane_id: String,
    /// With the task's profile on it.
    pub to_lane: Swimlane,
    pub settings_source_lane: Option<Swimlane>,
    pub skip_prompt_template: bool,
    pub continuation_prompt: Option<String>,
    pub suppress_auto_command: bool,
    pub move_carries_message: bool,
    pub early_agent: EarlyStart,
    /// `setupStillRunning`: what the agent is told of a script that still runs.
    pub setup_still_running: Option<String>,
    pub lifts_idle_pause: bool,
    pub signal: CancellationToken,
}

/// `agent-spawn.ts` and `task-git.ts`: gives a task its worktree and starts its agent.
pub trait MoveStarts {
    /// `resolveInitScriptMode(..., createEarlyAgentLauncher(...))`
    ///
    /// # Errors
    /// When the board or the settings cannot be read.
    fn init_script_mode(&self, launch: EarlyLaunch) -> Result<Option<InitScriptMode>, Failure>;

    /// `ensureTaskWorktree`
    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &SharedTask,
        init_script: Option<InitScriptMode>,
        told: StartTold,
    ) -> Work<'static, EarlyStart>;

    /// `setupStillRunningFor`. `new_worktree` is one that this start made.
    fn setup_still_running(
        &self,
        project_path: Option<&str>,
        init_script: Option<&InitScriptMode>,
        new_worktree: Option<&str>,
    ) -> Option<String>;

    /// `ensureTaskBranchCheckout`
    fn ensure_branch(&self, project: &TaskProject, task: &SharedTask, told: StartTold) -> Work<'static, ()>;

    /// `spawnAgent`
    fn start(&self, start: MoveStart) -> Work<'static, ()>;

    /// `reportMoveSpawnFailure`
    fn report_failure(&self, task: &Task, error: &(dyn std::error::Error + 'static));
}

/// What belongs to a task beside its agent, and goes or changes with a move.
pub trait TaskBelongings {
    /// `abortBacklogPromotion`
    fn abort_promotion(&self, task_id: &str);

    /// `forgetDesignBrowser`
    fn forget_design_browser(&self, task_id: &str);

    /// `stopDesignServeIfLeftColumn`
    fn stop_design_serve(&self, task_id: &str, to_swimlane_id: &str) -> Work<'static, ()>;

    /// `endDesignAgentFor`
    fn end_design_agent<'a>(&'a self, project_id: &'a str, task_id: &'a str) -> Work<'a, ()>;

    /// `closeTaskWindows`
    fn close_windows(&self, project_id: &str, task_id: &str);

    /// `endTaskShellPanes`
    fn end_shell_panes<'a>(&'a self, task_id: &'a str) -> Work<'a, ()>;

    /// `closeArtifactsView`
    ///
    /// # Errors
    /// When the task cannot be read or written.
    fn close_artifacts_view(&self, project_id: &str, task_id: &str) -> Result<(), Failure>;

    /// `removeTaskArtifactsOnDone`. It goes on by itself.
    fn remove_artifacts(&self, project: &TaskProject, task_id: &str);

    /// `forgetPRLinkOnTodoReset`. `snapshot` is the task as it was before the move.
    ///
    /// # Errors
    /// When the task cannot be read or written.
    fn forget_pr_link(&self, project_id: &str, snapshot: &Task) -> Result<(), Failure>;

    /// `autoLinkPRForTask`. It goes on by itself.
    fn auto_link_pr(&self, project_id: &str, task_id: &str);
}

/// `analytics.ts` and `usage.ts`
pub trait MoveAnalytics {
    /// `trackEvent`
    fn track_event(&self, name: &str, props: UmamiProps);

    /// `trackMilestone`
    fn track_milestone(&self, step: OnboardingMilestone);
}

/// What the main window hears of a move. `sendToRenderer` drops it once the window is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovePush<'a> {
    /// `IPC.TASK_UPDATED_BY_AGENT`
    UpdatedByAgent { task_id: &'a str, title: &'a str },
    /// `IPC.TASK_MOVED_BY_MOBILE`
    MovedByMobile,
    /// `IPC.TASK_AUTO_MOVED`
    AutoMoved {
        task_id: &'a str,
        to_swimlane_id: &'a str,
        title: &'a str,
    },
    /// `IPC.TASK_MOVED_BY_AUTOMATION`
    MovedByAutomation,
    /// `IPC.TASK_SESSION_RESYNC`: the board is read again, and nothing is said.
    Reload,
}

pub trait MoveWindow {
    /// Sends it, with the project it is about.
    ///
    /// # Errors
    /// When the page is gone.
    fn push(&self, project_id: &str, push: MovePush<'_>) -> Result<(), Failure>;
}
