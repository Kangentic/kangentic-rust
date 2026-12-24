//! What starts a task's agent, as far as the messages here ask it: `agent-spawn.ts`, `task-git.ts` and the files
//! beside them.

use std::error::Error;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_automations::{AbortListener, AbortSignal, AutomationError, CheckConditions};
use kangentic_db_repositories::OwedMessage;
use kangentic_git_worktrees::WorktreeError;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_types::{BoardProfile, LaunchStartPath, Project, Swimlane, Task};
use kangentic_transitions::StoredMode;
use kangentic_transitions::transition_engine::{GroupError, SpawnOutcome, SpawnOverrides, StartError};
use tokio_util::sync::CancellationToken;

use crate::app::{Background, Failure};

/// The project a task is in, and its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskProject {
    pub id: String,
    pub path: Option<String>,
}

/// The arguments of `resumeSuspendedSession`.
pub struct ConversationStart {
    pub project: TaskProject,
    pub task: Task,
    pub permission_mode: Option<StoredMode>,
    pub skip_prompt_template: bool,
    pub resume_prompt: Option<String>,
    pub overrides: SpawnOverrides,
    pub signal: AbortSignal,
}

/// The arguments of `spawnAgent` for a task that came to its column while it was paused. Its `resumesEntry` and
/// `skipPromptTemplate` are always set.
pub struct EntryStart {
    pub project: TaskProject,
    pub task: Task,
    /// `None` for `'*'`: nobody knows where it came from.
    pub from_swimlane_id: Option<String>,
    /// The column as its row has it, without the task's profile.
    pub to_lane: Swimlane,
    pub suppress_auto_command: bool,
    pub continuation_prompt: Option<String>,
    pub start_path: Option<LaunchStartPath>,
    pub signal: AbortSignal,
}

/// Starts the agents of tasks.
pub trait AgentLaunches {
    /// `ensureTaskWorktree`. `on_progress` is told each phase by its name.
    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &Task,
        on_progress: Rc<dyn Fn(&str)>,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `loadTaskProfile`
    fn profile(&self, project: &TaskProject, task: &Task) -> Option<BoardProfile>;

    /// `resolveSpawnOverrides`
    fn overrides(&self, task: &Task, lane: Option<&Swimlane>, project: Option<&Project>) -> SpawnOverrides;

    /// `checkRowConditions` of the project's engine, for a task that enters this column from nowhere.
    fn condition_check(&self, project: &TaskProject, task: &Task, lane: &Swimlane) -> CheckConditions;

    /// `resumeSuspendedSession` of the project's engine.
    fn resume_suspended(
        &self,
        start: ConversationStart,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, Failure>>;

    /// `spawnAgent`
    fn enter(&self, start: EntryStart) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `autoSpawnForTask` with `explicitStart`: the user asked for it.
    fn start_explicitly(
        &self,
        project_id: &str,
        task: &Task,
        swimlane_id: &str,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// The column's messages that an agent did not get yet: `owed-message-delivery.ts`.
pub trait OwedToAgents {
    /// `oweMessagesWhileQueued`
    ///
    /// # Errors
    /// When the sessions cannot be read or written.
    fn owe_while_queued(
        &self,
        project_id: &str,
        session_id: &str,
        swimlane_id: &str,
        messages: &[OwedMessage],
    ) -> Result<(), Failure>;

    /// `deliverOwedMessages`
    ///
    /// # Errors
    /// When the project cannot be read.
    fn deliver(&self, delivery: OwedDelivery) -> Result<(), Failure>;
}

/// The messages owed to a session.
pub struct OwedDelivery {
    pub project_id: String,
    pub task_id: String,
    pub session_id: String,
    pub messages: Vec<OwedMessage>,
    pub verifier: Option<CommandVerifier>,
}

/// `ResumeFailureStep`: what failed before a task's agent went on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeFailureStep {
    Worktree,
    Agent,
}

impl ResumeFailureStep {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::Agent => "agent",
        }
    }
}

/// Who hears of a start that failed.
pub trait StartFailures {
    /// `reportPreflightFailure`. The cause is a fixed word.
    fn preflight(
        &self,
        cause: &'static str,
        error: &(dyn Error + 'static),
        agent: Option<&str>,
        start_path: LaunchStartPath,
    );

    /// `notifySpawnBlocked`: tells the user.
    ///
    /// # Errors
    /// When the window is gone.
    fn spawn_blocked(
        &self,
        task: &Task,
        step: ResumeFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
        start_path: LaunchStartPath,
    ) -> Result<(), Failure>;
}

/// A signal as a token, for as long as this value is there.
pub(crate) struct TokenOf {
    pub(crate) token: CancellationToken,
    _listener: AbortListener,
}

impl From<&AbortSignal> for TokenOf {
    fn from(signal: &AbortSignal) -> Self {
        let token = CancellationToken::new();
        if signal.is_aborted() {
            token.cancel();
        }
        let stopped = token.clone();
        Self {
            token,
            _listener: signal.on_abort(move || stopped.cancel()),
        }
    }
}

/// `isAbortError`, for the errors of every crate a start goes through.
pub(crate) fn is_abort(error: &(dyn Error + 'static)) -> bool {
    is_abort_error(error)
        || error
            .downcast_ref::<WorktreeError>()
            .is_some_and(WorktreeError::is_abort)
        || matches!(error.downcast_ref(), Some(StartError::CalledOff(_)))
        || error
            .downcast_ref::<Caught>()
            .or(match error.downcast_ref() {
                Some(GroupError::Failed(caught)) => Some(caught),
                _ => None,
            })
            .is_some_and(|caught| caught.error().name.as_deref() == Some("AbortError"))
        || error
            .downcast_ref::<AutomationError>()
            .is_some_and(|error| error.name() == Some("AbortError"))
}

/// The error itself, which is what the original throws.
pub(crate) fn thrown<'a>(error: &'a (dyn Error + 'static)) -> &'a (dyn Error + 'static) {
    error
        .downcast_ref::<WorktreeError>()
        .map_or(error, WorktreeError::inner)
}

/// Goes on with the work even when nobody waits for its answer any more, as every promise does.
pub(crate) fn detach<Answer: 'static>(
    background: &dyn Background,
    work: LocalBoxFuture<'static, Answer>,
) -> LocalBoxFuture<'static, Answer> {
    let (sender, answer) = tokio::sync::oneshot::channel();
    background.spawn(Box::pin(async move {
        // Nobody has to wait for the answer.
        let _ = sender.send(work.await);
    }));
    Box::pin(async move {
        match answer.await {
            Ok(answer) => answer,
            // The work went with the app, so there is no answer to come.
            Err(_) => std::future::pending().await,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_was_called_off_from_what_failed() {
        let of_a_group = |name: &str| GroupError::Failed(Caught::named(name, "why"));
        assert!(is_abort(&of_a_group("AbortError")));
        assert!(is_abort(&Caught::named("AbortError", "why")));
        assert!(is_abort(&AutomationError::Aborted));
        assert!(!is_abort(&of_a_group("TypeError")));
        assert!(!is_abort(&AutomationError::Permanent("AbortError".to_owned())));
    }
}
