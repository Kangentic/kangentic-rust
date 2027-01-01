//! `src/shared/error-reporting/handled-error-copy.ts`: what a report says of an error, without its message,
//! which can hold a path or a user's text.

use indexmap::IndexMap;
use kangentic_shared_types::{Number, SeenByCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use kangentic_shared_domain::js::Pattern;

/// What the original reads off a caught value.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CaughtError {
    /// The error's class. `None` for a thrown value that is no error.
    pub name: Option<String>,
    /// The error's message, or the text of a thrown value that is no error.
    pub message: String,
    pub code: Option<ErrorCode>,
    pub errno: Option<Number>,
    pub syscall: Option<String>,
    pub stack: Option<String>,
    /// For a question that the core failed to answer. It is no part of the error's own text.
    #[serde(skip)]
    pub seen: SeenByCore,
}

/// `ENOENT`, or an exit status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ErrorCode {
    Text(String),
    Number(Number),
}

/// More to send with a report, by context name.
pub type HandledErrorContexts = IndexMap<String, IndexMap<String, Value>>;

/// The error a report sends in place of the caught one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandledErrorCopy {
    pub name: String,
    pub message: String,
    pub stack: String,
}

pub(crate) static ERROR_NAME: Pattern = Pattern::new(r"^[A-Za-z_$][\w$]{0,63}$");
static ERROR_CODE: Pattern = Pattern::new("^[A-Z][A-Z0-9_]{0,63}$");
static SYSCALL: Pattern = Pattern::new("^[a-z_]{1,32}$");
static FIRST_FRAME: Pattern = Pattern::new(r"\n\s+at ");
const RUNTIME_DEFECT_NAMES: [&str; 3] = ["TypeError", "RangeError", "ReferenceError"];

/// The class of an error, when it reads like one.
#[must_use]
pub fn error_name_of(error: &CaughtError) -> &str {
    match &error.name {
        None => "NonError",
        Some(name) if ERROR_NAME.matches(name) => name,
        Some(_) => "Error",
    }
}

/// A code such as `ENOENT` or `SQLITE_BUSY`.
#[must_use]
pub fn error_code_of(error: &CaughtError) -> Option<&str> {
    match &error.code {
        Some(ErrorCode::Text(code)) if ERROR_CODE.matches(code) => Some(code),
        _ => None,
    }
}

/// The system's error number, when the error has no code that names it.
#[must_use]
pub fn unnamed_errno_of(error: &CaughtError) -> Option<i64> {
    if error_code_of(error).is_some() {
        return None;
    }
    error.errno.and_then(Number::as_i64)
}

/// The code, else the number.
#[must_use]
pub fn errno_tag_of(error: &CaughtError) -> Option<String> {
    error_code_of(error)
        .map(str::to_owned)
        .or_else(|| unnamed_errno_of(error).map(|errno| errno.to_string()))
}

#[must_use]
pub fn syscall_of(error: &CaughtError) -> Option<&str> {
    error
        .syscall
        .as_deref()
        .filter(|syscall| SYSCALL.matches(syscall))
}

/// Whether the error is a mistake in the code itself.
#[must_use]
pub fn is_runtime_defect(error: &CaughtError) -> bool {
    error
        .name
        .as_deref()
        .is_some_and(|name| RUNTIME_DEFECT_NAMES.contains(&name))
}

/// The stack from its first frame, without the message above it.
#[must_use]
pub fn frames_of(stack: Option<&str>) -> &str {
    let Some(stack) = stack else {
        return "";
    };
    FIRST_FRAME
        .regex()
        .find(stack)
        .map_or("", |frame| &stack[frame.start()..])
}

/// A copy of the error that names no path. `stack_here` is the stack where the copy is made, for a caught
/// value that brings none.
#[must_use]
pub fn path_free_copy(source: &str, error: &CaughtError, stack_here: &str) -> HandledErrorCopy {
    let name = error_name_of(error);
    let message = format!("Handled {source} failure: {name}");
    // Only an error's own stack counts, not a field another value calls `stack`.
    let own = frames_of(error.stack.as_deref().filter(|_| error.name.is_some()));
    let frames = if own.is_empty() {
        frames_of(Some(stack_here))
    } else {
        own
    };
    HandledErrorCopy {
        name: name.to_owned(),
        stack: format!("{name}: {message}{frames}"),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_what_a_report_may_say() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "caught-error") {
            let error: CaughtError = case.argument(0);
            case.assert_returns(&(
                error_name_of(&error),
                error_code_of(&error),
                unnamed_errno_of(&error),
                errno_tag_of(&error),
                syscall_of(&error),
                is_runtime_defect(&error),
            ));
        }
    }

    #[test]
    fn copies_an_error_without_its_message() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "path-free-copy") {
            let error: CaughtError = case.argument(1);
            let copy = path_free_copy(
                &case.argument::<String>(0),
                &error,
                "Error: x\n    at here (own.ts:1:1)",
            );
            case.assert_returns(&copy);
        }
    }
}
