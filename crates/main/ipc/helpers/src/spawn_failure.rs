//! `spawn-failure.ts`, and the errors of a start: the step that failed, and how the user reads it.

use std::error::Error;

use kangentic_agent_common::agent::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::AutomationError;
use kangentic_git_core::worktree_errors::worktree_failure_cause;
use kangentic_git_worktrees::WorktreeError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{LaunchStartPath, Task};
use kangentic_transition_engine::transition_engine::{GroupError, StartError};

use crate::directory_occupant::BranchCheckoutBlockedError;
use crate::worktree_setup_error::{WORKTREE_SETUP_FAILED_PREFIX, WorktreeSetupError};

/// `SpawnFailureStep`: the step that failed before a task's agent started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnFailureStep {
    Worktree,
    Checkout,
    Agent,
}

impl SpawnFailureStep {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::Checkout => "checkout",
            Self::Agent => "agent",
        }
    }

    /// `SPAWN_FAILURE_STEP_LABEL`
    const fn label(self) -> &'static str {
        match self {
            Self::Worktree => "Worktree setup failed",
            Self::Checkout => "Branch checkout failed",
            Self::Agent => "Agent did not start",
        }
    }

    /// The cause that a report of this step has.
    pub(crate) fn cause(self, error: &(dyn Error + 'static)) -> &'static str {
        match self {
            Self::Worktree => worktree_failure_cause(thrown(error)).as_str(),
            Self::Checkout | Self::Agent => self.as_str(),
        }
    }
}

/// `reportPreflightFailure`'s argument: a start that failed before it had a terminal.
#[derive(Debug, Clone, Copy)]
pub struct PreflightFailure<'a> {
    /// A fixed word, never the error's text.
    pub cause: &'static str,
    pub error: &'a (dyn Error + 'static),
    pub agent: Option<&'a str>,
    pub start_path: LaunchStartPath,
    /// The caller counted `spawn_failed` itself.
    pub already_counted: bool,
}

/// `agent-launch-report.ts`
pub trait LaunchReports {
    /// `reportPreflightFailure`. It never fails.
    fn preflight(&self, failure: PreflightFailure<'_>);
}

/// The error itself, which is what the original throws.
pub(crate) fn thrown<'a>(error: &'a (dyn Error + 'static)) -> &'a (dyn Error + 'static) {
    error
        .downcast_ref::<WorktreeError>()
        .map_or(error, WorktreeError::inner)
}

/// `isAbortError`, for the errors of every crate a start goes through.
pub(crate) fn is_abort(error: &(dyn Error + 'static)) -> bool {
    error.is::<AbortError>()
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

/// `spawnFailureOf`: the step a start failed in, and the error to report for it.
#[must_use]
pub fn spawn_failure_of<'a>(
    error: &'a (dyn Error + 'static),
) -> (SpawnFailureStep, &'a (dyn Error + 'static)) {
    if let Some(wrapped) = error.downcast_ref::<WorktreeSetupError>() {
        return (SpawnFailureStep::Worktree, wrapped.cause());
    }
    if error.to_string().starts_with(WORKTREE_SETUP_FAILED_PREFIX) {
        return (SpawnFailureStep::Worktree, error.source().unwrap_or(error));
    }
    if thrown(error).is::<BranchCheckoutBlockedError>() {
        return (SpawnFailureStep::Checkout, error);
    }
    (SpawnFailureStep::Agent, error)
}

/// `reportMoveSpawnFailure`: reports a move that failed at its worktree or its checkout.
pub fn report_move_spawn_failure(
    launches: &dyn LaunchReports,
    task: &Task,
    error: &(dyn Error + 'static),
    start_path: LaunchStartPath,
) {
    let (step, cause) = spawn_failure_of(error);
    if step != SpawnFailureStep::Agent {
        report_step(launches, task, step, cause, start_path);
    }
}

pub(crate) fn report_step(
    launches: &dyn LaunchReports,
    task: &Task,
    step: SpawnFailureStep,
    error: &(dyn Error + 'static),
    start_path: LaunchStartPath,
) {
    launches.preflight(PreflightFailure {
        cause: step.cause(error),
        error,
        agent: task.agent_override.as_deref().or(task.agent.as_deref()),
        start_path,
        already_counted: false,
    });
}

/// The first units of a text. Half of a character at its end is shown as `U+FFFD`.
fn cut(text: &str, units: usize) -> String {
    let start = js::first_units(text, units);
    let is_half = js::length(start) < units.min(js::length(text));
    format!("{start}{}", if is_half { "\u{FFFD}" } else { "" })
}

/// `shortenForNotice`: at most `limit` characters, to the end of a sentence if it can be.
pub(crate) fn shorten_for_notice(text: &str, limit: usize) -> String {
    if js::length(text) <= limit {
        return text.to_owned();
    }
    let hard_cut = cut(text, limit);
    let sentence_end = [". ", "? ", "! "]
        .iter()
        .filter_map(|end| hard_cut.rfind(end))
        .max();
    // More than half, and more than six tenths, of the limit.
    if let Some(end) = sentence_end
        && js::length(&hard_cut[..end]) * 2 > limit
    {
        return hard_cut[..=end].to_owned();
    }
    let kept = match hard_cut.rfind(' ') {
        Some(space) if js::length(&hard_cut[..space]) * 10 > limit * 6 => &hard_cut[..space],
        _ => &hard_cut,
    };
    format!("{}...", js::trim_end(kept))
}

/// `(text.split('\n')[0] ?? '').trim()`
pub(crate) fn first_line(text: &str) -> &str {
    js::trim(text.split('\n').next().unwrap_or_default())
}

/// `describeSpawnFailure`
pub(crate) fn describe_spawn_failure(
    step: SpawnFailureStep,
    error: &(dyn Error + 'static),
) -> String {
    let error = thrown(error);
    let is_worded_for_the_user = error.is::<BranchCheckoutBlockedError>()
        || error.is::<AgentCliNotFoundError>()
        || matches!(error.downcast_ref(), Some(StartError::CliNotFound(_)));
    let message = error.to_string();
    if is_worded_for_the_user {
        return message;
    }
    let first_line = first_line(&message);
    if first_line.is_empty() {
        return format!("{}.", step.label());
    }
    let detail = shorten_for_notice(first_line, 200);
    let names_its_step = || JsRegex::new(r"^cannot (create|check ?out)\b", "i").is_match(&detail);
    if step == SpawnFailureStep::Agent || names_its_step() {
        return detail;
    }
    format!("{}: {detail}", step.label())
}
