//! What the phone link asks of the rest of the app.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::Failure;
use kangentic_ipc_task_lifecycle::agents::column_run_groups::RunGroups;
use kangentic_shared_types::{
    AppConfig, ArchivedTasksPreview, BacklogTask, GitDiffFilesInput, GitDiffFilesResult,
    GitFileContentInput, GitFileContentResult, PRChecks, PrChecksSendResult, ProjectBoard,
    ProjectGroup, QueueSnapshot, SessionSummary, Swimlane, Task, TaskMoveRecordOrigin, Workflow,
    WorkflowSummary,
};
use kangentic_workflows::agent::agent_app::Background;
use kangentic_workflows::app::Projects;

use crate::board_event_bus::BoardEventBus;
use crate::phone_sessions::PhoneSessions;
use crate::phone_tasks::PhoneActions;
use crate::report::PhoneReports;
use crate::request_spans::RequestSpans;
use crate::transcripts::Transcripts;

pub type Asked<T> = Result<T, Failure>;

/// The projects, their boards and their settings.
///
/// Every call fails when a database cannot be opened or read. Nobody asks with an id that
/// [`resolve_known_project`](crate::handlers::known_project::resolve_known_project) did not know, because that
/// would make a database.
#[expect(clippy::missing_errors_doc, reason = "said once, above")]
pub trait PhoneBoards {
    fn projects(&self) -> &dyn Projects;

    fn project_groups(&self) -> Asked<Vec<ProjectGroup>>;

    /// In the desktop's order. The first one is what a phone shows that knows one board alone.
    fn boards(&self, project_id: &str) -> Asked<Vec<ProjectBoard>>;

    /// The columns of every board, board by board.
    fn columns(&self, project_id: &str) -> Asked<Vec<Swimlane>>;

    /// The tasks that are not archived, of one column or of all. An empty id counts as no column.
    fn tasks(&self, project_id: &str, column_id: Option<&str>) -> Asked<Vec<Task>>;

    fn task(&self, project_id: &str, task_id: &str) -> Asked<Option<Task>>;

    /// How the task last came to the column.
    fn last_move_origin(
        &self,
        project_id: &str,
        task_id: &str,
        swimlane_id: &str,
    ) -> Asked<Option<TaskMoveRecordOrigin>>;

    fn archived_tasks(
        &self,
        project_id: &str,
        limit: u64,
        offset: u64,
    ) -> Asked<ArchivedTasksPreview>;

    /// What a task's sessions came to. `None` for one that never ran an agent.
    fn session_summary(&self, project_id: &str, task_id: &str) -> Asked<Option<SessionSummary>>;

    /// Whether the project ran the session, by the app's id or the agent's.
    fn has_session(&self, project_id: &str, session_id: &str) -> Asked<bool>;

    fn backlog(&self, project_id: &str) -> Asked<Vec<BacklogTask>>;

    /// Everyone who waits for an agent slot, in every project.
    fn queue(&self) -> Asked<QueueSnapshot>;

    fn run_groups(&self, project_id: &str) -> RunGroups;

    /// By task, what its card shows while its agent starts.
    fn spawn_progress(&self) -> IndexMap<String, String>;

    /// The settings with what the project overrides.
    fn settings(&self, project_path: &str) -> AppConfig;

    fn default_base_branch(&self, project_path: &str) -> String;
}

/// The workflows, for the strip and the lock of a card.
pub trait PhoneWorkflows {
    /// The workflows of one project that are not complete.
    ///
    /// # Errors
    /// When one of them cannot be read.
    fn summaries(&self, home_project_id: &str) -> Asked<Vec<WorkflowSummary>>;

    /// # Errors
    /// When the database of the workflow's own project cannot be read.
    fn workflow_of_task(&self, task: &Task, project_id: &str) -> Asked<Option<Workflow>>;

    /// Whether the task is a step of a workflow that runs.
    fn is_running_step_task(&self, project_id: &str, task_id: &str) -> bool;

    /// Whether nothing works on the task, and nothing is about to.
    fn is_task_stopped(&self, task: &Task, column: &Swimlane) -> bool;

    /// Whether the task's workflow keeps a phone from moving it there.
    ///
    /// # Errors
    /// When a database cannot be read.
    fn refuses_move(&self, project_id: &str, task: &Task, to_swimlane_id: &str) -> Asked<bool>;
}

/// The changes in a folder. The folder is the one git runs in.
pub trait PhoneDiffs {
    fn files(
        &self,
        git_directory: &str,
        input: GitDiffFilesInput,
    ) -> LocalBoxFuture<'static, Asked<GitDiffFilesResult>>;

    fn file_content(
        &self,
        git_directory: &str,
        input: GitFileContentInput,
    ) -> LocalBoxFuture<'static, Asked<GitFileContentResult>>;

    /// Calls `on_change` on this thread whenever the files may have changed, until the answer is called.
    fn watch(&self, git_directory: &str, on_change: Rc<dyn Fn()>) -> Box<dyn FnOnce()>;

    /// Stops watching every folder at or below this one, so that it can be removed.
    fn release_under(&self, path_prefix: &str);

    /// Stops watching all of them.
    fn close_all(&self);
}

/// The checks of a task's pull request.
pub trait PhonePullRequests {
    /// `None` when the task has no pull request to read.
    fn list_checks(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<PRChecks>, ChecksFailure>>;

    /// Sends what failed to the task's agent, as the button on the desktop does.
    fn send_failed_checks(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<PrChecksSendResult, ChecksFailure>>;
}

/// Why the checks could not be read or sent. Several phones can wait for one answer, so it can be copied.
#[derive(Debug, Clone)]
pub enum ChecksFailure {
    /// The app has to sign in first. The text says where.
    SignInRequired(String),
    /// The host could not be asked. Its own text can be the output of a program, which is not for a phone.
    HostFailed,
    Other(Caught),
}

/// Everything the handlers use.
#[derive(Clone)]
pub struct PhoneApp {
    pub boards: Rc<dyn PhoneBoards>,
    pub sessions: Rc<dyn PhoneSessions>,
    pub workflows: Rc<dyn PhoneWorkflows>,
    pub diffs: Rc<dyn PhoneDiffs>,
    pub pull_requests: Rc<dyn PhonePullRequests>,
    pub transcripts: Rc<Transcripts>,
    pub actions: PhoneActions,
    pub board_events: Rc<BoardEventBus>,
    pub background: Rc<dyn Background>,
    /// The one the timers run by.
    pub clock: Rc<dyn Clock>,
    pub timers: Rc<Timers>,
    pub spans: Rc<RequestSpans>,
    pub reports: Rc<dyn PhoneReports>,
}
