//! What goes to the developers when an account does not work: fixed words, never a path, an email or an agent's text.

use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::cli_output_shape::CliOutputLengthBucket;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure};
use kangentic_agent_launch::accounts::{
    AnyError, EmptyUsageReadError, IdentifyError, IdentityReadError, PlanCheckError,
    PlanCheckFailure, UnreadableUsageError, UsageReadError,
};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportDetails, ReportLevel,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_config::outside::caught_error;
use kangentic_error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts, error_code_of, error_name_of,
};
use kangentic_git_core::worktree::git_worktree_report;
use kangentic_shared_domain::js;
use serde_json::{Value, json};

use crate::error::AccountError;
use crate::homes::folder::FolderError;
use crate::words::words;

words! {
    /// What went wrong with an account.
    pub enum AccountProblem {
        FolderLinkFailed = "folder-link-failed",
        FolderEntryUserOwned = "folder-entry-user-owned",
        FolderEntriesKeptAside = "folder-entries-kept-aside",
        FolderChangeReplaced = "folder-change-replaced",
        SpawnAccountUnresolved = "spawn-account-unresolved",
        SignInNotRecognized = "sign-in-not-recognized",
        SessionNotSignedIn = "session-not-signed-in",
        TurnFailedAfterMove = "turn-failed-after-move",
        ConversationRefused = "conversation-refused",
        PlanRefused = "plan-refused",
        UsageReadUnreadable = "usage-read-unreadable",
        UsageReadEmpty = "usage-read-empty",
        IdentityReadFailed = "identity-read-failed",
        IdentityChanged = "identity-changed",
    }
}

impl AccountProblem {
    /// A problem that blocks an account is an error, and one that only keeps an older value a warning.
    #[must_use]
    pub const fn level(self) -> ReportLevel {
        match self {
            Self::FolderEntriesKeptAside
            | Self::UsageReadUnreadable
            | Self::UsageReadEmpty
            | Self::IdentityReadFailed
            | Self::IdentityChanged => ReportLevel::Warning,
            _ => ReportLevel::Error,
        }
    }
}

/// What is known about a problem. A `detail` holds an agent's own text, and only its class and length are sent.
pub type AccountProblemFacts = IndexMap<String, Value>;

/// The `reason` of a start that found every account signed out.
pub const ALL_SIGNED_OUT: &str = "all-signed-out";

/// The level of a reason that is reported on its own, apart from the other reasons of its problem.
fn reason_level(problem: AccountProblem, reason: &str) -> Option<ReportLevel> {
    (problem == AccountProblem::SpawnAccountUnresolved && reason == ALL_SIGNED_OUT)
        .then_some(ReportLevel::Warning)
}

static FIXED_REASON: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[a-z][a-z-]{0,31}$", ""));
static TAG_NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[a-z][a-z_]{0,31}$", ""));
static TAG_VALUE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new("^[A-Za-z0-9][A-Za-z0-9._+-]{0,47}$", ""));

fn is_sendable_tag(name: &str, value: &str) -> bool {
    let is_sendable_value = if name == "output_length" {
        [
            CliOutputLengthBucket::Zero,
            CliOutputLengthBucket::Under100,
            CliOutputLengthBucket::Under10K,
            CliOutputLengthBucket::TenKOrMore,
        ]
        .iter()
        .any(|bucket| bucket.as_str() == value)
    } else {
        TAG_VALUE.is_match(value)
    };
    TAG_NAME.is_match(name) && is_sendable_value
}

words! {
    /// What an agent's own error text is about.
    pub enum FailureDetailClass {
        UsageLimit = "usage_limit",
        Auth = "auth",
        Network = "network",
        Server = "server",
        Refused = "refused",
        Empty = "empty",
        Other = "other",
    }
}

static DETAIL_CLASSES: LazyLock<[(JsRegex, FailureDetailClass); 5]> =
    LazyLock::new(|| {
        [
        (
            r"usage limit|rate limit|quota|too many requests|\b429\b|limit reached",
            FailureDetailClass::UsageLimit,
        ),
        (
            r"unauthori[sz]ed|forbidden|\b401\b|\b403\b|log ?in|sign ?in|credential|token|api key",
            FailureDetailClass::Auth,
        ),
        (
            r"network|econn|enotfound|etimedout|timed? ?out|offline|socket|dns",
            FailureDetailClass::Network,
        ),
        (
            r"\b5\d\d\b|overloaded|internal server|service unavailable|bad gateway",
            FailureDetailClass::Server,
        ),
        (r"refus|not allowed|denied|not found", FailureDetailClass::Refused),
    ]
    .map(|(pattern, class)| (JsRegex::new(pattern, ""), class))
    });

#[must_use]
pub fn classify_failure_detail(detail: &str) -> FailureDetailClass {
    let text = detail.to_lowercase();
    if js::trim(&text).is_empty() {
        return FailureDetailClass::Empty;
    }
    DETAIL_CLASSES
        .iter()
        .find(|(pattern, _)| pattern.is_match(&text))
        .map_or(FailureDetailClass::Other, |(_, class)| *class)
}

fn sendable_facts(mut facts: AccountProblemFacts) -> AccountProblemFacts {
    let Some(detail) = facts
        .get("detail")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return facts;
    };
    facts.shift_remove("detail");
    facts.insert(
        "detail_class".to_owned(),
        json!(classify_failure_detail(&detail)),
    );
    facts.insert("detail_length".to_owned(), json!(js::length(&detail)));
    facts
}

words! {
    /// Why a problem is counted and not reported.
    pub enum AccountProblemCountReason {
        RunTimedOutHostNotScheduled = "run_timed_out_host_not_scheduled",
        CacheStalePlanRefused = "cache_stale_plan_refused",
        CliTooOld = "cli_too_old",
        OutsideSignInWhileAway = "outside_sign_in_while_away",
    }
}

impl AccountProblemCountReason {
    const fn message(self) -> &'static str {
        match self {
            Self::RunTimedOutHostNotScheduled => {
                "An agent account read timed out while the OS did not run the pty host"
            }
            Self::CacheStalePlanRefused => {
                "A stale usage read on an account whose plan check found it refused"
            }
            Self::CliTooOld => {
                "A usage read was skipped on an agent CLI too old for the flags it needs"
            }
            Self::OutsideSignInWhileAway => {
                "An agent home took a listed login while the app was away and no Kangentic sign-in ran"
            }
        }
    }
}

/// Reports what goes wrong with accounts, each problem of an agent once a run. The app has one.
pub struct AccountReports {
    reports: Arc<dyn ErrorReports>,
    usage: Arc<dyn UsageEvents>,
    platform: Platform,
    reported: Mutex<HashSet<(AccountProblem, String, String)>>,
    /// `accountsReporter`: what else fails in this crate.
    pub failures: ChokepointReporter,
}

impl fmt::Debug for AccountReports {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountReports")
            .finish_non_exhaustive()
    }
}

impl AccountReports {
    #[must_use]
    pub fn new(
        reports: Arc<dyn ErrorReports>,
        usage: Arc<dyn UsageEvents>,
        platform: Platform,
    ) -> Self {
        Self {
            failures: ChokepointReporter::new("accounts", Arc::clone(&reports)),
            reports,
            usage,
            platform,
            reported: Mutex::default(),
        }
    }

    /// `reportAccountProblem`. The error counts as reported even when this problem was reported before.
    pub fn problem(
        &self,
        problem: AccountProblem,
        agent: &str,
        facts: AccountProblemFacts,
        error: Option<&Caught>,
        tags: &Tags,
    ) {
        if let Some(error) = error {
            error.mark_reported();
        }
        let reason = facts
            .get("reason")
            .and_then(Value::as_str)
            .filter(|reason| FIXED_REASON.is_match(reason))
            .unwrap_or_default()
            .to_owned();
        let own_level = reason_level(problem, &reason);
        let is_first = self
            .reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((problem, agent.to_owned(), reason.clone()));
        if !is_first {
            return;
        }
        tracing::warn!("[ACCOUNTS] {problem} ({agent}) {}", json!(facts));

        let mut sent_tags: Tags = tags
            .iter()
            .filter(|(name, value)| is_sendable_tag(name, value))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        for (name, value) in [
            ("subsystem", "agent_accounts"),
            ("account_problem", problem.as_str()),
            ("agent", agent),
        ] {
            sent_tags.insert(name.to_owned(), value.to_owned());
        }
        let mut contexts = HandledErrorContexts::new();
        contexts.insert("account".to_owned(), sendable_facts(facts));
        if let Some(error) = error.filter(|error| error.is_error()) {
            let mut cause = IndexMap::new();
            cause.insert("name".to_owned(), json!(error_name_of(error.error())));
            if let Some(code) = error_code_of(error.error()) {
                cause.insert("errno".to_owned(), json!(code));
            }
            contexts.insert("cause".to_owned(), cause);
        }
        let mut fingerprint = vec![
            "agent-accounts".to_owned(),
            problem.as_str().to_owned(),
            agent.to_owned(),
        ];
        if let Some(level) = own_level {
            fingerprint.extend([reason, level.as_str().to_owned()]);
        }
        self.reports.report_handled_error(
            &Caught::named(
                "Error",
                &format!("Agent account problem: {problem} ({agent})"),
            ),
            ReportDetails {
                tags: sent_tags,
                contexts,
                fingerprint: Some(fingerprint),
                level: own_level.unwrap_or(problem.level()),
            },
        );
    }

    /// `countAccountProblem`: a problem with a known cause that is none of ours is only counted.
    pub fn count(&self, problem: AccountProblem, agent: &str, reason: AccountProblemCountReason) {
        tracing::info!("[ACCOUNTS] Counting but not reporting {problem} ({agent}): {reason}");
        let props: UmamiProps = [
            ("source", "agent_accounts"),
            ("message", reason.message()),
            ("reason", reason.as_str()),
            ("account_problem", problem.as_str()),
            ("agent", agent),
            ("platform", self.platform.as_str()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), PropValue::from(value)))
        .collect();
        self.usage.track_event("app_error", Some(props));
    }

    /// `resetAccountProblemReports`
    pub fn reset(&self) {
        self.reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.failures.reset();
    }
}

/// The error as a report reads it. One that is a [`Caught`] already stays the same error, with its marks.
///
/// Only the classes below that the original gives a cause have one here, because a report names the cause.
#[must_use]
#[track_caller]
pub fn caught_of(error: &(dyn Error + 'static)) -> Caught {
    if let Some(caught) = error.downcast_ref::<Caught>() {
        return caught.clone();
    }
    match error.downcast_ref::<AccountError>() {
        Some(AccountError::Rows(error)) => return caught_of(error),
        Some(AccountError::Folder(error)) => return caught_of(error),
        Some(AccountError::Disk(error)) => return caught_of(error),
        Some(AccountError::PlanCheck(error)) => return error.clone(),
        Some(AccountError::Outside(error)) => return caught_of(&**error),
        Some(AccountError::NoRows) | None => {}
    }
    match error.downcast_ref::<UsageReadError>() {
        Some(UsageReadError::Unreadable(error)) => return caught_of(error),
        Some(UsageReadError::Empty(error)) => return caught_of(error),
        Some(UsageReadError::Other(error)) => return caught_of(&**error),
        None => {}
    }
    match error.downcast_ref::<IdentifyError>() {
        Some(IdentifyError::NoAnswer(error)) => return caught_of(error),
        Some(IdentifyError::Other(error)) => return caught_of(&**error),
        None => {}
    }
    match error.downcast_ref::<PlanCheckFailure>() {
        Some(PlanCheckFailure::NoAnswer(error)) => return caught_of(error),
        Some(PlanCheckFailure::Other(error)) => return caught_of(&**error),
        None => {}
    }
    match error.downcast_ref::<FolderError>() {
        Some(FolderError::Disk(error)) => return caught_of(error),
        Some(FolderError::Entry(error)) => return caught_of(&**error),
        Some(FolderError::RealHomeUnderTest(_) | FolderError::Overlap(_)) | None => {}
    }
    if error.is::<UnreadableUsageError>() {
        return named("UnreadableUsageError", error, None);
    }
    if let Some(empty) = error.downcast_ref::<EmptyUsageReadError>() {
        return named("EmptyUsageReadError", error, empty.cause.as_ref());
    }
    if let Some(unread) = error.downcast_ref::<IdentityReadError>() {
        return named("IdentityReadError", error, unread.cause.as_ref());
    }
    if let Some(unchecked) = error.downcast_ref::<PlanCheckError>() {
        return named("PlanCheckError", error, unchecked.cause.as_ref());
    }
    if error.is::<ExecError>() || error.is::<ExecFailure>() || error.is::<NodeError>() {
        return git_worktree_report::caught(error);
    }
    let facts = Facts {
        error: caught_error(error),
        ..Facts::default()
    };
    Caught::new(facts, None)
}

#[track_caller]
fn named(name: &str, error: &(dyn Error + 'static), cause: Option<&AnyError>) -> Caught {
    let facts = Facts {
        error: CaughtError {
            name: Some(name.to_owned()),
            message: error.to_string(),
            ..CaughtError::default()
        },
        ..Facts::default()
    };
    Caught::new(facts, cause.map(|cause| caught_of(&**cause)))
}

const DETAIL_LIMIT: usize = 200;

static SCRUBS: LazyLock<[(JsRegex, &'static str); 5]> = LazyLock::new(|| {
    [
        (r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+", "<email>"),
        (
            r#"(?:[A-Za-z]:\\|\/)(?:Users|home)[\\/][^\\/\s"']+"#,
            "<home>",
        ),
        (
            r#"(?<![\w:/<>])(?:[A-Za-z]:\\|\/)[^\\/\s"'<>]+(?:[\\/][^\\/\s"'<>]+)+"#,
            "<path>",
        ),
        (r"[A-Za-z0-9_-]{24,}", "<id>"),
        (r"\s+", " "),
    ]
    .map(|(pattern, replacement)| (JsRegex::new(pattern, ""), replacement))
});

/// An agent's error text for the log, with emails, home folders, paths and long ids cut out.
#[must_use]
pub fn scrub_failure_detail(detail: &str) -> String {
    let scrubbed = SCRUBS
        .iter()
        .fold(detail.to_owned(), |text, (pattern, replacement)| {
            pattern.replace_all(&text, replacement)
        });
    js::first_units(js::trim(&scrubbed), DETAIL_LIMIT).to_owned()
}
