//! What this crate asks of the rest of the app: one trait for each part that owns the answers.
//!
//! A method that answers a future does what it does before its first wait when that future is first polled, unless
//! it says otherwise.

use std::error::Error;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectories;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::RecordBackgroundCallInput;
use kangentic_shared_types::{
    AgentCallUsage, AgentCapabilities, AnswerCapabilities, NotificationInput, Secret,
};
use serde::{Deserialize, Serialize};

/// Why another part of the app failed. Its text is what the original shows.
pub type Failure = Box<dyn Error>;

/// Hears what a run cost, once or more often. The last one counts.
pub type OnUsage = Box<dyn FnMut(AgentCallUsage) + Send>;

/// The app as a whole.
pub trait AppState {
    /// `isShuttingDown`
    fn is_shutting_down(&self) -> bool;
}

/// `backgroundCallSink(context)`: where runs of the app's own are written down.
pub trait CallRecords {
    /// Writes nothing for a project that was deleted while the run went on.
    ///
    /// # Errors
    /// When the project's database refuses.
    fn record(&self, project_id: &str, call: &RecordBackgroundCallInput) -> Result<(), Failure>;
}

/// The account a run of the app's own goes on: `BackgroundRunAccount`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundRunAccount {
    pub id: String,
    pub env: IndexMap<String, Secret>,
}

/// `account-service.ts`
pub trait BackgroundAccounts {
    /// `resolveBackgroundRunAccount`: the top account with room. `None` is the agent's own login.
    fn for_run<'a>(
        &'a self,
        agent: &'a str,
        cli_path: &'a str,
    ) -> LocalBoxFuture<'a, Option<BackgroundRunAccount>>;

    /// `checkPlanWhenInDoubt(accountId, 'failed-run')`, when the service runs. Nobody waits for it.
    fn check_plan_after_failed_run(&self, account_id: &str);
}

/// One run of an agent's CLI that answers and ends.
pub struct AgentRun {
    pub prompt: String,
    pub cli_path: String,
    /// The folder it starts in, which every run shares.
    pub cwd: String,
    /// A folder of its own for the files it needs.
    pub run_directory: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub account_env: Option<IndexMap<String, Secret>>,
    pub on_usage: OnUsage,
}

impl fmt::Debug for AgentRun {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AgentRun").finish_non_exhaustive()
    }
}

/// An agent's adapter, as far as the app's own runs use it. Where a method says so, it is asked only of an agent
/// that has it.
pub trait AnswerAgent {
    /// Its name in the registry.
    fn name(&self) -> &str;

    fn display_name(&self) -> &str;

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities>;

    /// It has `answerFromContext`.
    fn can_answer(&self) -> bool;

    /// It has `summarize`.
    fn can_summarize(&self) -> bool;

    /// It has `discoverCapabilities`.
    fn can_discover_capabilities(&self) -> bool;

    /// `accounts?.kind === 'folder'`
    fn has_folder_accounts(&self) -> bool;

    /// `detect`
    fn detect<'a>(
        &'a self,
        override_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<AgentInfo, Failure>>;

    /// `discoverCapabilities`, for an agent that has it.
    fn discover_capabilities<'a>(
        &'a self,
        cli_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<AgentCapabilities>, Failure>>;

    /// `answerFromContext`, for an agent that has it. A run that was stopped fails with an
    /// [`AbortError`](kangentic_agent_common::shared::abort_utils::AbortError).
    fn answer(&self, run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>>;

    /// `summarize`, for an agent that has it. It fails as [`answer`](Self::answer) does.
    fn summarize(&self, run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>>;
}

/// `agentRegistry`
pub trait AnswerAgents {
    fn list(&self) -> Vec<Rc<dyn AnswerAgent>>;
}

/// What runs in a folder made for it.
pub type InRunFolder = Box<dyn FnOnce(String) -> LocalBoxFuture<'static, Result<String, Failure>>>;

/// The folders of the app's own runs: [`AnswerDirectories`].
pub trait AnswerFolders {
    /// `ensureAnswerHomeDirectory`
    fn home(&self) -> LocalBoxFuture<'_, Result<String, Failure>>;

    /// `withAnswerRunDirectory`
    fn with_run_folder(&self, work: InRunFolder) -> LocalBoxFuture<'_, Result<String, Failure>>;
}

impl AnswerFolders for AnswerDirectories {
    fn home(&self) -> LocalBoxFuture<'_, Result<String, Failure>> {
        Box::pin(async { Ok(self.ensure_answer_home_directory().await?) })
    }

    fn with_run_folder(&self, work: InRunFolder) -> LocalBoxFuture<'_, Result<String, Failure>> {
        Box::pin(self.with_answer_run_directory(work))
    }
}

/// Fixed words, by the name they are sent under.
pub type FixedTags<'a> = &'a [(&'static str, &'a str)];

/// Where a failure goes that is a defect of the app. [`ChokepointReports`](crate::ChokepointReports) is the real
/// one.
pub trait Reports {
    /// `createChokepointReporter(source).report(error, { tags, detailTags })`
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    );

    /// The same as a warning, for what the machine refused and the app makes good by itself. Whoever knows no levels takes it
    /// as any other failure.
    fn report_warning(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) {
        self.report(source, error, tags, detail_tags);
    }
}

/// What a report says of an error that another part of the app gave.
pub trait ErrorFacts {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught;
}

/// `src/main/pty/paste-engine.ts`
pub trait PasteErrors {
    /// `userFacingDetailOf`: a plain sentence for a paste that failed, and `None` for any other error.
    fn user_facing_detail(&self, error: &(dyn Error + 'static)) -> Option<String>;

    /// Whether the paste failed before anything of it was written: `beforeWrite`, or held in the stage `writing`.
    fn wrote_nothing(&self, error: &(dyn Error + 'static)) -> bool;

    /// `error instanceof KeysReachedPermissionPromptError`: the keys may have answered a prompt that nobody saw.
    fn reached_permission_prompt(&self, error: &(dyn Error + 'static)) -> bool;

    /// `translatePasteSubmitError`: what the user who sent it reads. `None` for an error that is no
    /// `PasteSubmitError`.
    fn sender_message(&self, error: &(dyn Error + 'static)) -> Option<String>;
}

/// How the typing of a message ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InjectionOutcome {
    Confirmed,
    /// It was typed, and the agent has no way to tell that it got it.
    Unconfirmed,
    Failed,
    Aborted,
    /// Called off while it waited for its turn.
    Cancelled,
}

/// `InjectionReport` of `terminal-submit-scheduler.ts`, as far as this crate reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectionReport {
    pub session_id: String,
    pub outcome: InjectionOutcome,
    /// Why it failed.
    pub reason: Option<String>,
    /// `textReachedAgent !== false`: `false` only when it is known that nothing was typed.
    pub may_have_reached_agent: bool,
}

/// How long a stop of a task lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStop {
    /// Until its agent works again.
    Turn,
    /// Until it leaves the column.
    Visit,
}

/// `sessionManager`, for the mark of a stopped task.
pub trait StoppedTasks {
    /// `setTaskStopped`
    fn set_stopped(&self, task_id: &str, stop: Option<TaskStop>);
}

/// Where a notice of an automation goes.
pub trait AutomationNotices {
    /// `showDesktopNotification`
    ///
    /// # Errors
    /// When the desktop refuses.
    fn show_desktop(&self, input: &NotificationInput) -> Result<(), Failure>;

    /// `mobileBridgeService?.notifyAutomation`
    ///
    /// # Errors
    /// When the bridge fails before it sends.
    fn notify_phones(&self, input: &NotificationInput) -> Result<(), Failure>;
}
