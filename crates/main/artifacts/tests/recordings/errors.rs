//! What a failure of another part of the app is once it is an artifact's: whether the app said no, and the
//! name and code a report reads.

use std::io;

use kangentic_artifacts::error::ArtifactError;
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_content::error_reporting::handled_error_copy::ErrorCode;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::Number;

/// The name, the code, the message and whether it is the user's own doing.
fn read(error: &ArtifactError) -> (String, Option<String>, String, bool) {
    let caught = error.caught();
    let facts = caught.facts();
    let code = match &facts.error.code {
        Some(ErrorCode::Text(code)) => Some(code.clone()),
        _ => None,
    };
    (
        facts.error.name.clone().unwrap_or_default(),
        code,
        facts.error.message.clone(),
        facts.is_user_configuration,
    )
}

fn told(
    name: &str,
    code: Option<&str>,
    message: &str,
    is_refusal: bool,
) -> (String, Option<String>, String, bool) {
    (
        name.to_owned(),
        code.map(str::to_owned),
        message.to_owned(),
        is_refusal,
    )
}

#[test]
fn a_failure_of_the_database_keeps_its_name_and_a_no_stays_a_no() {
    let refused = ArtifactError::from(RepositoryError::Refused("Not now.".to_owned()));
    assert!(matches!(refused, ArtifactError::Refused(_)));
    assert_eq!(read(&refused), told("RefusalError", None, "Not now.", true));
    // Another part of the app hands it on, and it is still a no.
    let again = ArtifactError::from(refused.caught());
    assert!(matches!(again, ArtifactError::Refused(_)));
    let direct = ArtifactError::from(RefusalError::new("Not now."));
    assert!(matches!(direct, ArtifactError::Refused(_)));
    assert_eq!(direct.to_string(), "Not now.");

    let stale = ArtifactError::from(RepositoryError::StaleWorkflowRevision {
        current: Number::new(3.0),
    });
    assert_eq!(
        read(&stale),
        told(
            "StaleWorkflowRevisionError",
            None,
            "The workflow changed since it was read (now revision 3).",
            false
        )
    );
    let busy = rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(5),
        Some("database is locked".to_owned()),
    );
    let busy = ArtifactError::from(RepositoryError::from(busy));
    assert_eq!(
        read(&busy),
        told(
            "SqliteError",
            Some("SQLITE_BUSY"),
            "database is locked",
            false
        )
    );
    let plain = ArtifactError::from(RepositoryError::Failed("No row.".to_owned()));
    assert_eq!(read(&plain), told("Error", None, "No row.", false));
}

#[test]
fn a_failed_call_of_the_disk_is_reported_with_its_code_and_call() {
    let error = ArtifactError::of_call(&io::ErrorKind::NotFound.into(), "mkdir");
    let caught = error.caught();
    let facts = caught.facts();
    assert_eq!(facts.error.name.as_deref(), Some("Error"));
    assert_eq!(facts.error.syscall.as_deref(), Some("mkdir"));
    assert!(matches!(&facts.error.code, Some(ErrorCode::Text(code)) if code == "ENOENT"));
}
