//! Lets only words that the app wrote into a report.
//!
//! The message of an error often comes from the system or a server: of a terminal that did not start, of an update, of a
//! database. It can name a host, a branch or a file of the user. So a message that begins like none of [`OWN_BEGINNINGS`] is replaced, so a new one that nobody put there is held back and not let out.

use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts, error_name_of,
};
use serde_json::Value;

/// How the messages begin that the app writes itself. What follows them is one of its own words or a number.
const OWN_BEGINNINGS: [&str; 15] = [
    "A host request ",
    "Agent account problem: ",
    "Agent history view was not recognized",
    "Agent launch failed: ",
    "Agent launch recovered on retry",
    "Agent session id ",
    "GPU left hardware acceleration ",
    "GPU process exited repeatedly ",
    "Handled ",
    "Refused an orphan sweep ",
    "Task leftover ",
    "The host refused the start: ",
    "The pty host did not answer a heartbeat",
    "kangentic-",
    // Of the editor.
    "Illegal value for lineNumber",
];
/// What a program printed. No list of patterns takes the user's words out of that. A program that crashes leaves its stack.
const PRINTED: [&str; 2] = ["stderrTail", "loadError"];
const LONGEST_WORD: usize = 60;

/// `EACCES`, `SQLITE_BUSY` or `-4058`, and what the app says where there is none.
fn is_errno(text: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_';
    let digits = text.strip_prefix('-').unwrap_or(text);
    ["none", "unknown"].contains(&text)
        || (!digits.is_empty() && digits.len() <= LONGEST_WORD && digits.bytes().all(is_part))
}

/// A fixed word of the app, such as `handler_step`.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= LONGEST_WORD
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// `EACCES: rename failed`, which `write_failures.rs` of the settings makes.
fn is_failed_call(message: &str) -> bool {
    let parts = message
        .strip_suffix(" failed")
        .and_then(|rest| rest.split_once(": "));
    parts.is_some_and(|(code, call)| is_errno(code) && is_word(call))
}

/// The error with words of the app alone. `source` is the tag that says which part of the app caught it.
pub fn only_own(error: &CaughtError, source: Option<&str>) -> CaughtError {
    let message = &error.message;
    let is_own = OWN_BEGINNINGS
        .iter()
        .any(|beginning| message.starts_with(beginning));
    if is_own || is_failed_call(message) {
        return error.clone();
    }
    let name = error_name_of(error);
    let source = source.filter(|source| is_word(source)).unwrap_or("app");
    // A stack begins with the message, and a line of that can look like a frame.
    let stack = error.stack.as_deref().map(|stack| {
        let after = stack.split_once(message.as_str());
        let after = after.filter(|_| !message.is_empty());
        after.map_or(stack, |(_, frames)| frames).to_owned()
    });
    CaughtError {
        name: Some(name.to_owned()),
        message: format!("Handled {source} failure: {name}"),
        stack,
        ..error.clone()
    }
}

/// `ENOENT`, or `other` for what is no code. A host of the user can say anything here.
pub fn only_code(errno: &str) -> &str {
    if is_errno(errno) { errno } else { "other" }
}

/// Leaves out what a program printed.
pub fn without_printed(contexts: &mut HandledErrorContexts) {
    for fields in contexts.values_mut() {
        for name in PRINTED {
            if let Some(text) = fields.get_mut(name) {
                // Whether there was anything still says something.
                let lines = text.as_str().map_or(0, |text| text.lines().count());
                *text = Value::from(format!("{lines} lines, not sent"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(message: &str) -> CaughtError {
        CaughtError {
            name: Some("SpawnError".to_owned()),
            message: message.to_owned(),
            stack: Some(format!(
                "SpawnError: {message}\n    at go (crates/a.rs:1:2)"
            )),
            ..CaughtError::default()
        }
    }

    #[test]
    fn words_of_the_app_stay_and_all_others_go() {
        for own in [
            "Handled git failure: TypeError",
            "Task leftover stop failed: reader_load",
            "kangentic-pty-host worker exited (exit code 7)",
            "EACCES: rename failed",
        ] {
            assert_eq!(only_own(&error(own), Some("git")), error(own));
        }
        for other in [
            "ssh: my-host said no\n    at my-title (x:1:1)",
            "my title: my branch failed",
            "my-title: my-branch failed",
            "a title of the user failed",
            "",
        ] {
            let sent = only_own(&error(other), Some("spawn"));
            assert_eq!(sent.message, "Handled spawn failure: SpawnError");
            let stack = sent.stack.unwrap();
            assert!(stack.ends_with("\n    at go (crates/a.rs:1:2)"));
            assert!(!stack.contains("my-"), "{stack}");
        }
        let sent = only_own(&error("my title"), Some("my title"));
        assert_eq!(sent.message, "Handled app failure: SpawnError");
    }

    #[test]
    fn a_code_is_one_word() {
        assert_eq!(only_code("ENOENT"), "ENOENT");
        assert_eq!(only_code("-4058"), "-4058");
        assert_eq!(only_code("SQLITE_BUSY"), "SQLITE_BUSY");
        assert_eq!(only_code("none"), "none");
        for other in ["no such host my-host", "my-host", "", "-"] {
            assert_eq!(only_code(other), "other", "{other}");
        }
    }

    #[test]
    fn what_a_program_printed_is_only_counted() {
        let mut contexts = HandledErrorContexts::new();
        let fields = [
            ("stderrTail".to_owned(), Value::from("my title\nmy branch")),
            ("service".to_owned(), Value::from("kangentic-retrieval")),
        ];
        contexts.insert("utility_process".to_owned(), fields.into_iter().collect());
        without_printed(&mut contexts);
        let fields = &contexts["utility_process"];
        assert_eq!(fields["stderrTail"], "2 lines, not sent");
        assert_eq!(fields["service"], "kangentic-retrieval");
    }
}
