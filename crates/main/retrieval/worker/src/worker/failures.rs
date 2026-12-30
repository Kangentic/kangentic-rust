//! What the worker says of a request that failed (`closed-projects.ts`, and `errorShapeOf` of `protocol.ts`).

use kangentic_config::outside::caught_error;
use kangentic_retrieval_index::calls::WorkerFailure;
use kangentic_retrieval_index::connection::IndexError;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, ErrorCode, error_code_of, error_name_of,
};
use serde_json::Value;

use crate::error::WorkerError;

/// Only `project.close` itself may find the database shut.
const CLOSE_PROJECT: &str = "project.close";

/// A request that was under way when its project was closed finds its database shut. It then says that, and not that
/// something is wrong with the database (`closedProjectFailure`).
#[must_use]
pub fn closed_project_failure(
    error: WorkerError,
    method: &str,
    params: &Value,
    is_closed: impl Fn(&str) -> bool,
) -> WorkerError {
    if method == CLOSE_PROJECT || !matches!(error, WorkerError::Index(IndexError::Closed(_))) {
        return error;
    }
    match params.get("projectId").and_then(Value::as_str) {
        Some(project_id) if is_closed(project_id) => {
            WorkerError::ProjectClosed(project_id.to_owned())
        }
        _ => error,
    }
}

fn named(name: &str, message: String) -> CaughtError {
    CaughtError {
        name: Some(name.to_owned()),
        message,
        ..CaughtError::default()
    }
}

/// The error as the original has it: its class, its text and its code.
pub(super) fn caught(error: &WorkerError) -> CaughtError {
    match error {
        WorkerError::Index(IndexError::Sqlite(error)) => caught_error(error),
        WorkerError::Index(error @ IndexError::Closed(_)) => named("TypeError", error.to_string()),
        WorkerError::Open(error) => caught_error(error),
        WorkerError::Repository(error) => caught_error(error),
        WorkerError::Disk(error) => caught_error(error),
        WorkerError::Adapter(error) => error.facts().error.clone(),
        WorkerError::Remote(error) => CaughtError {
            code: error.code.clone().map(ErrorCode::Text),
            errno: error.errno,
            ..named(&error.name, error.message.clone())
        },
        WorkerError::ProjectClosed(_)
        | WorkerError::NoDimensions(_)
        | WorkerError::Read(_)
        | WorkerError::UnknownMethod(_) => named("Error", error.to_string()),
    }
}

/// What the app is told. The name and the code only when they look like one, because the app reports them.
#[must_use]
pub fn failure_of(error: &WorkerError) -> WorkerFailure {
    let caught = caught(error);
    let (name, code) = name_and_code_of(&caught);
    WorkerFailure {
        name,
        code,
        message: caught.message,
    }
}

/// `errorShapeOf`. Neither for a value that is no error, and no name when it does not read like one.
pub(super) fn name_and_code_of(caught: &CaughtError) -> (Option<String>, Option<String>) {
    let Some(name) = &caught.name else {
        return (None, None);
    };
    (
        (error_name_of(caught) == name).then(|| name.clone()),
        error_code_of(caught).map(str::to_owned),
    )
}

#[cfg(test)]
mod tests {
    use kangentic_config::databases::ConnectionClosed;
    use serde_json::json;

    use super::*;

    fn shut() -> WorkerError {
        IndexError::from(ConnectionClosed).into()
    }

    #[test]
    fn a_shut_database_of_a_closed_project_is_the_projects_doing() {
        let of_a = json!({ "projectId": "a" });
        let judged = |error, method, params: &Value| {
            closed_project_failure(error, method, params, |project| project == "a").to_string()
        };
        assert_eq!(
            judged(shut(), "index.sweep", &of_a),
            "Project a was closed for deletion"
        );
        let shut_text = "The database connection is not open";
        assert_eq!(judged(shut(), CLOSE_PROJECT, &of_a), shut_text);
        assert_eq!(
            judged(shut(), "index.sweep", &json!({ "projectId": "b" })),
            shut_text
        );
        for params in [json!(null), json!({}), json!({ "projectId": 3 })] {
            assert_eq!(judged(shut(), "index.sweep", &params), shut_text);
        }
        let other = WorkerError::Read("x".to_owned());
        assert_eq!(judged(other, "index.sweep", &of_a), "x");
    }

    #[test]
    fn every_kind_of_failure_keeps_its_class_and_code_on_the_way_to_the_app() {
        use kangentic_agent_core::transcripts::TranscriptError;
        use kangentic_analytics::analytics::caught::Caught;
        use kangentic_config::databases::OpenError;
        use kangentic_db_repositories::RepositoryError;
        use kangentic_remote_link::error::RemoteError;

        let mut gone = RemoteError::named("Error", "gone");
        gone.code = Some("ENOENT".to_owned());
        let connection = rusqlite::Connection::open_in_memory().unwrap();
        let sqlite = connection
            .execute_batch("SELECT * FROM missing")
            .unwrap_err();
        let cases: Vec<(WorkerError, &str, Option<&str>, &str)> = vec![
            (
                TranscriptError::Repository(RepositoryError::Failed("no row".to_owned())).into(),
                "Error",
                None,
                "no row",
            ),
            (
                TranscriptError::Disk(gone).into(),
                "Error",
                Some("ENOENT"),
                "gone",
            ),
            (
                TranscriptError::Adapter(Caught::named("TypeError", "bad")).into(),
                "TypeError",
                None,
                "bad",
            ),
            (
                TranscriptError::Database(ConnectionClosed.into()).into(),
                "TypeError",
                None,
                "The database connection is not open",
            ),
            (
                OpenError::Initialize(Box::new(sqlite)).into(),
                "SqliteError",
                Some("SQLITE_ERROR"),
                "no such table: missing",
            ),
        ];
        for (error, name, code, message) in cases {
            let told = failure_of(&error);
            assert_eq!(
                (told.name.as_deref(), told.code.as_deref(), &*told.message),
                (Some(name), code, message)
            );
        }
        // What is no error has neither.
        assert_eq!(name_and_code_of(&CaughtError::default()), (None, None));
    }

    #[test]
    fn a_failure_has_the_class_and_the_code_of_the_original() {
        let connection = rusqlite::Connection::open_in_memory().unwrap();
        let sqlite = connection
            .execute_batch("SELECT * FROM missing")
            .unwrap_err();
        let told = |error: WorkerError| {
            let failure = failure_of(&error);
            (failure.name, failure.code, failure.message)
        };
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            told(sqlite.into()),
            (
                some("SqliteError"),
                some("SQLITE_ERROR"),
                "no such table: missing".to_owned()
            )
        );
        assert_eq!(
            told(shut()),
            (
                some("TypeError"),
                None,
                "The database connection is not open".to_owned()
            )
        );
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert_eq!(told(gone.into()).1, some("ENOENT"));
        assert_eq!(
            told(WorkerError::UnknownMethod("x.y".to_owned())),
            (
                some("Error"),
                None,
                "Unknown retrieval method: x.y".to_owned()
            )
        );
    }
}
