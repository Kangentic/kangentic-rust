//! What a window and a report get of each kind of failure. The names are the classes of the original.

use std::error::Error;
use std::io;
use std::path::PathBuf;

use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_automations::AutomationError;
use kangentic_config::disk::{DiskError as ConfigDiskError, Syscall};
use kangentic_db_repositories::RepositoryError;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_git_core::GitError;
use kangentic_git_core::error::GitDirectoryMissingError;
use kangentic_git_worktrees::disk::DiskError;
use kangentic_git_worktrees::git::git_queue::GitQueueClearedError;
use kangentic_git_worktrees::state::search_core::SearchError;
use kangentic_ipc_task_handlers::projects::directory_move::MoveError;
use kangentic_ipc_task_handlers::search::SearchMessageError;
use kangentic_ipc_task_lifecycle::worktrees::directory_occupant::{
    Blocker, BranchCheckoutBlockedError,
};
use kangentic_pr::PrError;
use kangentic_pr::git_actions::action_target::GitActionError;
use kangentic_retrieval_index::retrieval_service::RebuildError;
use kangentic_retrieval_index::worker::calls::{CallError, WorkerFailure};
use kangentic_shared_types::{Number, SeenByCore};
use kangentic_transition_engine::transition_engine::{GroupError, StartError};
use kangentic_workflows::WorkflowError;

use crate::register_all::messages::{link_failure, link_failure_of};

fn missing(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, path.to_owned())
}

fn row() -> RepositoryError {
    RepositoryError::Sqlite(rusqlite::Error::QueryReturnedNoRows)
}

fn worker(name: Option<&str>, code: Option<&str>) -> CallError {
    CallError::Failed(WorkerFailure {
        message: "the worker said no".to_owned(),
        name: name.map(str::to_owned),
        code: code.map(str::to_owned),
    })
}

/// A page shows the name and the text of a failure, so each kind has to keep both.
#[test]
fn every_kind_of_failure_reaches_the_page_with_its_name_and_text() {
    let typed = || Caught::named("TypeError", "broke here");
    let unreadable = || rusqlite::Error::QueryReturnedNoRows;
    let no_rows = unreadable().to_string();
    type Case<'a> = (Box<dyn Error>, &'a str, &'a str, Option<&'a str>);
    let cases: Vec<Case<'_>> = vec![
        (
            GitActionError::from(GitError::from(GitDirectoryMissingError { cause: None })).into(),
            "GitDirectoryMissingError",
            "Cannot use simple-git on a directory that does not exist",
            None,
        ),
        (
            GitActionError::from(PrError::Unavailable("no tool".to_owned())).into(),
            "PRResolverUnavailableError",
            "no tool",
            None,
        ),
        (
            PrError::SignInRequired {
                host: "example.com".to_owned(),
            }
            .into(),
            "PRSignInRequiredError",
            "Connect example.com in Backlog > Import Tasks.",
            None,
        ),
        (
            PrError::Transient("try again".to_owned()).into(),
            "PRResolverTransientError",
            "try again",
            None,
        ),
        (
            GitActionError::from(io::Error::other("the disk is gone")).into(),
            "Error",
            "the disk is gone",
            None,
        ),
        (
            GitActionError::from(GitQueueClearedError).into(),
            "Error",
            "Git queue cleared (project closed)",
            None,
        ),
        (
            GitActionError::Agents(typed()).into(),
            "TypeError",
            "broke here",
            None,
        ),
        (
            SearchMessageError::Everything(SearchError::Read(unreadable())).into(),
            "SqliteError",
            &no_rows,
            None,
        ),
        (
            SearchMessageError::Rebuild(RebuildError::Projects(Box::new(CaughtError {
                name: Some("TypeError".to_owned()),
                message: "broke here".to_owned(),
                ..CaughtError::default()
            })))
            .into(),
            "TypeError",
            "broke here",
            None,
        ),
        (
            SearchMessageError::Rebuild(RebuildError::Worker(worker(
                Some("RangeError"),
                Some("SQLITE_BUSY"),
            )))
            .into(),
            "RangeError",
            "the worker said no",
            Some("SQLITE_BUSY"),
        ),
        (
            SearchMessageError::Index(CallError::Unavailable("no worker".to_owned())).into(),
            "RetrievalUnavailableError",
            "no worker",
            None,
        ),
        (
            worker(None, None).into(),
            "Error",
            "the worker said no",
            None,
        ),
        (
            WorkflowError::Repository(row()).into(),
            "SqliteError",
            &no_rows,
            None,
        ),
        (
            StartError::UnknownAgent("nobody".to_owned()).into(),
            "Error",
            "No agent adapter registered for \"nobody\"",
            None,
        ),
        (
            StartError::SessionDirectory {
                source: ConfigDiskError {
                    syscall: Syscall::Mkdir,
                    path: PathBuf::from("/gone"),
                    target: None,
                    source: io::Error::from(io::ErrorKind::PermissionDenied),
                },
            }
            .into(),
            "Error",
            "Cannot create session directory at /gone",
            None,
        ),
        (
            StartError::Rows(row()).into(),
            "SqliteError",
            &no_rows,
            None,
        ),
        (
            StartError::Failed(typed()).into(),
            "TypeError",
            "broke here",
            None,
        ),
        (
            GroupError::Rows(row()).into(),
            "SqliteError",
            &no_rows,
            None,
        ),
        (
            GroupError::Failed(typed()).into(),
            "TypeError",
            "broke here",
            None,
        ),
        (
            MoveError::Disk(DiskError::new(&missing("/gone"), "lstat", "/gone")).into(),
            "Error",
            "ENOENT: no such file or directory, lstat '/gone'",
            Some("ENOENT"),
        ),
        (
            AutomationError::Permanent("said no".to_owned()).into(),
            "AutomationPermanentError",
            "said no",
            None,
        ),
        (
            AutomationError::Timeout("too long".to_owned()).into(),
            "AutomationTimeoutError",
            "too long",
            None,
        ),
        (
            AutomationError::Retryable {
                message: "later".to_owned(),
                retry_after_seconds: None,
            }
            .into(),
            "AutomationRetryableError",
            "later",
            None,
        ),
        (
            AutomationError::Superseded.into(),
            "AbortError",
            "The move was superseded before the script finished.",
            None,
        ),
        (
            StartError::CalledOff(AbortError).into(),
            "AbortError",
            "This operation was aborted",
            None,
        ),
        (
            AbortError.into(),
            "AbortError",
            "This operation was aborted",
            None,
        ),
        (ToolError(typed()).into(), "TypeError", "broke here", None),
        (
            BranchCheckoutBlockedError {
                directory: "/repo".to_owned(),
                blocking_task_id: "task-1".to_owned(),
                blocker: Blocker::CommandTerminal,
            }
            .into(),
            "BranchCheckoutBlockedError",
            "a Command Terminal is already running an agent there",
            None,
        ),
    ];
    for (error, name, text, code) in cases {
        let failure = link_failure(&*error);
        assert_eq!(failure.name, name, "{error:?}");
        assert!(
            failure.message.contains(text),
            "{error:?}: {}",
            failure.message
        );
        assert_eq!(failure.code.as_deref(), code, "{error:?}");
    }
}

/// An exit number is not a code of the system, so the page gets none.
#[test]
fn a_number_for_a_code_is_not_passed_on() {
    let facts = Facts {
        error: CaughtError {
            name: Some("Error".to_owned()),
            message: "exit".to_owned(),
            code: Some(ErrorCode::Number(Number::from(3))),
            ..CaughtError::default()
        },
        ..Facts::default()
    };
    let failure = link_failure_of(&Caught::new(facts, None), SeenByCore::No);
    assert_eq!((&*failure.name, failure.code), ("Error", None));
}
