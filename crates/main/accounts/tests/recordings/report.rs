//! The recordings of `fixtures/record/report.ts`, and the cases of `tests/unit/account-report-scrub.test.ts` and
//! `tests/unit/account-count-problem.test.ts` for what a recording cannot hold: the report itself.

use std::io;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_accounts::error::AccountError;
use kangentic_accounts::folder::FolderError;
use kangentic_accounts::report::{
    ALL_SIGNED_OUT, AccountProblem, AccountProblemCountReason, AccountProblemFacts, AccountReports,
    caught_of, classify_failure_detail, scrub_failure_detail,
};
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure};
use kangentic_agent_launch::accounts::{
    AnyError, EmptyUsageReadError, EmptyUsageReadReason, IdentifyError, PlanCheckError,
    PlanCheckFailure, UnreadableUsageError, UsageReadError,
};
use kangentic_agent_launch::accounts::{IdentityReadError, IdentityReadReason};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::ReportDetails;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use serde_json::{Value, json};

use crate::script::Sent;
use crate::{each_case, lock};

fn facts(value: Value) -> AccountProblemFacts {
    serde_json::from_value(value).unwrap()
}

fn rig() -> (Arc<Sent>, Arc<AccountReports>) {
    let sent = Arc::new(Sent::default());
    let reports = sent.reports_into();
    (sent, reports)
}

/// What one problem of the agent `test-agent` sends.
fn sent_for(
    problem: AccountProblem,
    known: Value,
    error: Option<&Caught>,
    tags: &Tags,
) -> (Caught, ReportDetails) {
    let (sent, reports) = rig();
    reports.problem(problem, "test-agent", facts(known), error, tags);
    let mut all = std::mem::take(&mut *lock(&sent.reports));
    assert_eq!(all.len(), 1);
    all.remove(0)
}

#[test]
fn names_the_levels_and_messages_of_the_original() {
    each_case("account-problem-levels", |case| {
        let levels = [
            AccountProblem::FolderLinkFailed,
            AccountProblem::FolderEntryUserOwned,
            AccountProblem::FolderEntriesKeptAside,
            AccountProblem::FolderChangeReplaced,
            AccountProblem::SpawnAccountUnresolved,
            AccountProblem::SignInNotRecognized,
            AccountProblem::SessionNotSignedIn,
            AccountProblem::TurnFailedAfterMove,
            AccountProblem::ConversationRefused,
            AccountProblem::PlanRefused,
            AccountProblem::UsageReadUnreadable,
            AccountProblem::UsageReadEmpty,
            AccountProblem::IdentityReadFailed,
            AccountProblem::IdentityChanged,
        ]
        .map(|problem| {
            (
                problem.as_str(),
                json!({ "level": problem.level().as_str() }),
            )
        });
        case.assert_returns(&levels.into_iter().collect::<IndexMap<_, _>>());
    });
    each_case("account-reason-levels", |case| {
        let problem = AccountProblem::SpawnAccountUnresolved;
        let (_, details) = sent_for(
            problem,
            json!({ "reason": ALL_SIGNED_OUT }),
            None,
            &Tags::new(),
        );
        let level = details.level.as_str();
        case.assert_returns(&json!({ problem.as_str(): { ALL_SIGNED_OUT: { "level": level } } }));
        assert_eq!(
            details.fingerprint.unwrap(),
            [
                "agent-accounts",
                problem.as_str(),
                "test-agent",
                ALL_SIGNED_OUT,
                level
            ]
        );
        let (_, details) = sent_for(problem, json!({ "status_replaced": 1 }), None, &Tags::new());
        assert_eq!(details.level.as_str(), "error");
        assert_eq!(
            details.fingerprint.unwrap(),
            ["agent-accounts", problem.as_str(), "test-agent"]
        );
    });
    each_case("account-count-messages", |case| {
        let messages = [
            AccountProblemCountReason::RunTimedOutHostNotScheduled,
            AccountProblemCountReason::CacheStalePlanRefused,
            AccountProblemCountReason::CliTooOld,
            AccountProblemCountReason::OutsideSignInWhileAway,
        ]
        .map(|reason| (reason.as_str(), message_of(reason)));
        case.assert_returns(&messages.into_iter().collect::<IndexMap<_, _>>());
    });
}

/// The message a counted problem is sent with, beside its other words.
fn message_of(reason: AccountProblemCountReason) -> Value {
    let (sent, reports) = rig();
    reports.count(AccountProblem::UsageReadEmpty, "test-agent", reason);
    assert!(lock(&sent.reports).is_empty());
    let events = lock(&sent.events);
    let (name, props) = &events[0];
    assert_eq!((name.as_str(), events.len()), ("app_error", 1));
    let props = json!(props);
    for (name, value) in [
        ("source", "agent_accounts"),
        ("reason", reason.as_str()),
        ("account_problem", "usage-read-empty"),
        ("agent", "test-agent"),
        ("platform", "linux"),
    ] {
        assert_eq!(props[name], value);
    }
    props["message"].clone()
}

#[test]
fn reads_reasons_facts_and_tags_as_the_original() {
    each_case("account-problem-reason", |case| {
        // A reason that is no fixed word counts as the same problem with none.
        let (sent, reports) = rig();
        let known = case.argument::<Value>(0);
        for known in [json!({}), known.clone()] {
            reports.problem(
                AccountProblem::UsageReadEmpty,
                "test-agent",
                facts(known),
                None,
                &Tags::new(),
            );
        }
        let is_own = lock(&sent.reports).len() == 2;
        case.assert_returns(&if is_own {
            known["reason"].clone()
        } else {
            json!("")
        });
    });
    each_case("account-sendable-facts", |case| {
        let known = case.argument(0);
        let (_, details) = sent_for(AccountProblem::PlanRefused, known, None, &Tags::new());
        case.assert_returns(&details.contexts["account"]);
        assert!(!details.contexts.contains_key("cause"));
    });
    each_case("account-sendable-tags", |case| {
        let (_, details) = sent_for(
            AccountProblem::PlanRefused,
            json!({}),
            None,
            &case.argument::<Tags>(0),
        );
        let mut tags = details.tags;
        for (name, value) in [
            ("subsystem", "agent_accounts"),
            ("account_problem", "plan-refused"),
            ("agent", "test-agent"),
        ] {
            assert_eq!(tags.shift_remove(name).as_deref(), Some(value));
        }
        case.assert_returns(&tags);
    });
    each_case("classify-failure-detail", |case| {
        case.assert_returns(&classify_failure_detail(&case.argument::<String>(0)));
    });
    each_case("scrub-failure-detail", |case| {
        case.assert_returns(&scrub_failure_detail(&case.argument::<String>(0)));
    });
}

#[test]
fn sends_a_fixed_message_and_only_the_class_of_the_error() {
    let caught = |name: &str, code: Option<&str>| {
        let error = CaughtError {
            name: Some(name.to_owned()),
            message: "link failed for org-name at /home/dev".to_owned(),
            code: code.map(|code| ErrorCode::Text(code.to_owned())),
            ..CaughtError::default()
        };
        Caught::new(
            Facts {
                error,
                ..Facts::default()
            },
            None,
        )
    };
    for (error, cause) in [
        (caught("Error", None), json!({ "name": "Error" })),
        (
            caught("Acme Corp failure", Some("acme corp")),
            json!({ "name": "Error" }),
        ),
        (
            caught("Error", Some("EACCES")),
            json!({ "name": "Error", "errno": "EACCES" }),
        ),
    ] {
        let (sent, details) = sent_for(
            AccountProblem::FolderLinkFailed,
            json!({}),
            Some(&error),
            &Tags::new(),
        );
        assert_eq!(
            sent.error().message,
            "Agent account problem: folder-link-failed (test-agent)"
        );
        assert_eq!(json!(details.contexts["cause"]), cause);
    }
    let own: Tags = [("agent".to_owned(), "another-agent".to_owned())].into();
    let (_, details) = sent_for(AccountProblem::PlanRefused, json!({}), None, &own);
    assert_eq!(details.tags["agent"], "test-agent");
}

#[test]
fn reports_a_problem_of_an_agent_once_until_a_reset() {
    let (sent, reports) = rig();
    let count = || lock(&sent.reports).len();
    let report = |agent: &str, known: Value, error: Option<&Caught>| {
        reports.problem(
            AccountProblem::UsageReadUnreadable,
            agent,
            facts(known),
            error,
            &Tags::new(),
        );
    };
    report("test-agent", json!({ "keys": "a,b" }), None);
    let repeated = Caught::named("Error", "second");
    report("test-agent", json!({ "keys": "c" }), Some(&repeated));
    assert_eq!(count(), 1);
    // Marked all the same, so that what it is thrown into does not report it.
    assert!(repeated.is_reported());
    report("other-agent", json!({}), None);
    assert_eq!(count(), 2);
    reports.reset();
    report("test-agent", json!({}), None);
    assert_eq!(count(), 3);
}

/// The original throws what the disk or the lock threw.
#[test]
fn reads_the_failure_of_a_folder_as_what_failed() {
    let refused = io::Error::from(io::ErrorKind::PermissionDenied);
    let caught = caught_of(&*AnyError::from(FolderError::Disk(refused)));
    assert_eq!(caught.error().name.as_deref(), Some("Error"));
    assert_eq!(
        caught.error().code,
        Some(ErrorCode::Text("EACCES".to_owned()))
    );
    let marked = Caught::named("TypeError", "a defect");
    let again = caught_of(&*AnyError::from(FolderError::Entry(marked.clone().into())));
    assert!(again.is_same(&marked));
}

/// The crate's own error stands around what the original throws as it is.
#[test]
fn reads_an_error_of_the_accounts_as_what_failed() {
    let refused = || io::Error::from(io::ErrorKind::PermissionDenied);
    for error in [
        AccountError::Disk(refused()),
        AccountError::Folder(FolderError::Disk(refused())),
        AccountError::Outside(AccountError::Disk(refused()).into()),
    ] {
        assert_eq!(error.to_string(), refused().to_string());
        let caught = caught_of(&error);
        assert_eq!(
            caught.error().code,
            Some(ErrorCode::Text("EACCES".to_owned()))
        );
    }
    let marked = Caught::named("PlanCheckError", "no answer");
    for error in [
        AccountError::PlanCheck(marked.clone()),
        AccountError::Outside(marked.clone().into()),
    ] {
        assert!(caught_of(&error).is_same(&marked));
    }
}

#[test]
fn reads_the_account_errors_under_the_name_of_the_original() {
    let names = |error: AnyError| {
        let caught = caught_of(&*error);
        let cause = caught.cause().map(|cause| cause.error().message.clone());
        (caught.error().name.clone().unwrap(), cause)
    };
    let no_answer = PlanCheckError {
        cause: Some("timed out".into()),
    };
    assert_eq!(
        names(PlanCheckFailure::NoAnswer(no_answer).into()),
        ("PlanCheckError".to_owned(), Some("timed out".to_owned()))
    );
    let empty = EmptyUsageReadError {
        reason: EmptyUsageReadReason::CacheStale,
        cause: None,
        run_failure: None,
        cache_age: None,
    };
    assert_eq!(
        names(UsageReadError::Empty(empty).into()),
        ("EmptyUsageReadError".to_owned(), None)
    );
    // The same error stays the same one, with its marks.
    let marked = Caught::named("TypeError", "a defect");
    let again = caught_of(&*AnyError::from(IdentifyError::Other(
        marked.clone().into(),
    )));
    assert!(again.is_same(&marked));
}

/// A report names the class of the error, however the adapter wrapped it.
#[test]
fn names_what_a_read_of_an_agent_failed_with() {
    let name = |error: AnyError| caught_of(&*error).error().name.clone().unwrap();
    let unreadable = UnreadableUsageError {
        keys: String::new(),
    };
    assert_eq!(
        name(UsageReadError::Unreadable(unreadable).into()),
        "UnreadableUsageError"
    );
    let marked = Caught::named("TypeError", "a defect");
    let other = UsageReadError::Other(marked.clone().into());
    assert!(caught_of(&other).is_same(&marked));
    let unread = IdentityReadError::new(IdentityReadReason::RunFailed);
    assert_eq!(
        name(IdentifyError::NoAnswer(unread).into()),
        "IdentityReadError"
    );
    let run = ExecError::Failed(Box::new(ExecFailure {
        message: "spawn claude ENOENT".to_owned(),
        code: Some("ENOENT".to_owned()),
        exit_code: None,
        killed: false,
        signal: None,
        stdout: String::new(),
        stderr: String::new(),
        cmd: None,
    }));
    assert_eq!(
        caught_of(&run).error().code,
        Some(ErrorCode::Text("ENOENT".to_owned()))
    );
}
