//! What went wrong, from the words of one crate to those of the next.

use std::error::Error;

use kangentic_accounts::report::caught_of as caught_of_app;
use kangentic_agent_commands::CommandError;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_app_traits::PartError;
use kangentic_config::config::BoardFileError;
use kangentic_db_repositories::RepositoryError;
use kangentic_git_core::GitError;
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::error::caught as caught_of_git;
use kangentic_project_boards::ProjectBoardError;
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_workflows::WorkflowError;

use super::ContextError;

impl From<ContextError> for CommandError {
    fn from(error: ContextError) -> Self {
        match error {
            ContextError::BoardFile(BoardFileError::Unreadable(refusal)) => {
                Self::Refused(refusal.to_string())
            }
            ContextError::BoardFile(error) => Self::App(Box::new(error)),
            ContextError::Artifact(error) => error.into(),
            ContextError::Index(error) => Self::App(Box::new(error)),
            ContextError::App(error) => Self::App(error),
        }
    }
}

/// The error of a command, as the tools' server reads and reports it.
#[track_caller]
pub(super) fn tool_error(error: &CommandError) -> ToolError {
    ToolError(caught_of(error))
}

/// The error object the original has for an error of any crate behind the tools.
#[track_caller]
pub(super) fn caught_of(error: &(dyn Error + 'static)) -> Caught {
    if let Some(error) = error.downcast_ref::<CommandError>() {
        return match error {
            CommandError::Declined(message) => Caught::named("Error", message),
            CommandError::Refused(message) => refused(message),
            CommandError::Repository(error) => caught_of(error),
            CommandError::Workflow(error) => caught_of(error),
            CommandError::App(error) => caught_of(&**error),
        };
    }
    if let Some(error) = error.downcast_ref::<WorkflowError>() {
        return match error {
            WorkflowError::Request(message) => Caught::named("WorkflowRequestError", message),
            WorkflowError::Refused(message) => refused(message),
            WorkflowError::Repository(error) => caught_of(error),
            WorkflowError::Database(error) => caught_of(error),
            WorkflowError::DatabaseClosed => Caught::named("TypeError", &error.to_string()),
            WorkflowError::Shared(error) => caught_of(&**error),
            WorkflowError::PartlyReset { cause, .. } => {
                let reset = Caught::named("Error", &error.to_string());
                Caught::new(reset.facts().clone(), Some(caught_of(&**cause)))
            }
            WorkflowError::App(error) => caught_of(&**error),
        };
    }
    if let Some(error) = error.downcast_ref::<ProjectBoardError>() {
        return match error {
            ProjectBoardError::Project(error) => caught_of(error),
            ProjectBoardError::File(BoardFileError::Unreadable(refusal)) => {
                refused(&refusal.to_string())
            }
            ProjectBoardError::File(error) => caught_of(error),
            ProjectBoardError::Database(error) => caught_of(error),
            _ if error.is_refusal() => refused(&error.to_string()),
            _ => Caught::named("Error", &error.to_string()),
        };
    }
    if let Some(RepositoryError::Refused(message)) = error.downcast_ref() {
        return refused(message);
    }
    if let Some(ToolError(caught)) = error.downcast_ref() {
        return caught.clone();
    }
    if let Some(error) = error.downcast_ref::<PartError>() {
        return error.caught();
    }
    if let Some(error) = error.downcast_ref::<CallError>() {
        return ToolError::from(error.clone()).0;
    }
    if error.is::<WorktreeError>() || error.is::<GitError>() {
        return caught_of_git(error);
    }
    caught_of_app(error)
}

#[track_caller]
fn refused(message: &str) -> Caught {
    PartError::Refused(message.to_owned()).caught()
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use kangentic_retrieval_index::worker::calls::WorkerFailure;

    use super::*;

    /// The class and the text that a report and an agent get, by the class each error has in the original.
    #[test]
    fn an_error_keeps_the_class_it_had() {
        let no = || "No.".to_owned();
        let request = || WorkflowError::Request(no());
        let failed = CallError::Failed(WorkerFailure {
            name: Some("SqliteError".to_owned()),
            message: no(),
            code: None,
        });
        let errors: [(CommandError, &str); 9] = [
            (CommandError::Declined(no()), "Error"),
            (CommandError::Refused(no()), "RefusalError"),
            (RepositoryError::Refused(no()).into(), "RefusalError"),
            (request().into(), "WorkflowRequestError"),
            (WorkflowError::Refused(no()).into(), "RefusalError"),
            (
                WorkflowError::Shared(Rc::new(request())).into(),
                "WorkflowRequestError",
            ),
            (
                WorkflowError::App(Box::new(PartError::Refused(no()))).into(),
                "RefusalError",
            ),
            (
                ContextError::Index(CallError::Unavailable(no())).into(),
                "RetrievalUnavailableError",
            ),
            (ContextError::Index(failed).into(), "SqliteError"),
        ];
        for (error, name) in errors {
            let ToolError(caught) = tool_error(&error);
            let found = caught.error();
            assert_eq!(
                (found.name.as_deref(), &*found.message),
                (Some(name), "No."),
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_start_that_failed_halfway_names_its_cause() {
        let error = WorkflowError::PartlyReset {
            cause: Box::new(WorkflowError::Request("The column is gone.".to_owned())),
            done: "#4".to_owned(),
        };
        let caught = caught_of(&error);
        assert_eq!(
            caught.error().message,
            "The column is gone. Already reset to To Do: #4."
        );
        let cause = caught.cause().unwrap();
        assert_eq!(cause.error().name.as_deref(), Some("WorkflowRequestError"));
    }

    /// A tool hears what a part behind it said, as what it was: a refusal is not reported as a defect.
    #[test]
    fn an_error_from_behind_a_tool_keeps_what_it_was() {
        use kangentic_agent_common::shared::abort_utils::AbortError;
        use kangentic_database::DatabaseError;

        let no = || "No.".to_owned();
        let refused = || RepositoryError::Refused(no());
        let closed = WorkflowError::DatabaseClosed;
        let database = DatabaseError::Sqlite(rusqlite::Error::InvalidQuery);
        let said = database.to_string();
        let kept = ToolError(Caught::named("OwnError", "No."));
        let errors: [(CommandError, &str, &str); 7] = [
            (CommandError::Repository(refused()), "RefusalError", "No."),
            (
                CommandError::Workflow(WorkflowError::Refused(no())),
                "RefusalError",
                "No.",
            ),
            (
                CommandError::Workflow(WorkflowError::Repository(refused())),
                "RefusalError",
                "No.",
            ),
            (
                CommandError::Workflow(closed),
                "TypeError",
                "The database connection is not open",
            ),
            (CommandError::App(Box::new(kept)), "OwnError", "No."),
            (
                CommandError::App(Box::new(GitError::Aborted(AbortError))),
                "AbortError",
                "",
            ),
            (
                CommandError::Workflow(WorkflowError::Database(database)),
                "",
                &said,
            ),
        ];
        for (error, name, message) in errors {
            let caught = caught_of(&error);
            let found = caught.error();
            if !name.is_empty() {
                assert_eq!(found.name.as_deref(), Some(name), "{error:?}");
            }
            if !message.is_empty() {
                assert_eq!(found.message, message, "{error:?}");
            }
        }
    }

    /// An unreadable board file and an artifact's own refusal are answers for the agent, and any other failure
    /// is the app's.
    #[test]
    fn what_the_project_could_not_do_is_declined_refused_or_a_failure() {
        use kangentic_config::disk::{DiskError, Syscall};
        use kangentic_error_reporting::refusal::RefusalError;

        let unreadable = BoardFileError::Unreadable(RefusalError::new("No."));
        let refused = CommandError::from(ContextError::from(unreadable));
        assert!(matches!(&refused, CommandError::Refused(message) if message == "No."));

        let unwritten = BoardFileError::Write(DiskError {
            syscall: Syscall::Write,
            path: "/s/kangentic.json".into(),
            target: None,
            source: std::io::ErrorKind::PermissionDenied.into(),
        });
        let failed = CommandError::from(ContextError::from(unwritten));
        assert!(matches!(failed, CommandError::App(_)), "{failed:?}");

        let artifact = PartError::Refused("No.".to_owned());
        let declined = CommandError::from(ContextError::from(artifact));
        assert!(matches!(&declined, CommandError::Declined(message) if message == "No."));
    }
}
