//! What the actions ask of the window they run in: the main process, the other stores, toasts and timers.
//!
//! Whoever starts the app gives one type that does all of it, with no decision in it. A test gives a fake.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use serde::Serialize;

/// What the main process answers. The message leaves when the function is called, not when somebody awaits
/// the answer, so a caller that wants no answer drops it.
pub type Answer<T> = LocalBoxFuture<'static, Result<T, CaughtError>>;

/// What `JSON.parse` throws.
#[must_use]
pub fn parse_error(error: &serde_json::Error) -> CaughtError {
    CaughtError {
        name: Some("SyntaxError".to_owned()),
        message: error.to_string(),
        ..CaughtError::default()
    }
}

/// The project whose board shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProject {
    pub id: String,
    pub path: String,
}

/// Which project an action is for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum InProject {
    /// The one that is open when the action starts.
    #[default]
    Open,
    /// The one the caller read earlier. `None` when no project was open then.
    Named(Option<String>),
}

impl From<Option<String>> for InProject {
    fn from(project_id: Option<String>) -> Self {
        Self::Named(project_id)
    }
}

/// The color and icon of a toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastVariant {
    Info,
    Success,
    Warning,
    Error,
}

/// The task a click on a toast opens (`openTaskFromNotification` in the original).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToastTask {
    pub project_id: String,
    pub task_id: String,
}

impl ToastTask {
    /// The task of a project, or nothing to open when no project was open.
    #[must_use]
    pub fn new(project_id: Option<String>, task_id: &str) -> Option<Self> {
        project_id.map(|project_id| Self {
            project_id,
            task_id: task_id.to_owned(),
        })
    }
}

/// A toast that goes away by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Toast {
    pub title: String,
    pub message: String,
    pub variant: ToastVariant,
    /// Whether the main process sent the error to error reporting. `None` when the toast tells of no error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opens: Option<ToastTask>,
}

impl Toast {
    #[must_use]
    pub fn new(variant: ToastVariant, title: String, message: String) -> Self {
        Self {
            title,
            message,
            variant,
            reported: None,
            opens: None,
        }
    }

    /// Makes a click on the toast open a task.
    #[must_use]
    pub fn opening(mut self, task: Option<ToastTask>) -> Self {
        self.opens = task;
        self
    }
}

/// An error in the words of a toast (`ipcFailureToastFields`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureText {
    pub message: String,
    pub reported: bool,
}

/// What the actions of both stores need.
pub trait Window {
    /// Runs work that nobody waits for. It must go on when the screen that started it goes away. A timer or a
    /// page that closes also calls this, where no screen runs, so take [`crate::screen::Screens::spawn`].
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
    /// Milliseconds since 1970, UTC.
    fn now(&self) -> i64;
    fn current_project(&self) -> Option<OpenProject>;
    fn add_toast(&self, toast: Toast);

    /// `reportRendererFailure`: tells error reporting where an action failed.
    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError);
    /// `reportRendererFailure` with fixed facts beside the error. A window that sends no facts reports the rest.
    fn report_failure_with(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
        _contexts: HandledErrorContexts,
    ) {
        self.report_failure(area, operation, error);
    }
    /// `describeIpcError`.
    fn describe_error(&self, error: &CaughtError) -> String;
    /// `ipcFailureToastFields`. `reason_fallback` stands in for an error with no text of its own.
    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText;
    /// `asSentence`.
    fn as_sentence(&self, reason: &str) -> String;

    /// The open project's id.
    fn current_project_id(&self) -> Option<String> {
        self.current_project().map(|project| project.id)
    }

    /// Shows the toast every failed action ends with.
    fn toast_failure(&self, title: String, error: &CaughtError, reason_fallback: Option<&str>) {
        let text = self.failure_text(error, reason_fallback);
        self.add_toast(Toast {
            reported: Some(text.reported),
            ..Toast::new(ToastVariant::Error, title, text.message)
        });
    }
}
