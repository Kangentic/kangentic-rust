//! A start that failed before it had a terminal, and what the terminal host's own failures say.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::utility_process::late_timer::late_timer_bucket;
use kangentic_agent_launch::launch::cli_version_tag;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    git_cause_of, git_os_reason_of, git_stderr_kind_of, git_subcommand_of,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_git_core::process::git_command_error::{
    GitCommandError, GitFailureCause, WorktreeLeft, is_timed_run_without_xcode_license,
};
use kangentic_pty_host::client::DescribeTimeout;
use kangentic_pty_host::request_errors::{HOST_STDERR_SETTLE, TimeoutFacts};
use kangentic_pty_lifecycle::lifecycle::session_spawn_flow::SpawnError;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::spawn::agent_start_refused::{AgentStartRefusedError, StartRefusal};
use kangentic_pty_lifecycle::spawn::start_error::{self, HostRequestCause, StartError};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::host_request_unanswered::{
    HOST_REQUEST_UNANSWERED_ERROR_NAME, UnansweredReason, host_request_wait_of,
};
use kangentic_remote_link::link::host_unreachable::HOST_UNREACHABLE_ERROR_NAME;
use kangentic_shared_types::LaunchStartPath;

use super::facts::{PutTag, agent_tag, attempt_of, seconds_bucket};
use super::tags::put_batch_shim_detail;
use super::{LaunchFailure, LaunchReporter, LaunchStage};
use crate::words::fixed_pattern;

/// The error of a start that failed, with what the original reads off its class.
#[derive(Clone)]
pub struct PreflightError {
    pub caught: Caught,
    /// The start was refused before anything ran.
    pub refusal: Option<AgentStartRefusedError>,
    /// An SSH host's error, or one of its link.
    pub remote: Option<RemoteError>,
    /// Set when the terminal host did not answer.
    pub host_request: Option<HostRequestCause>,
    /// What a `git` command that failed left of the worktree.
    pub worktree_left: Option<WorktreeLeft>,
}

impl From<Caught> for PreflightError {
    fn from(caught: Caught) -> Self {
        Self {
            caught,
            refusal: None,
            remote: None,
            host_request: None,
            worktree_left: None,
        }
    }
}

impl From<AgentStartRefusedError> for PreflightError {
    fn from(refusal: AgentStartRefusedError) -> Self {
        Self {
            refusal: Some(refusal.clone()),
            ..Caught::named(refusal.name(), &refusal.to_string()).into()
        }
    }
}

impl From<StartError> for PreflightError {
    fn from(error: StartError) -> Self {
        Self {
            host_request: error.host_request,
            ..error.error.into()
        }
    }
}

impl From<RemoteError> for PreflightError {
    fn from(error: RemoteError) -> Self {
        Self {
            remote: Some(error.clone()),
            ..caught_remote(&error).into()
        }
    }
}

impl From<SpawnError> for PreflightError {
    fn from(error: SpawnError) -> Self {
        match error {
            SpawnError::Refused(refusal) => refusal.into(),
            SpawnError::TakeBack(error) => (*error).into(),
            other => Caught::named(other.name(), &other.to_string()).into(),
        }
    }
}

/// The error, and the one it was made from, as a report reads them.
#[must_use]
pub fn caught_remote(error: &RemoteError) -> Caught {
    let cause = error.cause.as_deref().map(caught_remote);
    let error = CaughtError {
        name: Some(error.name.clone()),
        message: error.message.clone(),
        code: error.code.clone().map(ErrorCode::Text),
        errno: error.errno,
        ..CaughtError::default()
    };
    Caught::new(
        Facts {
            error,
            ..Facts::default()
        },
        cause,
    )
}

/// `PreflightFailure`
pub struct PreflightFailure<'a> {
    /// What the caller was doing, as a fixed word.
    pub cause: &'a str,
    /// `None` when there is no error, only a start that could not be made.
    pub error: Option<PreflightError>,
    pub agent: Option<&'a str>,
    pub agent_cli_version: Option<&'a str>,
    pub start_path: LaunchStartPath,
    /// The caller has counted it among the starts that failed.
    pub is_already_counted: bool,
}

/// `preflightTagsOf(input)`, without a place.
pub(super) fn preflight_tags_of(
    agent: Option<&str>,
    agent_cli_version: Option<&str>,
    start_path: LaunchStartPath,
) -> Tags {
    let mut tags = Tags::new();
    tags.put("agent", agent_tag(agent));
    tags.put("agent_cli_version", cli_version_tag(agent_cli_version));
    tags.put("start_path", start_path.as_str());
    tags.put("attempt", attempt_of(Some(start_path)));
    tags
}

/// Whether the error is one, or the error it wraps.
fn itself_or_cause(error: &Caught, is_one: impl Fn(&Caught) -> bool) -> bool {
    is_one(error) || error.cause().is_some_and(is_one)
}

fn has_name(error: &Caught, name: &str) -> bool {
    error.error().name.as_deref() == Some(name)
}

/// `isRemoteLinkRefusal(error)`: the link to the host was not up, or the host cannot do it. Neither is a
/// defect.
#[must_use]
pub fn is_remote_link_refusal(error: &Caught) -> bool {
    let is_link_down = |error: &Caught| {
        let codes = [
            UnansweredReason::LinkStopped.code(),
            UnansweredReason::LinkDown.code(),
        ];
        has_name(error, HOST_REQUEST_UNANSWERED_ERROR_NAME)
            && matches!(&error.error().code, Some(ErrorCode::Text(code)) if codes.contains(&code.as_str()))
    };
    itself_or_cause(error, |error| {
        has_name(error, HOST_UNREACHABLE_ERROR_NAME)
            || has_name(error, "UnsupportedOnHostError")
            || is_link_down(error)
    })
}

/// Whether a start that ended before it had a terminal failed for a reason that is no fault of the app.
#[must_use]
pub fn is_expected_before_start(error: &Caught) -> bool {
    is_remote_link_refusal(error)
        || is_plain_setup_script_exit(error)
        || is_xcode_license_refusal(error)
}

/// `isXcodeLicenseRefusal(error)`. The notice of the start shows the words, which name the command.
fn is_xcode_license_refusal(error: &Caught) -> bool {
    let is_refused = |error: &Caught| {
        has_name(error, GitCommandError::NAME)
            && git_cause_of(error) == Some(GitFailureCause::XcodeLicense.as_str())
    };
    itself_or_cause(error, is_refused) || is_timed_run_without_xcode_license(&error.error().message)
}

const SETUP_SCRIPT_ERROR_NAME: &str = "WorktreeSetupScriptError";

/// `isPlainSetupScriptExit(error)`: the project's own script said no.
fn is_plain_setup_script_exit(error: &Caught) -> bool {
    itself_or_cause(error, |error| {
        has_name(error, SETUP_SCRIPT_ERROR_NAME) && error.facts().plain_exit
    })
}

/// `errorShapeTags(error)`
fn put_error_shape(tags: &mut Tags, error: &PreflightError) {
    let caught = &error.caught;
    let Some(name) = &caught.error().name else {
        return;
    };
    if fixed_pattern!(r"^[A-Za-z_$][\w$]{0,63}$").is_match(name) {
        tags.put("error_type", name);
    }
    let code = match &caught.error().code {
        None => String::new(),
        Some(ErrorCode::Text(code)) => code.clone(),
        Some(ErrorCode::Number(code)) => code.to_string(),
    };
    if fixed_pattern!(r"^(?:[A-Z][A-Z0-9_]{0,63}|-?\d{1,10})$").is_match(&code) {
        tags.put("errno", code);
    }
    if let Some(refusal) = &error.refusal {
        tags.put("start_refused_reason", refusal.reason().as_str());
        if let StartRefusal::BatchShimUnresolved {
            detail,
            refused_for,
        } = &refusal.refusal
        {
            put_batch_shim_detail(tags, detail);
            tags.put("batch_shim_refused_for", refused_for.as_str());
        }
    }
    if name == SETUP_SCRIPT_ERROR_NAME {
        put_setup_script(tags, caught.facts());
    }
    put_git_facts(tags, error);
}

/// `setupScriptTags(error)`
fn put_setup_script(tags: &mut Tags, facts: &Facts) {
    if let Some(exit_code) = facts.exit_code.filter(|code| code.get().fract() == 0.0) {
        tags.put("script_exit", exit_code.to_string());
    }
    if let Some(signal) = facts.signal.as_ref()
        && fixed_pattern!("^SIG[A-Z0-9]{1,10}$").is_match(signal)
    {
        tags.put("script_signal", signal);
    }
    if let Some(timed_out) = facts.timed_out {
        tags.put("timed_out", super::yes_no(timed_out));
    }
}

/// `gitFactTags(error)`
fn put_git_facts(tags: &mut Tags, error: &PreflightError) {
    let is_git = |error: &&Caught| has_name(error, GitCommandError::NAME);
    let Some(git) = Some(&error.caught)
        .filter(is_git)
        .or(error.caught.cause().filter(is_git))
    else {
        return;
    };
    let words = [
        ("git_cause", git_cause_of(git)),
        ("git_os_reason", git_os_reason_of(git)),
        ("git_stderr", git_stderr_kind_of(git)),
        ("git_subcommand", git_subcommand_of(git)),
    ];
    for (name, word) in words {
        if let Some(word) = word {
            tags.put(name, word);
        }
    }
    if let Some(exit_code) = git.facts().exit_code.and_then(|code| code.as_i64()) {
        tags.put("git_exit_code", exit_code.to_string());
    }
    if let Some(left) = error.worktree_left {
        tags.put("worktree_left", left.as_str());
    }
}

/// `hostRequestWaitTags(error)`: how long a request to an SSH host waited for nothing.
pub(super) fn host_request_wait_tags(error: &RemoteError) -> Tags {
    let mut tags = Tags::new();
    let Some(wait) = host_request_wait_of(error) else {
        return tags;
    };
    put_method(&mut tags, &wait.method);
    tags.put("ran_for", seconds_bucket(wait.waited_ms));
    if let Some(state) = wait.link_state {
        tags.put("link_state", state.as_str());
    }
    if let Some(gap) = wait.host_gap {
        tags.put("host_gap", gap.as_str());
    }
    if let Some(took) = wait.host_took_request {
        tags.put("host_took_request", took.as_str());
    }
    tags
}

fn put_method(tags: &mut Tags, method: &str) {
    if (1..=40).contains(&method.len()) && method.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        tags.put("host_method", method);
    }
}

const fn count_bucket(count: usize) -> &'static str {
    match count {
        0 => "0",
        1 => "1",
        2..=4 => "2-4",
        _ => "5+",
    }
}

/// What the terminal host's client noted of a request whose time ran out.
struct HostTimeout {
    facts: Arc<TimeoutFacts>,
    main: MainThread,
}

/// How `pty-host` hands its notes of a timeout to a report.
#[must_use]
pub fn describe_timeout(main: MainThread) -> DescribeTimeout {
    Rc::new(move |facts| {
        Rc::new(HostTimeout {
            facts,
            main: main.clone(),
        })
    })
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a wait is far below 2^53 milliseconds"
)]
const fn milliseconds(count: i64) -> f64 {
    count as f64
}

impl start_error::TimeoutFacts for HostTimeout {
    /// `ptyHostRequestTags(error)`
    fn request_tags(&self) -> Tags {
        let mut tags = Tags::new();
        put_method(&mut tags, &self.facts.method);
        let late = late_timer_bucket(milliseconds(self.facts.timer_late_ms));
        tags.put("timer_late", late.as_str());
        if let Some(queue) = self.facts.exec_queue {
            tags.put("exec_queue_at_send", count_bucket(queue.at_send));
            tags.put("exec_queue_at_timeout", count_bucket(queue.at_timeout));
        }
        tags
    }

    /// `settledPtyHostTimeoutTags(error)`: whether an answer still came, and whether the host was held up. Its
    /// line about that arrives a little after the answer.
    fn settled_tags(&self) -> Option<LocalBoxFuture<'static, Tags>> {
        let facts = self.facts.clone();
        let main = self.main.clone();
        let settled = async move {
            let answer = match facts.late_answer.clone() {
                Some(answer) => Some(answer.await),
                None => None,
            };
            main.sleep(HOST_STDERR_SETTLE).await;
            let mut tags = Tags::new();
            if let Some(answer) = answer {
                tags.put("host_answered", answer.outcome.as_str());
                let after = answer
                    .answered_after_ms
                    .map_or("none", |after| seconds_bucket(milliseconds(after)));
                tags.put("host_answered_after", after);
            }
            tags.put(
                "host_held",
                (facts.host_held)().map_or("unknown", super::yes_no),
            );
            tags
        };
        Some(settled.boxed_local())
    }
}

/// `preflightCauseOf(cause, error)`
fn preflight_cause_of<'a>(cause: &'a str, error: Option<&PreflightError>) -> &'a str {
    let Some(error) = error else { return cause };
    if let Some(refusal) = &error.refusal
        && matches!(refusal.refusal, StartRefusal::BatchShimUnresolved { .. })
    {
        return "batch_shim_unresolved";
    }
    match error.host_request {
        Some(HostRequestCause::Timeout(_)) => "host_timeout",
        Some(HostRequestCause::Exited) => "host_exited",
        None => cause,
    }
}

impl LaunchReporter {
    /// `reportPreflightFailure(failure)`
    pub fn report_preflight_failure(&self, failure: PreflightFailure<'_>) {
        let PreflightFailure {
            agent_cli_version,
            start_path,
            is_already_counted,
            error,
            ..
        } = failure;
        let error = error.as_ref();
        let refusal = error.and_then(|error| error.refusal.as_ref());
        let agent = refusal
            .and_then(|refusal| refusal.agent_name.as_deref())
            .or(failure.agent);
        let cause = preflight_cause_of(failure.cause, error);
        let start = format!(
            "[AGENT-LAUNCH] stage=preflight cause={cause} agent={} start_path={}",
            agent_tag(agent),
            start_path.as_str(),
        );
        if let Some(error) = error {
            let caught = &error.caught;
            // The original asks for its class. Only an abort has the name here.
            if has_name(caught, "AbortError") || caught.is_reported() {
                return;
            }
            // Marked in every case below, and where it is reported.
            caught.mark_reported();
        }
        if self.is_shutting_down() {
            tracing::warn!("{start} shutdown=yes");
            return;
        }
        let count = || {
            if !is_already_counted {
                self.count_failed_spawn(agent_tag(agent), cause);
            }
        };
        if refusal.is_some_and(|refusal| matches!(refusal.refusal, StartRefusal::CommandTooLong)) {
            count();
            return;
        }
        let caught = error.map(|error| &error.caught);
        if caught.is_some_and(is_expected_before_start) {
            tracing::warn!("{start} expected=yes");
            count();
            return;
        }

        let mut tags = preflight_tags_of(agent, agent_cli_version, start_path);
        let mut outcome_tags = None;
        if let Some(error) = error {
            put_error_shape(&mut tags, error);
            if let Some(remote) = &error.remote {
                tags.extend(host_request_wait_tags(remote));
            }
            if let Some(HostRequestCause::Timeout(Some(facts))) = &error.host_request {
                tags.extend(facts.request_tags());
                outcome_tags = facts.settled_tags();
            }
        }
        if caught.is_some_and(|error| error.facts().is_user_configuration) {
            count();
        }
        self.report(LaunchFailure {
            // A thrown value that is no error has nothing to send.
            error: caught.filter(|error| error.is_error()).cloned(),
            outcome_tags,
            ..LaunchFailure::new(LaunchStage::Preflight, cause, tags)
        });
    }
}

#[cfg(test)]
mod conversion_tests {
    use kangentic_pty_lifecycle::lifecycle::session_spawn_flow::SpawnError;
    use kangentic_pty_lifecycle::spawn::agent_start_refused::StartRefusal;

    use super::*;

    #[test]
    fn a_failed_start_keeps_what_its_report_is_sorted_by() {
        let unanswered = StartError {
            error: RemoteError::new("the terminal host did not answer"),
            host_request: Some(HostRequestCause::Exited),
            live_refusal: None,
        };
        let error = PreflightError::from(unanswered.clone());
        assert!(matches!(error.host_request, Some(HostRequestCause::Exited)));
        assert!(error.remote.is_some());
        assert!(error.refusal.is_none());

        let taken = PreflightError::from(SpawnError::TakeBack(Box::new(unanswered)));
        assert!(matches!(taken.host_request, Some(HostRequestCause::Exited)));

        let refused =
            PreflightError::from(SpawnError::Refused(StartRefusal::CommandTooLong.into()));
        assert_eq!(
            refused.caught.error().name.as_deref(),
            Some("AgentCommandTooLongError")
        );
        assert!(refused.refusal.is_some());
        assert!(refused.host_request.is_none());

        let ended = PreflightError::from(SpawnError::Ended);
        assert_eq!(
            ended.caught.error().message,
            "The session was ended while it was being spawned"
        );
        assert!(ended.refusal.is_none());
        assert!(ended.remote.is_none());
    }
}
