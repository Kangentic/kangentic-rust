//! What the fake page of `ui-helpers-board` looks for beside itself.

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

pub fn failure(message: &str) -> CaughtError {
    CaughtError {
        name: Some("Error".into()),
        message: message.into(),
        ..CaughtError::default()
    }
}
