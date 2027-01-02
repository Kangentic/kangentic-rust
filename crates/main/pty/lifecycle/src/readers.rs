//! Reading what an agent writes while it runs: its status, its hooks' events and its own history file.

pub mod file_watcher;
pub mod session_history_reader;
pub mod status_file_reader;
pub mod system_watches;
pub mod wsl_hook_inbox;
pub mod wsl_mcp_relay;

use std::io;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_mobile_bridge_relay::report::system_code;
use kangentic_shared_domain::js;

/// Where to begin in a file that only grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadFrom {
    Beginning,
    /// What the file holds by now is old news.
    End,
    /// Another app read up to this byte. What came since is read at once.
    At(u64),
}

/// Where the last segment of a path starts, and the separator before it.
fn last_separator(path: &str) -> Option<usize> {
    path.rfind(['/', '\\'])
}

/// `path.replace(/[/\\][^/\\]+$/, '')`. A path with no separator, or one at its end, stays as it is.
pub(crate) fn parent_folder(path: &str) -> &str {
    match last_separator(path) {
        Some(at) if at + 1 < path.len() => &path[..at],
        _ => path,
    }
}

/// `path.replace(/^.*[/\\]/, '')`
fn last_segment(path: &str) -> &str {
    last_separator(path).map_or(path, |at| &path[at + 1..])
}

/// The first eight characters of an id, for a log line.
pub(crate) fn short(id: &str) -> &str {
    js::first_units(id, 8)
}

/// An error as `console` writes it, without its stack.
pub(crate) fn logged(error: &Caught) -> String {
    match &error.error().name {
        Some(name) => format!("{name}: {error}"),
        None => error.to_string(),
    }
}

/// A failure of the disk as a report reads it.
pub(crate) fn io_failure(error: &io::Error) -> Caught {
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: error.to_string(),
        code: system_code(error).map(|code| ErrorCode::Text(code.to_owned())),
        ..CaughtError::default()
    };
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

/// A report that names only the step it failed in.
pub(crate) fn at_stage(stage: &str) -> ChokepointDetails {
    ChokepointDetails {
        tags: [("stage".to_owned(), stage.to_owned())]
            .into_iter()
            .collect(),
        ..ChokepointDetails::default()
    }
}

/// The lines of a text, split at `\r?\n`. Empty ones are left out.
fn lines_of(text: &str) -> Vec<String> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let last = lines.pop();
    let whole = lines
        .into_iter()
        .map(|line| line.strip_suffix('\r').unwrap_or(line));
    whole
        .chain(last)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_without_a_name_is_logged_as_its_message() {
        let caught = Caught::named("TypeError", "cannot read it");
        assert_eq!(logged(&caught), "TypeError: cannot read it");
        let mut facts = caught.facts().clone();
        facts.error.name = None;
        assert_eq!(logged(&Caught::new(facts, None)), "cannot read it");
    }

    #[test]
    fn splits_a_path_as_the_original_does() {
        for (path, folder, name) in [
            ("/a/b/status.json", "/a/b", "status.json"),
            ("C:\\a\\status.json", "C:\\a", "status.json"),
            ("C:/a\\b/c", "C:/a\\b", "c"),
            ("status.json", "status.json", "status.json"),
            ("/a/b/", "/a/b/", ""),
            ("/a", "", "a"),
        ] {
            assert_eq!((parent_folder(path), last_segment(path)), (folder, name));
        }
    }

    #[test]
    fn a_line_ends_at_one_carriage_return_at_most() {
        assert_eq!(lines_of("a\r\nb\n\n\r\r\nc\r"), ["a", "b", "\r", "c\r"]);
        assert!(lines_of("\r\n\n").is_empty());
    }
}
