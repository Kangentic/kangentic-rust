//! Reports of errors the app caught and got over: which are worth one, and what it says.
//!
//! A report never has an error's message in it, which can hold a path or a user's text. It has the error's
//! class, its frames, and tags of fixed words.

use std::collections::HashMap;
use std::panic::Location;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

use kangentic_error_reporting::handled_error_copy::{
    CaughtError, ErrorCode, HandledErrorContexts, errno_tag_of, error_code_of, error_name_of,
    frames_of, is_runtime_defect, path_free_copy, syscall_of,
};

use super::caught::{Caught, Facts, frame};
use super::run_state::Tags;
use crate::js;
use crate::words::words;

words! {
    /// How much a report matters.
    #[derive(Default)]
    ReportLevel {
        #[default]
        Error = "error",
        /// The user saw nothing of it.
        Warning = "warning",
    }
}

/// What goes with an error into a report.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReportDetails {
    pub tags: Tags,
    /// Where text and numbers go that are no fixed word.
    pub contexts: HandledErrorContexts,
    /// What the report is grouped by, in place of its stack.
    pub fingerprint: Option<Vec<String>>,
    pub level: ReportLevel,
}

/// Where a report goes: [`ErrorReporting`](super::error_reporting::ErrorReporting).
pub trait ErrorReports: Send + Sync {
    /// Whether the report was sent.
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool;
    /// `isShuttingDown()`. What fails while the app quits is expected.
    fn is_shutting_down(&self) -> bool;
}

/// How many different failures one reporter reports in a run.
pub const DEFAULT_CHOKEPOINT_KEY_CAP: usize = 25;

/// The errors that are an answer, not a defect.
pub const EXPECTED_FAILURE_NAMES: [&str; 38] = [
    "WorkflowRequestError",
    "StaleWorkflowRevisionError",
    "CommandTerminalStartError",
    "CommandTerminalSlotTakenError",
    "AgentCwdMissingError",
    "AgentCommandTooLongError",
    "PlanCheckError",
    "AutomationRetryableError",
    "AutomationPermanentError",
    "AutomationTimeoutError",
    "GhUnavailableError",
    "GhTransientError",
    "AzUnavailableError",
    "AzTransientError",
    "AsanaError",
    "LinearError",
    "TrelloError",
    "JiraRefreshUnavailableError",
    "PRResolverUnavailableError",
    "PRResolverTransientError",
    "HostUnreachableError",
    "HostRequestUnansweredError",
    "UnsupportedOnHostError",
    "RemoteGitUnavailableError",
    "HostTransferError",
    "RelayDialError",
    "RetrievalUnavailableError",
    "HostUnavailableError",
    "PtyHostTimeoutError",
    "PtyHostExitedError",
    "ModelLoadError",
    "ModelDownloadError",
    "ModelDownloadUnavailableError",
    "GuestBusyError",
    "KeyboardFocusNotInGuestError",
    "PageNotAnsweringError",
    "NavigationRefusedByPageError",
    // `isAbortError` as well, because an abort is always called this.
    "AbortError",
];

pub const NETWORK_ERRNOS: [&str; 22] = [
    "ECONNRESET",
    "ECONNREFUSED",
    "ECONNABORTED",
    "ENOTFOUND",
    "ETIMEDOUT",
    "EPIPE",
    "EAI_AGAIN",
    "ENETUNREACH",
    "ENETDOWN",
    "EHOSTUNREACH",
    "EHOSTDOWN",
    "EADDRNOTAVAIL",
    "ENETRESET",
    "ESHUTDOWN",
    "EPROTO",
    "UND_ERR_CONNECT_TIMEOUT",
    "UND_ERR_SOCKET",
    "UND_ERR_HEADERS_TIMEOUT",
    "UND_ERR_BODY_TIMEOUT",
    "CERT_HAS_EXPIRED",
    "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
    "SELF_SIGNED_CERT_IN_CHAIN",
];

/// What Chromium calls a network that failed. Its error has no code, only `net::` and one of these.
pub const CHROMIUM_NETWORK_CODES: [&str; 41] = [
    "ERR_NETWORK_CHANGED",
    "ERR_NETWORK_IO_SUSPENDED",
    "ERR_NETWORK_ACCESS_DENIED",
    "ERR_INTERNET_DISCONNECTED",
    "ERR_ADDRESS_UNREACHABLE",
    "ERR_NAME_NOT_RESOLVED",
    "ERR_NAME_RESOLUTION_FAILED",
    "ERR_DNS_TIMED_OUT",
    "ERR_DNS_SERVER_FAILURE",
    "ERR_DNS_REFUSED",
    "ERR_DNS_MALFORMED_RESPONSE",
    "ERR_TIMED_OUT",
    "ERR_CONNECTION_TIMED_OUT",
    "ERR_CONNECTION_CLOSED",
    "ERR_CONNECTION_RESET",
    "ERR_CONNECTION_REFUSED",
    "ERR_CONNECTION_ABORTED",
    "ERR_CONNECTION_FAILED",
    "ERR_SOCKET_NOT_CONNECTED",
    "ERR_EMPTY_RESPONSE",
    "ERR_INCOMPLETE_CHUNKED_ENCODING",
    "ERR_CONTENT_LENGTH_MISMATCH",
    "ERR_HTTP2_PING_FAILED",
    "ERR_HTTP2_PROTOCOL_ERROR",
    "ERR_QUIC_PROTOCOL_ERROR",
    "ERR_QUIC_HANDSHAKE_FAILED",
    "ERR_TUNNEL_CONNECTION_FAILED",
    "ERR_PROXY_CONNECTION_FAILED",
    "ERR_PROXY_AUTH_UNSUPPORTED",
    "ERR_PROXY_AUTH_REQUESTED",
    "ERR_PROXY_CERTIFICATE_INVALID",
    "ERR_MANDATORY_PROXY_CONFIGURATION_FAILED",
    "ERR_SOCKS_CONNECTION_FAILED",
    "ERR_SOCKS_CONNECTION_HOST_UNREACHABLE",
    "ERR_SSL_PROTOCOL_ERROR",
    "ERR_SSL_VERSION_OR_CIPHER_MISMATCH",
    "ERR_CERT_COMMON_NAME_INVALID",
    "ERR_CERT_DATE_INVALID",
    "ERR_CERT_AUTHORITY_INVALID",
    "ERR_CERT_REVOKED",
    "ERR_CERT_INVALID",
];

/// The largest whole number a JavaScript number holds exactly.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Whether an error is a mistake in the code, or the computer's refusal, and no answer meant for the user.
#[must_use]
pub fn is_defect_or_environment_failure(error: &Caught) -> bool {
    is_runtime_defect(error.error()) || error_code_of(error.error()).is_some()
}

/// The first fixed word the error has, or else the one it wraps.
fn word_of<'a>(
    error: &'a Caught,
    read: impl Fn(&'a Facts) -> &'a Option<String>,
    is_word: fn(&str) -> bool,
) -> Option<&'a str> {
    error.with_cause().find_map(|candidate| {
        read(candidate.facts())
            .as_deref()
            .filter(|word| is_word(word))
    })
}

fn is_git_cause(word: &str) -> bool {
    (1..=40).contains(&word.len())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
}

/// Why git refused: `ref_lock`, `missing_object` and so on.
#[must_use]
pub fn git_cause_of(error: &Caught) -> Option<&str> {
    word_of(error, |facts| &facts.git_cause, is_git_cause)
}

/// What the system said to a git command that failed.
#[must_use]
pub fn git_os_reason_of(error: &Caught) -> Option<&str> {
    let mut candidates = error.with_cause().map(Caught::facts);
    candidates.find_map(|facts| {
        facts
            .git_cause
            .as_deref()
            .filter(|cause| is_git_cause(cause))?;
        facts
            .os_reason
            .as_deref()
            .filter(|reason| is_git_cause(reason))
    })
}

/// What kind of text a failed git wrote as an error.
#[must_use]
pub fn git_stderr_kind_of(error: &Caught) -> Option<&str> {
    word_of(
        error,
        |facts| &facts.stderr_kind,
        |word| matches!(word, "empty" | "fatal_line" | "error_line" | "other_text"),
    )
}

#[must_use]
pub fn git_subcommand_of(error: &Caught) -> Option<&str> {
    word_of(
        error,
        |facts| &facts.git_subcommand,
        |word| {
            word.len() <= 31
                && word.starts_with(|first: char| first.is_ascii_lowercase())
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
        },
    )
}

#[must_use]
pub fn git_binary_of(error: &Caught) -> Option<&str> {
    word_of(
        error,
        |facts| &facts.git_binary,
        |word| matches!(word, "exe" | "script_shim" | "other"),
    )
}

/// The code of an Azure DevOps server's refusal.
#[must_use]
pub fn az_server_code_of(error: &Caught) -> Option<&str> {
    word_of(
        error,
        |facts| &facts.az_server_code,
        |word| {
            let digits = word.strip_prefix("TF").or_else(|| word.strip_prefix("VS"));
            word == "none"
                || digits.is_some_and(|digits| {
                    matches!(digits.len(), 5 | 6)
                        && digits.bytes().all(|digit| digit.is_ascii_digit())
                })
        },
    )
}

fn is_signal_name(signal: &str) -> bool {
    signal.strip_prefix("SIG").is_some_and(|name| {
        (2..=10).contains(&name.len())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    })
}

/// How a program the app ran ended.
#[must_use]
pub fn process_exit_tags_of(error: &Caught) -> Tags {
    let mut tags = Tags::new();
    let mut add = |name: &str, value: Option<String>| {
        if let Some(value) = value {
            tags.entry(name.to_owned()).or_insert(value);
        }
    };
    for facts in error.with_cause().map(Caught::facts) {
        let code = match (&facts.error.code, facts.killed) {
            (Some(ErrorCode::Number(code)), Some(_)) => Some(*code),
            _ => None,
        };
        let is_whole = |code: f64| code.fract() == 0.0 && code.abs() <= MAX_SAFE_INTEGER;
        let exit_code = facts.exit_code.or(code).filter(|code| is_whole(code.get()));
        add("exit_code", exit_code.map(|code| code.to_string()));
        let signal = facts.signal.clone().filter(|signal| is_signal_name(signal));
        add("exit_signal", signal);
        add(
            "timed_out",
            facts.timed_out.map(|timed_out| timed_out.to_string()),
        );
    }
    tags
}

/// What the error wraps.
#[must_use]
pub fn cause_tags_of(error: &Caught) -> Tags {
    let mut tags = Tags::new();
    if let Some(cause) = error.cause().map(Caught::error) {
        tags.insert("cause_name".to_owned(), error_name_of(cause).to_owned());
        if let Some(errno) = errno_tag_of(cause) {
            tags.insert("cause_errno".to_owned(), errno);
        }
    }
    tags
}

/// How a paste into a terminal failed.
#[must_use]
pub fn paste_facts_of(error: &Caught) -> Tags {
    let code_of = |candidate: &Caught| match &candidate.error().code {
        Some(ErrorCode::Text(code)) if candidate.has_name("PasteSubmitError") => matches!(
            code.as_str(),
            "aborted" | "timeout" | "no-submission-evidence" | "held"
        )
        .then(|| code.clone()),
        _ => None,
    };
    let mut tags = Tags::new();
    let mut candidates = error.with_cause();
    let found =
        candidates.find_map(|candidate| Some((code_of(candidate)?, &candidate.facts().paste)));
    let Some((code, paste)) = found else {
        return tags;
    };
    tags.insert("paste_code".to_owned(), code);
    let Some(paste) = paste else {
        return tags;
    };
    let reason = paste.reason.as_deref();
    let reason = reason.filter(|reason| matches!(*reason, "paste-mode-off" | "no-signal"));
    let flag = |flag: Option<bool>| flag.map(|flag| if flag { "true" } else { "false" });
    let bucket = |bucket: &'_ Option<String>| -> Option<&'static str> {
        ["0", "1-9", "10-49", "50+"]
            .into_iter()
            .find(|known| bucket.as_deref() == Some(known))
    };
    for (name, word) in [
        ("paste_reason", reason),
        (
            "paste_first_window_data",
            flag(paste.first_window_takes_data),
        ),
        ("paste_retried", flag(paste.retried)),
        ("paste_mode_off", flag(paste.paste_mode_off)),
        ("paste_settle_output", flag(paste.settle_output)),
        ("paste_first_bytes", bucket(&paste.first_window_bytes)),
        ("paste_retry_bytes", bucket(&paste.retry_window_bytes)),
    ] {
        if let Some(word) = word {
            tags.insert(name.to_owned(), word.to_owned());
        }
    }
    tags
}

/// Whether the network failed, and not the app.
#[must_use]
pub fn is_network_failure(error: &Caught) -> bool {
    let code = error_code_of(error.error());
    if code.is_some_and(|code| NETWORK_ERRNOS.contains(&code) || code.starts_with("ERR_STREAM_")) {
        return true;
    }
    let message = error.error().message.as_str();
    if error.has_name("TypeError") && message == "fetch failed" {
        return error.cause().is_none_or(is_network_failure);
    }
    code.is_none()
        && error.has_name("Error")
        && message
            .strip_prefix("net::")
            .is_some_and(|code| CHROMIUM_NETWORK_CODES.contains(&code))
}

/// Whether nothing is wrong with the app, and it only refused, gave up, or lost its network.
#[must_use]
pub fn is_expected_failure(error: &Caught, is_shutting_down: bool) -> bool {
    is_shutting_down || error.with_cause().any(is_expected_by_itself)
}

fn is_expected_by_itself(error: &Caught) -> bool {
    let facts = error.facts();
    let name = facts.error.name.as_deref();
    facts.is_user_configuration
        || name.is_some_and(|name| EXPECTED_FAILURE_NAMES.contains(&name))
        || matches!(
            facts.git_cause.as_deref(),
            Some("dubious_ownership" | "xcode_license")
        )
        || (name == Some("WorktreeSetupScriptError") && facts.plain_exit)
        || is_network_failure(error)
}

/// Whether the computer refused, which says nothing about the code that asked.
#[must_use]
pub fn is_environment_failure(error: &Caught) -> bool {
    error_code_of(error.error()).is_some_and(|code| {
        let errno = code.strip_prefix('E').is_some_and(|rest| {
            rest.len() >= 2
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        });
        errno || code == "UNKNOWN" || code.starts_with("SQLITE_")
    })
}

/// What to group a report by. `None` leaves it to the stack.
#[must_use]
pub fn fingerprint_of(error: &Caught, level: ReportLevel) -> Option<Vec<String>> {
    let caught = error.error();
    let mut fingerprint = if is_environment_failure(error) {
        let code = error_code_of(caught).unwrap_or("none");
        vec!["handled-env", error_name_of(caught), code]
    } else if level == ReportLevel::Warning {
        vec!["{{ default }}"]
    } else {
        return None;
    };
    if level == ReportLevel::Warning {
        fingerprint.push("warning");
    }
    Some(fingerprint.into_iter().map(str::to_owned).collect())
}

/// Where the error was made.
#[must_use]
pub fn first_frame_of(error: &Caught) -> &str {
    let stack = error.error().stack.as_deref().filter(|_| error.is_error());
    let mut lines = frames_of(stack).split('\n').map(js::trim);
    lines.find(|line| !line.is_empty()).unwrap_or_default()
}

/// Reports one error, with tags for all that is known of it. `details` wins over what is read off the
/// error itself, but not over the source, the names and the codes.
#[track_caller]
pub fn send_handled_failure(
    reports: &dyn ErrorReports,
    source: &str,
    error: &Caught,
    details: ReportDetails,
) -> bool {
    let caught = error.error();
    let mut tags = process_exit_tags_of(error);
    tags.extend(cause_tags_of(error));
    tags.extend(details.tags);
    let errno = errno_tag_of(caught);
    for (name, value) in [
        ("source", Some(source)),
        ("error_name", Some(error_name_of(caught))),
        ("errno", errno.as_deref()),
        ("syscall", syscall_of(caught)),
        ("git_cause", git_cause_of(error)),
        ("git_os_reason", git_os_reason_of(error)),
        ("git_stderr", git_stderr_kind_of(error)),
        ("git_subcommand", git_subcommand_of(error)),
        ("git_binary", git_binary_of(error)),
        ("az_server_code", az_server_code_of(error)),
    ] {
        if let Some(value) = value {
            tags.insert(name.to_owned(), value.to_owned());
        }
    }
    tags.extend(paste_facts_of(error));
    error.mark_reported();
    let copy = path_free_copy(source, caught, &frame(Location::caller()));
    let copy = CaughtError {
        name: Some(copy.name),
        message: copy.message,
        stack: Some(copy.stack),
        ..CaughtError::default()
    };
    let copy = Facts {
        error: copy,
        ..Facts::default()
    };
    let details = ReportDetails {
        tags,
        contexts: details.contexts,
        fingerprint: details
            .fingerprint
            .or_else(|| fingerprint_of(error, details.level)),
        level: details.level,
    };
    let sent = reports.report_handled_error(&Caught::new(copy, None), details);
    if sent {
        error.mark_sent();
    }
    sent
}

words! {
    /// How long something ran before it failed.
    RanForBucket {
        UnderOneSecond = "<1s",
        OneToFiveSeconds = "1-5s",
        FiveToThirtySeconds = "5-30s",
        ThirtySecondsUp = "30s+",
    }
}

#[must_use]
pub const fn ran_for_bucket(elapsed_ms: i64) -> RanForBucket {
    match elapsed_ms {
        ..1_000 => RanForBucket::UnderOneSecond,
        1_000..5_000 => RanForBucket::OneToFiveSeconds,
        5_000..30_000 => RanForBucket::FiveToThirtySeconds,
        _ => RanForBucket::ThirtySecondsUp,
    }
}

/// What goes with an error into the report of a [`ChokepointReporter`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChokepointDetails {
    /// Two errors with other tags are two failures.
    pub tags: Tags,
    /// Sent, but no reason to report the same failure again.
    pub detail_tags: Tags,
    /// Ids to find the same event elsewhere by. No reason to report again either.
    pub correlation_tags: Tags,
    pub contexts: HandledErrorContexts,
    pub fingerprint: Option<Vec<String>>,
    pub level: ReportLevel,
}

/// Which errors one place reports.
type ShouldReport = dyn Fn(&Caught) -> bool + Send + Sync;

/// Reports what fails at one place that much of the app goes through, each failure once a run.
pub struct ChokepointReporter {
    source: &'static str,
    cap: usize,
    should_report: Option<Box<ShouldReport>>,
    reports: Arc<dyn ErrorReports>,
    /// The failures reported so far.
    reported: Mutex<HashMap<String, Arc<FirstReport>>>,
}

/// The one report of a failure.
struct FirstReport {
    reporting_thread: ThreadId,
    /// Whether it was sent. Locked while it is on its way, so that a repeat waits for the answer.
    was_sent: Mutex<bool>,
}

impl FirstReport {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            reporting_thread: std::thread::current().id(),
            was_sent: Mutex::new(false),
        })
    }

    /// A repeat from inside the send itself cannot wait for it, and counts as not sent.
    fn was_sent(&self) -> bool {
        if self.reporting_thread == std::thread::current().id() {
            self.was_sent.try_lock().is_ok_and(|was_sent| *was_sent)
        } else {
            *self.was_sent.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }
}

impl ChokepointReporter {
    #[must_use]
    pub fn new(source: &'static str, reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            source,
            cap: DEFAULT_CHOKEPOINT_KEY_CAP,
            should_report: None,
            reports,
            reported: Mutex::default(),
        }
    }

    #[must_use]
    pub fn with_cap(mut self, cap: usize) -> Self {
        self.cap = cap;
        self
    }

    /// Reports only the errors this holds for.
    #[must_use]
    pub fn only(mut self, should_report: impl Fn(&Caught) -> bool + Send + Sync + 'static) -> Self {
        self.should_report = Some(Box::new(should_report));
        self
    }

    fn key(error: &Caught, tags: &Tags) -> String {
        let tags: Vec<String> = tags
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let paste = paste_facts_of(error);
        let paste = |name: &str| paste.get(name).map_or("", String::as_str);
        let caught = error.error();
        [
            tags.join(",").as_str(),
            error_name_of(caught),
            error_code_of(caught).unwrap_or_default(),
            git_cause_of(error).unwrap_or_default(),
            git_subcommand_of(error).unwrap_or_default(),
            git_binary_of(error).unwrap_or_default(),
            az_server_code_of(error).unwrap_or_default(),
            &format!("{},{}", paste("paste_code"), paste("paste_reason")),
            first_frame_of(error),
        ]
        .join("|")
    }

    /// Whether this was a failure not reported before. That holds too when reporting is off.
    #[track_caller]
    pub fn report(&self, error: &Caught, details: ChokepointDetails) -> bool {
        if is_expected_failure(error, self.reports.is_shutting_down()) || error.is_reported() {
            return false;
        }
        if self
            .should_report
            .as_ref()
            .is_some_and(|holds_for| !holds_for(error))
        {
            return false;
        }
        let key = Self::key(error, &details.tags);
        let report = FirstReport::new();
        let mut was_sent = report
            .was_sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        {
            let mut reported = self.reported();
            if let Some(first) = reported.get(&key).map(Arc::clone) {
                drop(reported);
                error.mark_reported();
                if first.was_sent() {
                    error.mark_sent();
                }
                return false;
            }
            if reported.len() >= self.cap {
                return false;
            }
            reported.insert(key, Arc::clone(&report));
        }
        let mut tags = details.correlation_tags;
        tags.extend(details.detail_tags);
        tags.extend(details.tags);
        let details = ReportDetails {
            tags,
            contexts: details.contexts,
            fingerprint: details.fingerprint,
            level: details.level,
        };
        *was_sent = send_handled_failure(&*self.reports, self.source, error, details);
        true
    }

    fn reported(&self) -> MutexGuard<'_, HashMap<String, Arc<FirstReport>>> {
        self.reported.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets what was reported.
    pub fn reset(&self) {
        self.reported().clear();
    }
}
