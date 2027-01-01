//! What a start that failed says: in its terminal, in the usage count and in an error report.

use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::client::sanitize_error_message;
use kangentic_analytics::analytics::handled_report::{ReportDetails, ran_for_bucket};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_error_reporting::breadcrumbs::redact_paths;
use kangentic_remote_link::link::host_request_unanswered::{
    UnansweredReason, is_host_no_answer_error, is_host_reply_lost_error,
};
use kangentic_remote_link::protocol::messages::{
    SPAWN_REFUSED_LIVE_CODE, SPAWN_REFUSED_RETIRING_CODE,
};
use serde::Serialize;

use crate::launch_reports::FailureReports;
use crate::spawn::start_error::{HostRequestCause, LiveRefusalOutcome, StartError};

/// `PTY_OUTPUT_NOT_CONNECTED_CODE`, which the terminal host gives a terminal whose output never came.
pub const PTY_OUTPUT_NOT_CONNECTED_CODE: &str = "PTY_OUTPUT_NOT_CONNECTED";

/// `SpawnFailureKind`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpawnFailureKind {
    PosixSpawnp,
    OutputNotConnected,
    RemoteRefusedLive,
    RemoteRefusedRetiring,
    Other,
}

impl SpawnFailureKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::PosixSpawnp => "posix-spawnp",
            Self::OutputNotConnected => "output-not-connected",
            Self::RemoteRefusedLive => "remote-refused-live",
            Self::RemoteRefusedRetiring => "remote-refused-retiring",
            Self::Other => "other",
        }
    }

    /// The name and the text a host's refusal is reported with. The host's own text names a task and a process.
    const fn host_refusal(self) -> Option<FixedError> {
        match self {
            Self::RemoteRefusedLive => Some(FixedError {
                name: "RemoteSpawnRefusedLiveError",
                message: "The host refused the start: the task already has a terminal alive there",
            }),
            Self::RemoteRefusedRetiring => Some(FixedError {
                name: "RemoteSpawnRefusedRetiringError",
                message: "The host refused the start: its program is exiting for the app's own version",
            }),
            _ => None,
        }
    }
}

struct FixedError {
    name: &'static str,
    message: &'static str,
}

/// A request to an SSH host that got no answer.
struct Unanswered {
    cause: &'static str,
    reason: UnansweredReason,
    report: FixedError,
}

const NO_ANSWER: Unanswered = Unanswered {
    cause: "host_no_answer",
    reason: UnansweredReason::NoAnswer,
    report: FixedError {
        name: "RemoteHostNoAnswerError",
        message: "A host request got no answer within its wait",
    },
};

const REPLY_LOST: Unanswered = Unanswered {
    cause: "host_reply_lost",
    reason: UnansweredReason::ReplyLost,
    report: FixedError {
        name: "RemoteHostReplyLostError",
        message: "A host request lost its answer to a drop of the link",
    },
};

/// `REMOTE_LINK_REFUSAL_MESSAGE`
pub const REMOTE_LINK_REFUSAL_MESSAGE: &str = "A remote host link refused the spawn";

/// `SpawnFailureDiagnostic`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnFailureDiagnostic {
    pub kind: SpawnFailureKind,
    pub error_message: String,
    /// What the terminal shows below what was there.
    pub scrollback_suffix: String,
    /// The system's code for the error, or empty.
    pub errno: String,
    /// `None` for a start on an SSH host, whose folders this computer cannot see.
    pub cwd_exists: Option<bool>,
    pub shell_exists: Option<bool>,
}

/// `RemoteSpawnStep`: how far a start on an SSH host came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteSpawnStep {
    Register,
    Spawn,
}

impl RemoteSpawnStep {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Register => "register",
            Self::Spawn => "spawn",
        }
    }
}

const fn exists_tag(exists: Option<bool>) -> &'static str {
    match exists {
        None => "unknown",
        Some(true) => "true",
        Some(false) => "false",
    }
}

/// `diagnoseSpawnFailure(params)`
#[must_use]
pub fn diagnose_spawn_failure(
    error: &StartError,
    shell_exe: &str,
    original_cwd: &str,
    is_remote: bool,
    files: &dyn Files,
) -> SpawnFailureDiagnostic {
    let error = &error.error;
    let code = error.code.as_deref().unwrap_or_default();
    let kind = match code {
        PTY_OUTPUT_NOT_CONNECTED_CODE => SpawnFailureKind::OutputNotConnected,
        SPAWN_REFUSED_LIVE_CODE => SpawnFailureKind::RemoteRefusedLive,
        SPAWN_REFUSED_RETIRING_CODE => SpawnFailureKind::RemoteRefusedRetiring,
        _ if error.message.contains("posix_spawnp") => SpawnFailureKind::PosixSpawnp,
        _ => SpawnFailureKind::Other,
    };
    let errno_text = || {
        error
            .errno
            .map(|errno| errno.to_string())
            .unwrap_or_default()
    };
    let shown = error.message.replace("\r\n", "\n").replace('\n', "\r\n");
    let exists = |path: &str| (!is_remote).then(|| files.exists(path));
    SpawnFailureDiagnostic {
        kind,
        error_message: error.message.clone(),
        scrollback_suffix: format!("\r\n\x1b[1;31mError: {shown}\x1b[0m\r\n"),
        errno: if code.is_empty() {
            errno_text()
        } else {
            code.to_owned()
        },
        cwd_exists: exists(original_cwd),
        shell_exists: exists(shell_exe),
    }
}

/// `recordSpawnFailure(params)`: counts the failure, and reports each cause once in a run.
pub fn record_spawn_failure(
    diagnostic: &SpawnFailureDiagnostic,
    shell_exe: &str,
    launch_tags: Tags,
    remote_step: Option<RemoteSpawnStep>,
    error: &StartError,
    reports: &FailureReports,
) {
    let launches = &reports.launches;
    let is_link_refusal = launches.is_remote_link_refusal(&error.error);
    let shell = match remote_step {
        Some(_) => "host_login".to_owned(),
        None => launches.shell_label(shell_exe),
    };
    let host_refusal = diagnostic.kind.host_refusal();
    let cwd_exists = exists_tag(diagnostic.cwd_exists);
    let shell_exists = exists_tag(diagnostic.shell_exists);
    let message = match &host_refusal {
        _ if is_link_refusal => REMOTE_LINK_REFUSAL_MESSAGE.to_owned(),
        Some(refusal) => refusal.message.to_owned(),
        None => sanitize_error_message(&diagnostic.error_message),
    };
    let props = [
        ("source", "pty_spawn"),
        ("message", &message),
        ("shell", &shell),
        ("cwdExists", cwd_exists),
        ("shellExists", shell_exists),
        ("errno", &diagnostic.errno),
        ("platform", reports.platform.as_str()),
        ("arch", reports.arch),
    ];
    let props = props.map(|(name, value)| (name.to_owned(), value.into()));
    reports
        .usage
        .track_event("app_error", Some(IndexMap::from(props)));
    if is_link_refusal {
        return;
    }

    let host_request = error.host_request.as_ref();
    let unanswered = match remote_step {
        Some(_) if host_request.is_some() => None,
        Some(_) if is_host_no_answer_error(&error.error) => Some(NO_ANSWER),
        Some(_) if is_host_reply_lost_error(&error.error) => Some(REPLY_LOST),
        _ => None,
    };
    let cause = match (host_request, &unanswered) {
        (Some(cause), _) => cause.as_str(),
        (None, Some(unanswered)) => unanswered.cause,
        (None, None) => diagnostic.kind.as_str(),
    };
    let mut tags = launch_tags;
    let mut tag = |name: &str, value: &str| tags.insert(name.to_owned(), value.to_owned());
    tag("shell", &shell);
    let errno = Some(diagnostic.errno.as_str()).filter(|errno| !errno.is_empty());
    tag("errno", errno.unwrap_or("none"));
    tag("shellExists", shell_exists);
    tag("cwdExists", cwd_exists);
    if let Some(step) = remote_step {
        tag("remote_step", step.as_str());
    }
    if let Some(HostRequestCause::Timeout(Some(facts))) = host_request {
        tags.extend(facts.request_tags());
    }
    if let Some(unanswered) = &unanswered {
        tags.extend(launches.host_request_wait_tags(&error.error));
        tags.insert("errno".to_owned(), unanswered.reason.code().to_owned());
    }
    if diagnostic.kind == SpawnFailureKind::RemoteRefusedLive {
        let refusal = error.live_refusal.as_ref();
        let outcome = refusal.map_or(LiveRefusalOutcome::NotSettled, |refusal| refusal.outcome);
        tags.insert("live_refusal".to_owned(), outcome.as_str().to_owned());
        if let Some(refusal) = refusal {
            let ran_for = ran_for_bucket(refusal.ran_for_ms).as_str();
            tags.insert("ran_for".to_owned(), ran_for.to_owned());
            if let Some(old_kill) = refusal.old_kill {
                tags.insert("old_kill".to_owned(), old_kill.as_str().to_owned());
            }
        }
    }
    let Some(tags) = launches.claim_spawn_report(cause, tags) else {
        return;
    };

    let fixed = host_refusal.or(unanswered.map(|unanswered| unanswered.report));
    if let Some(fixed) = fixed {
        send(reports, fixed.name, fixed.message, tags);
        return;
    }
    let message = sanitize_error_message(&redact_paths(&diagnostic.error_message));
    let Some(host_request) = host_request else {
        let name = match diagnostic.kind {
            SpawnFailureKind::OutputNotConnected => "PtyOutputNotConnectedError",
            _ => "Error",
        };
        send(reports, name, &message, tags);
        return;
    };
    let (name, settled) = match host_request {
        HostRequestCause::Timeout(facts) => (
            "PtyHostTimeoutError",
            facts.as_ref().and_then(|facts| facts.settled_tags()),
        ),
        HostRequestCause::Exited => ("PtyHostExitedError", None),
    };
    let to = reports.clone();
    let send_settled = move |settled: Tags| {
        let mut tags = tags;
        tags.extend(settled);
        send(&to, name, &message, tags);
    };
    launches.send_at_outcome(settled, Box::new(send_settled));
}

fn send(reports: &FailureReports, name: &str, message: &str, tags: Tags) {
    let details = ReportDetails {
        tags,
        ..ReportDetails::default()
    };
    reports
        .errors
        .report_handled_error(&Caught::named(name, message), details);
}

#[cfg(test)]
mod tests {
    use crate::testing::disk::MemoryDisk;
    use crate::testing::failures::Failure;

    use super::*;

    #[test]
    fn diagnoses_a_failure_as_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "spawn-failure-diagnosis")
        {
            let error = case.argument::<Failure>(0).start_error();
            let is_remote = case.argument::<Option<bool>>(1) == Some(true);
            let files = MemoryDisk::new(case.files());
            case.assert_returns(&diagnose_spawn_failure(
                &error, "/bin/sh", "/project", is_remote, &files,
            ));
        }
    }
}
