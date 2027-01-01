//! What a window and a report get of a handler that failed: the class, the text and the code that the error object of
//! the original has.
//!
//! The class counts. A window shows a refusal as it is, and any other failure as a defect.

use std::error::Error;

use kangentic_accounts::report::caught_of;
use kangentic_agent_common::agent::cli::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_app_traits::PartError;
use kangentic_automations::AutomationError;
use kangentic_boards_shared::error::BoardError;
use kangentic_browser_sessions::lanes::OneShotError;
use kangentic_config::config::BoardFileError;
use kangentic_db_repositories::RepositoryError;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_error_reporting::refusal::{RefusalError, SignInRefusedError};
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_git_core::GitError;
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::error::caught as caught_of_git;
use kangentic_git_worktrees::state::search_core::SearchError;
use kangentic_ipc_task_handlers::projects::directory_move::MoveError;
use kangentic_ipc_task_handlers::search::SearchMessageError;
use kangentic_ipc_task_lifecycle::worktrees::directory_occupant::BranchCheckoutBlockedError;
use kangentic_ipc_task_lifecycle::worktrees::worktree_setup_error::WorktreeSetupError;
use kangentic_pr::PrError;
use kangentic_pr::git_actions::action_target::GitActionError;
use kangentic_pr::report::caught as caught_of_pull_request;
use kangentic_project_boards::ProjectBoardError;
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_sessions::manager::StartError as TerminalStartError;
use kangentic_remote_hosts::error::{ErrorKind, HostError};
use kangentic_retrieval_index::retrieval_service::RebuildError;
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_shared_types::SeenByCore;
use kangentic_transition_engine::transition_engine::{GroupError, StartError};
use kangentic_workflows::WorkflowError;

use crate::command_terminals::CommandTerminalStartError;

/// The failure as a window gets it.
#[must_use]
pub fn link_failure(error: &(dyn Error + 'static)) -> kangentic_core_link::Failure {
    link_failure_of(&caught(error), SeenByCore::No)
}

/// The same of an error that a report may have read. `seen` says so to the page.
#[must_use]
pub fn link_failure_of(error: &Caught, seen: SeenByCore) -> kangentic_core_link::Failure {
    let caught = error.error().clone();
    kangentic_core_link::Failure {
        name: caught.name.unwrap_or_else(|| "Error".to_owned()),
        message: caught.message,
        code: caught.code.and_then(|code| match code {
            ErrorCode::Text(code) => Some(code),
            ErrorCode::Number(_) => None,
        }),
        seen,
    }
}

/// The failure of any handler as a report reads it.
#[must_use]
#[track_caller]
pub fn caught(error: &(dyn Error + 'static)) -> Caught {
    if let Some(error) = error.downcast_ref::<GitActionError>() {
        return match error {
            GitActionError::Refused(error) => caught(error),
            GitActionError::Git(error) => caught(error),
            GitActionError::Board(error) => error.caught(),
            GitActionError::Platform(error) => caught_of_pull_request(error),
            GitActionError::Disk(error) => caught(error),
            GitActionError::QueueCleared(error) => caught(error),
            GitActionError::Agents(error) => error.clone(),
        };
    }
    if let Some(error) = error.downcast_ref::<SearchMessageError>() {
        return match error {
            SearchMessageError::Projects(error) => of_facts((**error).clone()),
            SearchMessageError::Everything(SearchError::Open(error)) => caught(error),
            SearchMessageError::Everything(SearchError::Read(error)) => caught(error),
            SearchMessageError::Rebuild(RebuildError::Projects(error)) => {
                of_facts((**error).clone())
            }
            SearchMessageError::Rebuild(RebuildError::Worker(error))
            | SearchMessageError::Index(error) => caught(error),
        };
    }
    if let Some(error) = error.downcast_ref::<WorkflowError>() {
        return match error {
            WorkflowError::Request(message) => Caught::named("WorkflowRequestError", message),
            WorkflowError::Refused(message) => refused(message),
            WorkflowError::Repository(error) => caught(error),
            WorkflowError::Database(error) => caught(error),
            WorkflowError::DatabaseClosed => Caught::named("TypeError", &error.to_string()),
            WorkflowError::Shared(error) => caught(&**error),
            WorkflowError::PartlyReset { cause, .. } => {
                let reset = Caught::named("Error", &error.to_string());
                Caught::new(reset.facts().clone(), Some(caught(&**cause)))
            }
            WorkflowError::App(error) => caught(&**error),
        };
    }
    if let Some(error) = error.downcast_ref::<ProjectBoardError>() {
        return match error {
            ProjectBoardError::Project(error) => caught(error),
            ProjectBoardError::File(error) => caught(error),
            ProjectBoardError::Database(error) => caught(error),
            _ if error.is_refusal() => refused(&error.to_string()),
            _ => Caught::named("Error", &error.to_string()),
        };
    }
    if let Some(error) = error.downcast_ref::<StartError>() {
        return match error {
            StartError::CalledOff(error) => caught(error),
            StartError::UnknownAgent(_) => Caught::named("Error", &error.to_string()),
            StartError::CliNotFound(error) => caught(error),
            StartError::Configuration(error) => caught(error),
            StartError::SessionDirectory { source } => {
                let failed = Caught::named("Error", &error.to_string());
                Caught::new(failed.facts().clone(), Some(caught(source)))
            }
            StartError::Rows(error) => caught(error),
            StartError::Failed(error) => error.clone(),
        };
    }
    if let Some(error) = error.downcast_ref::<CommandTerminalStartError>() {
        return of_facts(CaughtError {
            name: Some(error.name().to_owned()),
            message: error.to_string(),
            code: Some(ErrorCode::Text(error.code().to_owned())),
            ..CaughtError::default()
        });
    }
    if let Some(error) = error.downcast_ref::<BoardError>() {
        let is_refusal = matches!(error, BoardError::Refusal(_));
        return Caught::new(
            Facts {
                error: error.caught(),
                is_user_configuration: is_refusal,
                ..Facts::default()
            },
            None,
        );
    }
    if let Some(error) = error.downcast_ref::<HostError>() {
        let failed = CaughtError {
            name: Some(error.name().to_owned()),
            message: error.message().to_owned(),
            code: error.code().map(|code| ErrorCode::Text(code.to_owned())),
            syscall: error.syscall.clone(),
            ..CaughtError::default()
        };
        let facts = Facts {
            error: failed,
            is_user_configuration: error.kind != ErrorKind::Plain,
            ..Facts::default()
        };
        return Caught::new(facts, None);
    }
    if let Some(error) = error.downcast_ref::<MoveError>() {
        return match error {
            MoveError::Disk(error) => caught_of_git(error),
            MoveError::Refused { code, message } => of_facts(CaughtError {
                name: Some("Error".to_owned()),
                message: message.clone(),
                code: Some(ErrorCode::Text((*code).to_owned())),
                ..CaughtError::default()
            }),
        };
    }
    if let Some(error) = error.downcast_ref::<GroupError>() {
        return match error {
            GroupError::Rows(error) => caught(error),
            GroupError::Failed(error) => error.clone(),
        };
    }
    if let Some(error) = error.downcast_ref::<WorktreeSetupError>() {
        let failed = Caught::named("Error", &error.to_string());
        return Caught::new(failed.facts().clone(), Some(caught(error.cause())));
    }
    if let Some(error) = error.downcast_ref::<AutomationError>() {
        return Caught::named(error.name().unwrap_or("Error"), &error.to_string());
    }
    if let Some(error) = error.downcast_ref::<HostRequestError>() {
        return Caught::named(error.name(), &error.to_string());
    }
    // By this name a report knows that nothing broke.
    if is_abort_error(error) {
        return Caught::named("AbortError", &error.to_string());
    }
    known_to_the_user(error).unwrap_or_else(|| {
        if let Some(error) = error.downcast_ref::<ToolError>() {
            error.0.clone()
        } else if let Some(error) = error.downcast_ref::<TerminalStartError>() {
            error.clone().into()
        } else if let Some(error) = error.downcast_ref::<PrError>() {
            caught_of_pull_request(error)
        } else if let Some(error) = error.downcast_ref::<PartError>() {
            error.caught()
        } else if let Some(error) = error.downcast_ref::<CallError>() {
            ToolError::from(error.clone()).0
        } else if error.is::<WorktreeError>() || error.is::<GitError>() {
            caught_of_git(error)
        } else {
            caught_of(error)
        }
    })
}

/// An error that the user can put right, and what carries one.
#[track_caller]
fn known_to_the_user(error: &(dyn Error + 'static)) -> Option<Caught> {
    if let Some(error) = error.downcast_ref::<SignInRefusedError>() {
        return Some(of_the_users(SignInRefusedError::NAME, &error.to_string()));
    }
    if let Some(error) = error.downcast_ref::<UserConfigurationError>() {
        return Some(of_the_users(
            UserConfigurationError::NAME,
            &error.to_string(),
        ));
    }
    if let Some(error) = error.downcast_ref::<AgentCliNotFoundError>() {
        return Some(of_the_users(
            AgentCliNotFoundError::NAME,
            &error.to_string(),
        ));
    }
    if let Some(error) = error.downcast_ref::<BranchCheckoutBlockedError>() {
        return Some(of_the_users(
            BranchCheckoutBlockedError::NAME,
            &error.to_string(),
        ));
    }
    if let Some(BoardFileError::Unreadable(error)) = error.downcast_ref() {
        return Some(of_the_users(
            "BoardConfigUnreadableError",
            &error.to_string(),
        ));
    }
    let is_refusal = error.is::<RefusalError>()
        || matches!(error.downcast_ref(), Some(RepositoryError::Refused(_)))
        || matches!(error.downcast_ref(), Some(OneShotError::Refused(_)));
    is_refusal.then(|| refused(&error.to_string()))
}

#[track_caller]
fn refused(message: &str) -> Caught {
    of_the_users(RefusalError::NAME, message)
}

/// A `UserConfigurationError` of the class `name`: the user can put it right, so it is never reported.
#[track_caller]
fn of_the_users(name: &str, message: &str) -> Caught {
    let mut facts = Caught::named(name, message).facts().clone();
    facts.is_user_configuration = true;
    Caught::new(facts, None)
}

#[track_caller]
fn of_facts(error: CaughtError) -> Caught {
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}
