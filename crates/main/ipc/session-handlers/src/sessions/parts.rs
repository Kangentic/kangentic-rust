//! What the messages about sessions ask of the rest of the app: one trait for each part that owns the answers.
//! [`in_app`](super::in_app) has the real ones.

use std::error::Error;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::terminal_links::resolve_link_path::SessionLinkFacts;
use kangentic_agent_core::adapter::Conversation;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::ResumeControllers;
use kangentic_ipc_task_lifecycle::agents::resume_miss::{FailedResume, ResumeMissOutcome};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_pr::linking::LinkPrOptions;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_sessions::reports::launch::LaunchRetryOutcome;
use kangentic_pty_sessions::reports::output_class::LaunchOutputClass;
use kangentic_shared_domain::pty::ScrollbackInvokeResult;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AssistantMessageTrailEntry, EventType, LaunchStartPath, Number,
    OrUnknown, PermissionMode, PrLinkResult, PtyResizeOrigin, QueueSnapshot, Session, SessionEvent,
    SessionUsage, SpawnSessionInput, StartBlockedReason, SuspendedBy, Task,
};
use kangentic_workflows::service::service_app::PauseOutcome;
use serde_json::Value;

use crate::app::{Failure, Sessions};
use crate::task_parts::{TaskCounts, Work};

/// `sessionManager`
pub trait LiveSessions: Sessions {
    /// `getSessionProjectId`
    fn project_of(&self, session_id: &str) -> Option<String>;

    /// `getSessionTaskId`
    fn task_of(&self, session_id: &str) -> Option<String>;

    /// `getSessionPermissionMode`
    fn permission_mode(&self, session_id: &str) -> Option<OrUnknown<PermissionMode>>;

    /// `spawn`
    fn spawn(&self, input: SpawnSessionInput) -> Work<'static, Session>;

    /// `kill`
    ///
    /// # Errors
    /// When the terminal does not end.
    fn kill(&self, session_id: &str) -> Result<(), Failure>;

    /// `suspend`
    fn suspend(&self, session_id: &str, by: SuspendedBy) -> Work<'static, ()>;

    /// `removeByTaskId`. The shells beside the task's agent stay.
    fn remove_of_task(&self, task_id: &str);

    /// `getScrollback`
    fn scrollback(&self, session_id: &str) -> Work<'static, String>;

    /// `getScrollbackForRenderer`
    fn scrollback_for_page(
        &self,
        session_id: &str,
        page: u64,
        request: u64,
    ) -> Work<'static, ScrollbackInvokeResult>;

    /// `getUsageCache`, or `getUsageCacheForProject`
    fn usage(&self, project_id: Option<&str>) -> IndexMap<String, SessionUsage>;

    /// `getActivityCache`, or `getActivityCacheForProject`
    fn activity(&self, project_id: Option<&str>) -> IndexMap<String, ActivityState>;

    /// `getActivityReasonsCache`, or `getActivityReasonsCacheForProject`
    fn activity_reasons(&self, project_id: Option<&str>) -> IndexMap<String, ActivityReason>;

    /// `getEventsCache`, or `getEventsCacheForProject`
    fn events(&self, project_id: Option<&str>) -> IndexMap<String, Vec<SessionEvent>>;

    /// `getUsageCache()[sessionId]`
    fn usage_of(&self, session_id: &str) -> Option<SessionUsage>;

    /// `getActivityCache()[sessionId]`
    fn activity_of(&self, session_id: &str) -> Option<ActivityState>;

    /// `getFocusedSessions().has(sessionId)`
    fn is_focused(&self, session_id: &str) -> bool;

    /// `setFocusedSessions`
    fn set_focused(&self, session_ids: &[String], page: u64);

    /// `setMountedSessions`
    fn set_mounted(&self, session_ids: &[String], page: u64);

    /// `clearFocusedSessionsFor`
    fn clear_focused(&self, page: u64);

    /// `attachRendererPort`: the page has a connection to the terminals.
    fn page_connected(&self, page: u64);

    /// `detachRendererPort`
    fn page_disconnected(&self, page: u64);

    /// `isTaskOpen`
    fn is_task_open(&self, session_id: &str) -> bool;

    /// `getPendingDraft`: what the user has typed and not sent.
    fn pending_draft(&self, session_id: &str) -> Option<String>;

    /// `getOpenWork(sessionId).backgroundShells.length > 0`
    fn has_background_shells(&self, session_id: &str) -> bool;

    /// `getToolCallCount`
    fn tool_calls(&self, session_id: &str) -> Number;

    /// `getRawScrollback`
    fn raw_scrollback(&self, session_id: &str) -> Work<'static, String>;

    /// `launchOutputClass`: what the output of a launch that failed says of the reason.
    fn output_class(&self, session_id: &str) -> Work<'static, Option<LaunchOutputClass>>;

    /// `noteAgentExitedAtStart`
    fn note_exited_at_start(&self, session_id: &str);

    /// `markStartBlocked`
    fn mark_start_blocked(&self, session_id: &str, reason: StartBlockedReason);

    /// `launchRetryReporter`
    fn retry_reporter(&self, session_id: &str) -> Rc<dyn Fn(LaunchRetryOutcome)>;

    /// `mayRetryLaunch`
    fn may_retry(&self, session_id: &str) -> Work<'static, bool>;

    /// `retireAgentlessSession`
    fn retire(&self, session_id: &str);

    /// `retireRefusedStart`
    fn retire_refused(&self, session_id: &str);

    /// `parkFailedLaunch`
    fn park_failed_launch(&self, session_id: &str) -> bool;

    /// `shellDiedBeforeLaunch`
    fn shell_died_before_launch(&self, session_id: &str) -> bool;

    /// `transcriptReadLanded`
    fn trail_read_landed(&self, session_id: &str);

    /// `transcriptReadDropped`
    fn trail_read_dropped(&self, session_id: &str);
}

/// `mainWindow` and `broadcast`
pub trait SessionWindows {
    /// `mainWindow.isDestroyed()`
    fn is_closed(&self) -> bool;

    /// Tells the main window, and each other window that listens to the channel.
    fn broadcast(&self, channel: &str, values: &[Value]);

    /// Tells the main window alone.
    fn send(&self, channel: &str, values: &[Value]);
}

/// The pages of the app, for the connection each gets to the terminals.
pub trait PagePorts {
    /// Whether the page is still there.
    fn is_there(&self, page: u64) -> bool;

    /// Sends the page its end of a new connection, as `IPC.PTY_PORT`.
    ///
    /// # Errors
    /// When the page did not get it. The connection is closed again then.
    fn post(&self, page: u64) -> Result<(), Failure>;

    /// `reportPtyPortFailure`
    fn report_failure(&self);
}

/// Asked of a live session: whether it may still be paused.
pub type StillEligible = Box<dyn Fn(&Session) -> bool>;

/// What a pause of a task's agent goes by.
#[derive(Default)]
pub struct PauseRequest {
    /// `None` is the open project.
    pub project_id: Option<String>,
    /// `None` is the user.
    pub suspended_by: Option<SuspendedBy>,
    /// Asked of the live session once it is the pause's turn. The pause is declined when it says no.
    pub still_eligible: Option<StillEligible>,
    /// Runs once the session is about to be paused.
    pub on_accepted: Option<Box<dyn FnOnce() -> Result<(), Failure>>>,
}

/// `pauseTaskSession`
pub trait TaskPauses {
    /// Takes its place in the task's line at once.
    fn pause(&self, task_id: &str, request: PauseRequest) -> Work<'static, PauseOutcome>;
}

/// `ResumeWithoutStart`: why a resume that did not fail started nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NothingStarted {
    /// The task has a live session.
    Live,
    StartFailed,
}

/// How a task's agent goes on.
#[derive(Default)]
pub struct ResumeRequest {
    /// `None` is the open project.
    pub project_id: Option<String>,
    pub prompt: Option<String>,
    pub start_path: Option<LaunchStartPath>,
    pub on_failed: Option<Rc<dyn Fn()>>,
    pub on_nothing_started: Option<Rc<dyn Fn(NothingStarted)>>,
}

/// `resumeTaskSession` and `resumeTaskOnOpen`
pub trait TaskResumes {
    /// `None` when something overtook it.
    fn resume(&self, task_id: &str, request: ResumeRequest) -> Work<'static, Option<Session>>;

    /// A project was opened, or a task's window, whose agent waits for that.
    fn resume_on_open(&self, task_id: &str, project_id: Option<&str>) -> Work<'static, ()>;
}

/// `session-resume-controllers.ts`: the resumes that go on, by their task.
pub trait RunningResumes: ResumeControllers {
    /// `abortInFlightResume`
    fn abort(&self, task_id: &str);

    /// `isResumeInFlight`
    fn is_in_flight(&self, task_id: &str) -> bool;
}

/// `reconcileTaskSessionRef`
pub trait TaskSessionRefs {
    /// Puts the task's row right about its session, and gives that session when it is live.
    ///
    /// # Errors
    /// When the project's rows cannot be read or written.
    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<Option<Session>, Failure>;
}

/// What is written down as a session tells it: `session-grid-persistence.ts` and `session-transcript-path.ts`.
pub trait KeptOfSessions {
    /// `persistPtyGrid`
    fn grid(&self, session_id: &str, grid: Grid, origin: PtyResizeOrigin);

    /// `persistTranscriptPath`
    fn path_of_usage(&self, session_id: &str, usage: &SessionUsage);

    /// `persistHookTranscriptPath`
    fn path_of_hook(&self, session_id: &str, path: &str);

    /// `forgetTranscriptPath`
    fn forget_path(&self, session_id: &str);
}

/// `own-call-turn-wait.ts`
pub trait OwnCalls {
    /// `isSessionInOwnCall`: the agent waits for an answer of one of the app's own tools.
    fn is_in_own_call(&self, session_id: &str) -> bool;
}

/// A task's move to another column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMove {
    pub task_id: String,
    pub target_swimlane_id: String,
    pub origin: WorkflowMoveOrigin,
    pub project_id: String,
    pub project_path: Option<String>,
    pub continuation_prompt: String,
    /// The move is off when the task is in no such column any more.
    pub expected_from_swimlane_id: Option<String>,
}

/// `handleTaskMove`
pub trait TaskMoves {
    fn move_task(&self, asked: SessionMove) -> Work<'static, ()>;
}

/// A run that ended, and its row.
#[derive(Debug, Clone, Copy)]
pub struct EndedRun<'a> {
    pub project_id: &'a str,
    pub session_id: &'a str,
    pub record_id: &'a str,
    pub started_at: &'a str,
    pub session_type: &'a str,
}

/// What a run used and changed: `session-metrics.ts` and `git-stats-capture.ts`.
pub trait RunMetrics {
    /// `captureSessionMetrics`
    ///
    /// # Errors
    /// When the row cannot be written.
    fn capture(&self, run: EndedRun<'_>) -> Result<(), Failure>;

    /// `refineTranscriptTokens`, which goes on in the background.
    fn refine_tokens(&self, run: EndedRun<'_>);

    /// `refineTranscriptToolCounts`, which goes on in the background.
    fn refine_tool_counts(&self, run: EndedRun<'_>);

    /// `resolveDefaultBaseBranch`
    fn default_base_branch(&self, project_path: Option<&str>) -> String;

    /// `captureGitChurn`, which goes on in the background.
    fn churn(&self, run: EndedRun<'_>, task: &Task, project_path: Option<&str>, base_branch: &str);

    /// `readTranscriptToolResultTokens`: the tokens of each tool's results. A session of no project has no rows.
    fn tool_result_tokens(
        &self,
        project_id: Option<&str>,
        session_id: &str,
    ) -> Work<'static, Option<IndexMap<String, Number>>>;
}

/// `pr-linking.ts`
pub trait SessionPullRequests {
    /// `linkPR`
    fn link(&self, asked: LinkPrOptions) -> Work<'static, PrLinkResult>;

    /// `autoLinkPRForTask`, which goes on in the background.
    fn link_when_due(&self, task_id: &str, project_id: &str);

    /// `recordPushedBranchForSession`
    fn record_pushed_branch(&self, session_id: &str, branch: &str) -> Work<'static, ()>;
}

/// `analytics.ts` and `usage.ts`
pub trait SessionCounts: TaskCounts {
    /// `trackFeatureUsed`
    fn feature(&self, feature: AnalyticsFeature);
}

/// `agentRegistry`
pub trait StartedAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn StartedAgent>>;

    fn get_by_session_type(&self, session_type: &str) -> Option<Rc<dyn StartedAgent>>;
}

/// An agent's adapter, for a launch that came to nothing.
pub trait StartedAgent {
    /// Whether the adapter has a `describeStartupFailure`.
    fn describes_startup_failure(&self) -> bool;

    fn describe_startup_failure(&self, output: &str) -> Option<String>;

    /// `identifyUserSetupFailure(output)?.line`
    fn user_setup_line(&self, output: &str) -> Option<String>;

    /// `locateSessionHistoryFile`
    fn locate_history(&self, conversation: Conversation) -> Work<'static, Option<String>>;

    /// `locateResumeHistoryFile`. `None` for an agent without it.
    fn locate_resume_history(
        &self,
        conversation: Conversation,
    ) -> Option<Work<'static, Option<String>>>;

    /// `runningHomeMayHoldConversation`. `None` for an agent without it.
    fn running_home_may_hold(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<Work<'static, bool>>;
}

/// `notifySpawnBlocked`
pub trait StartNotices {
    /// # Errors
    /// Never in the app. The recordings have one that fails, for what the callers make of it.
    fn blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
    ) -> Result<(), Failure>;
}

/// `noteLaunchNotSignedIn`
pub trait LaunchAccounts {
    /// # Errors
    /// When what the app knows of the account cannot be written.
    fn note_output_class(
        &self,
        output_class: Option<LaunchOutputClass>,
        account_id: Option<&str>,
    ) -> Result<(), Failure>;
}

/// `markResumeMiss`
pub trait ResumeMissMarks {
    fn mark(&self, failed: FailedResume<'_>) -> Work<'static, ResumeMissOutcome>;
}

/// The rest of a task that stops with an agent that idled too long.
pub trait IdleTasks {
    /// `isUnderWorkflowRecovery`
    fn is_under_recovery(&self, task_id: &str) -> bool;

    /// Whether the session waits at its account's usage limit.
    fn is_waiting_at_limit(&self, session_id: &str) -> bool;

    /// `terminalSubmitScheduler.cancel`
    fn cancel_typing(&self, task_id: &str);

    /// `supersedeMessageDeliveries`
    fn supersede_deliveries(&self, task_id: &str);

    /// `startParkedStop`
    fn start_parked_stop(&self, project_id: &str, task_id: &str);
}

/// `readQueueSnapshot`
pub trait QueueReads {
    /// # Errors
    /// When a project's rows cannot be read.
    fn snapshot(&self) -> Result<QueueSnapshot, Failure>;
}

/// `link-path-service.ts`
pub trait LinkPaths {
    /// `presentLinkPaths`: whether each of the paths is there.
    fn present(
        &self,
        printed_paths: Vec<String>,
        facts: SessionLinkFacts,
    ) -> Work<'static, Vec<bool>>;

    /// `revealLinkPath`
    fn reveal(&self, printed_path: String, facts: SessionLinkFacts) -> Work<'static, bool>;
}

/// `MessageTrailTracker`
pub trait MessageTrails {
    fn event(&self, session_id: &str, event_type: &OrUnknown<EventType>);

    fn session_changed(&self, session_id: &str);

    fn session_removed(&self, session_id: &str);

    fn agent_session_id(&self, session_id: &str, agent_session_id: &str);

    /// The last messages of each session's agent.
    fn snapshot(&self) -> IndexMap<String, Vec<AssistantMessageTrailEntry>>;
}

/// `artifact-detection.ts`
pub trait ArtifactNews {
    /// `artifact-links`: the agent published these.
    fn published(&self, session_id: &str, urls: &[String], title: Option<&str>);

    /// `turn-ended`
    fn turn_ended(
        &self,
        session_id: &str,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, ()>;
}

/// `workflow-session-refresh.ts`
pub trait WorkflowRefresh {
    fn session_changed(&self, session_id: &str, session: &Session);

    fn session_removed(&self, session_id: &str, session: &Session);
}
