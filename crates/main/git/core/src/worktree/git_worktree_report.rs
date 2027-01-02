//! `git-worktree-report.ts`: who hears of a failure of git's that nobody is shown.
//! [`crate::Git::worktree_reporter`] is `gitWorktreeReporter`.
//!
//! The original reads whatever fields a caught error has. [`caught`] says what this crate's errors have.

use std::error::Error;

use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ReportLevel,
};
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_types::Number;

use crate::error::{GitDirectoryMissingError, as_a, peel};
use crate::process::git_client::{GitNotOnPathError, GitRunError};
use crate::process::git_command_error::GitCommandError;
use crate::process::remote_git::RemoteGitUnavailableError;
use crate::process::spawn_with_abort::SpawnFailure;
use crate::worktree::worktree_errors::{
    GitUserStateError, ProjectFolderMissingError, StaleWorktreeDirectoryError,
    WorktreeCopyLimitError, WorktreeSetupScriptError, is_users_to_fix,
};

/// The source of [`crate::Git::worktree_reporter`].
pub(crate) const GIT_WORKTREE_SOURCE: &str = "git_worktree";

/// Reports an error with tags of fixed words, never a path or a title. Whether it was a new failure.
#[track_caller]
pub fn report(
    reporter: &ChokepointReporter,
    error: &(dyn Error + 'static),
    tags: &[(&'static str, &'static str)],
    level: ReportLevel,
) -> bool {
    let tags = tags
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let details = ChokepointDetails {
        tags,
        level,
        ..ChokepointDetails::default()
    };
    reporter.report(&caught(error), details)
}

/// An error of this crate as the reports read it, with what caused it.
#[must_use]
#[track_caller]
pub fn caught(error: &(dyn Error + 'static)) -> Caught {
    let error = peel(error);
    let cause = error.source().map(caught);
    Caught::new(facts_of(error), cause)
}

/// The fields the original's error object has.
pub(crate) fn facts_of(error: &(dyn Error + 'static)) -> Facts {
    let mut facts = known_facts(error);
    facts.error.name = Some(name_of(error).to_owned());
    facts.error.message = error.to_string();
    facts.is_user_configuration = is_users_to_fix(error);
    facts
}

/// `error.code`, when it is a text.
pub(crate) fn code_of_error(error: &(dyn Error + 'static)) -> Option<String> {
    match facts_of(error).error.code {
        Some(ErrorCode::Text(code)) => Some(code),
        _ => None,
    }
}

fn name_of(error: &(dyn Error + 'static)) -> &'static str {
    macro_rules! first_named {
        ($($class:ty),+) => {
            $(if as_a::<$class>(error).is_some() { return <$class>::NAME; })+
        };
    }
    first_named!(
        GitCommandError,
        GitDirectoryMissingError,
        GitNotOnPathError,
        GitUserStateError,
        ProjectFolderMissingError,
        RemoteGitUnavailableError,
        StaleWorktreeDirectoryError,
        WorktreeCopyLimitError,
        WorktreeSetupScriptError
    );
    if is_abort_error(peel(error)) {
        return "AbortError";
    }
    let run = as_a::<GitRunError>(error).map(|run| &run.error);
    match run.or_else(|| as_a::<ExecError>(error)) {
        Some(ExecError::HostTimeout { .. }) => "PtyHostTimeoutError",
        Some(ExecError::HostExited(_)) => "PtyHostExitedError",
        _ => "Error",
    }
}

fn known_facts(error: &(dyn Error + 'static)) -> Facts {
    if let Some(error) = as_a::<GitCommandError>(error) {
        return Facts {
            git_cause: Some(error.git_cause.to_string()),
            os_reason: Some(error.os_reason.to_string()),
            stderr_kind: Some(error.stderr_kind.to_string()),
            git_subcommand: Some(error.git_subcommand.to_string()),
            exit_code: Some(error.exit_code.into()),
            ..Facts::default()
        };
    }
    if let Some(run) = as_a::<GitRunError>(error) {
        return Facts {
            git_binary: run.git_binary.map(|kind| kind.to_string()),
            ..facts_of_run(&run.error)
        };
    }
    if let Some(run) = as_a::<ExecError>(error) {
        return facts_of_run(run);
    }
    if let Some(failure) = as_a::<ExecFailure>(error) {
        return facts_of_failure(failure);
    }
    if as_a::<GitNotOnPathError>(error).is_some() {
        return with_code(GitNotOnPathError::CODE);
    }
    if let Some(failure) = as_a::<SpawnFailure>(error) {
        return Facts {
            exit_code: failure.exit_code.map(Number::from),
            signal: failure.signal.clone(),
            timed_out: failure.timed_out,
            ..failure.code.as_deref().map(with_code).unwrap_or_default()
        };
    }
    if let Some(error) = as_a::<WorktreeSetupScriptError>(error) {
        return Facts {
            error: CaughtError {
                code: error.end.code.clone(),
                ..CaughtError::default()
            },
            exit_code: error.end.exit_code.map(Number::from),
            signal: error.end.signal.clone(),
            timed_out: error.end.timed_out,
            plain_exit: error.plain_exit,
            ..Facts::default()
        };
    }
    if let Some(error) = as_a::<NodeError>(error) {
        let mut facts = error.code.as_deref().map(with_code).unwrap_or_default();
        facts.error.errno = error.code.as_deref().and_then(unnamed_errno_in);
        facts.error.syscall = syscall_in(&error.message).map(str::to_owned);
        return facts;
    }
    Facts::default()
}

fn facts_of_run(error: &ExecError) -> Facts {
    match error {
        ExecError::Failed(failure) => facts_of_failure(failure),
        _ => Facts::default(),
    }
}

fn facts_of_failure(failure: &ExecFailure) -> Facts {
    let exit_code = failure.exit_code.map(|code| ErrorCode::Number(code.into()));
    Facts {
        error: CaughtError {
            code: failure.code.clone().map(ErrorCode::Text).or(exit_code),
            ..CaughtError::default()
        },
        killed: Some(failure.killed),
        signal: failure.signal.clone(),
        ..Facts::default()
    }
}

fn with_code(code: &str) -> Facts {
    Facts {
        error: CaughtError {
            code: Some(ErrorCode::Text(code.to_owned())),
            ..CaughtError::default()
        },
        ..Facts::default()
    }
}

/// The `errno` of an error the system has no name for, which is -102 for `Unknown system error -102`. Node sets
/// it on every error, and the reports read it only on these.
fn unnamed_errno_in(code: &str) -> Option<Number> {
    let number: f64 = code.strip_prefix("Unknown system error ")?.parse().ok()?;
    Some(Number::new(number))
}

/// The `open` of `EMFILE: too many open files, open 'a.txt'`.
fn syscall_in(message: &str) -> Option<&str> {
    let (_, after) = message.split_once(": ")?;
    let (_, call) = after.split_once(", ")?;
    call.split(' ').next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{Cause, GitError, PlainError};
    use crate::process::git_spawn::GitSpawnOptions;
    use crate::test_support::{FakeChild, fake_git};
    use crate::worktree::worktree_errors::ScriptEnd;
    use kangentic_agent_common::process::{ChildEvent, ExitStatus, NodeError};
    use kangentic_agent_common::shared::abort_utils::AbortError;
    use std::sync::Arc;
    use std::time::Duration;

    /// What is sent for one error, or nothing.
    fn sent(error: &(dyn Error + 'static)) -> Vec<String> {
        let fake = fake_git();
        let tags = [("stage", "head_read")];
        report(
            fake.git.worktree_reporter(),
            error,
            &tags,
            ReportLevel::Error,
        );
        fake.reports.all()
    }

    fn failure(code: Option<&str>, exit_code: Option<i64>, signal: Option<&str>) -> ExecError {
        ExecError::Failed(Box::new(ExecFailure {
            message: "Command failed: git".to_owned(),
            code: code.map(str::to_owned),
            exit_code,
            killed: signal.is_some(),
            signal: signal.map(str::to_owned),
            stdout: String::new(),
            stderr: String::new(),
            cmd: None,
        }))
    }

    #[test]
    fn reports_once_and_as_the_worktree_source() {
        let fake = fake_git();
        let error = PlainError::new("no");
        let told = [(); 2].map(|()| {
            let tags = [("stage", "head_read")];
            report(
                fake.git.worktree_reporter(),
                &error,
                &tags,
                ReportLevel::Error,
            )
        });
        assert_eq!(told, [true, false]);
        assert_eq!(
            fake.reports.all(),
            ["stage=head_read source=git_worktree error_name=Error error"]
        );
    }

    /// The tags are the ones the reporter gives for the fields the original's errors have.
    #[test]
    fn says_what_is_known_of_each_error() {
        let ran: Cause = Arc::new(failure(None, Some(128), None));
        let refused =
            GitCommandError::new("", "fatal: bad object x\n", 128, &["log", "x"], Some(ran));
        assert_eq!(
            sent(&GitError::from(refused)),
            [
                "exit_code=128 cause_name=Error stage=head_read source=git_worktree \
              error_name=GitCommandError git_cause=missing_object git_os_reason=other git_stderr=fatal_line \
              git_subcommand=log error"
            ]
        );
        let killed = GitRunError {
            error: failure(None, None, Some("SIGTERM")),
            git_binary: None,
        };
        assert_eq!(
            sent(&GitError::from(killed)),
            ["exit_signal=SIGTERM stage=head_read source=git_worktree error_name=Error error"]
        );
        let missing = NodeError {
            message: "EMFILE: too many open files, open 'C:\\a, b\\c.txt'".to_owned(),
            code: Some("EMFILE".to_owned()),
        };
        assert_eq!(
            sent(&missing),
            [
                "stage=head_read source=git_worktree error_name=Error errno=EMFILE syscall=open error"
            ]
        );
        let unnamed = NodeError {
            message: "Unknown system error -102: Unknown system error -102, open 'a'".to_owned(),
            code: Some("Unknown system error -102".to_owned()),
        };
        assert_eq!(
            sent(&unnamed),
            ["stage=head_read source=git_worktree error_name=Error errno=-102 syscall=open error"]
        );
        let folder = GitDirectoryMissingError {
            cause: Some(missing),
        };
        assert_eq!(
            sent(&folder),
            [
                "cause_name=Error cause_errno=EMFILE stage=head_read source=git_worktree \
              error_name=GitDirectoryMissingError error"
            ]
        );
    }

    #[test]
    fn says_nothing_of_what_is_no_defect() {
        let timeout = ExecError::HostTimeout {
            method: "exec".to_owned(),
        };
        let script_end = ScriptEnd {
            exit_code: Some(3),
            ..ScriptEnd::default()
        };
        let expected: [Box<dyn Error>; 7] = [
            Box::new(timeout),
            Box::new(GitError::from(AbortError)),
            Box::new(ExecError::HostExited("gone".to_owned())),
            Box::new(RemoteGitUnavailableError::new("down", None)),
            Box::new(GitError::from(RemoteGitUnavailableError::new("down", None))),
            Box::new(ProjectFolderMissingError::new(None)),
            Box::new(WorktreeSetupScriptError::new("no", script_end, None)),
        ];
        for error in &expected {
            assert!(sent(&**error).is_empty(), "{error}");
        }
    }

    /// Why `git fetch` did not work, when its child does this.
    async fn watched(play: impl Fn(&FakeChild)) -> SpawnFailure {
        let fake = fake_git();
        let options = GitSpawnOptions::within(Duration::from_secs(15));
        let run = fake.git.run_git_with_timeout("/p", &["fetch"], options);
        let (failure, ()) = tokio::join!(run, async { play(&fake.processes.last()) });
        as_a::<SpawnFailure>(&failure.unwrap_err()).unwrap().clone()
    }

    #[tokio::test]
    async fn says_how_a_run_that_was_watched_ended() {
        let refused = watched(|child| child.exits(128)).await;
        assert_eq!(code_of_error(&refused), None);
        let refused = facts_of(&GitError::from(refused));
        assert_eq!(refused.exit_code, Some(Number::from(128)));
        assert_eq!((refused.timed_out, refused.error.code), (Some(false), None));

        let killed = watched(|child| {
            child.tell(ChildEvent::Close(ExitStatus {
                code: None,
                signal: Some("SIGKILL".to_owned()),
            }));
        });
        assert_eq!(facts_of(&killed.await).signal.as_deref(), Some("SIGKILL"));

        let missing = watched(|child| {
            child.tell(ChildEvent::Failed(NodeError {
                message: "spawn git ENOENT".to_owned(),
                code: Some("ENOENT".to_owned()),
            }));
        });
        assert_eq!(code_of_error(&missing.await).as_deref(), Some("ENOENT"));

        // A number is no code of the system's.
        assert_eq!(code_of_error(&failure(None, Some(1), None)), None);
        let plain = GitError::from(PlainError::new("no"));
        assert_eq!(facts_of(&plain).error.message, "no");
        assert_eq!(code_of_error(&plain), None);
    }
}
