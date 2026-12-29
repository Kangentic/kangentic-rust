//! A failure of the disk with the code and the words Node gives it, which people and reports read.

use std::io;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_git_worktrees::disk::DiskError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_types::Number;

/// `ENOENT: no such file or directory, open '/x'`, as the reports take it.
#[track_caller]
pub(crate) fn node_failure(error: &io::Error, call: &'static str, path: &str) -> Caught {
    let error = DiskError::new(error, call, path);
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: error.to_string(),
        errno: Some(Number::new(f64::from(error.errno))),
        code: error.node.code.map(ErrorCode::Text),
        syscall: Some(call.to_owned()),
        ..CaughtError::default()
    };
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

/// `error.code`
pub(crate) fn node_code(error: &Caught) -> Option<&str> {
    match &error.facts().error.code {
        Some(ErrorCode::Text(code)) => Some(code),
        _ => None,
    }
}
