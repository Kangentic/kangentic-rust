//! What a failed run of `gh` means.

use std::sync::LazyLock;

use regex::Regex;

use crate::error::{BoardError, CommandCode, CommandFailure};
use crate::js::{NOT_SPACE, pattern, trim};

pub(super) const NOT_INSTALLED: &str = "gh CLI not found. Install it from https://cli.github.com";
pub(super) const OUTPUT_UNREADABLE: &str =
    "The GitHub CLI answered with output Kangentic could not read. Try again.";
pub(super) const OUTPUT_EMPTY: &str = "The GitHub CLI answered with nothing. Try again.";

/// `GhUnavailableError`: `gh` is missing, not signed in, or cannot be used here.
pub(super) fn unavailable(message: impl Into<String>) -> BoardError {
    BoardError::CliUnavailable {
        name: "GhUnavailableError",
        message: message.into(),
    }
}

/// `GhTransientError`: it may work the next time.
pub(super) fn transient(message: impl Into<String>) -> BoardError {
    BoardError::CliTransient {
        name: "GhTransientError",
        message: message.into(),
    }
}

enum Cause {
    Unavailable,
    Transient,
    Other,
}

/// What a failure of a program holds. Any other failure holds nothing of it.
#[derive(Default)]
struct Run<'error> {
    stderr: &'error str,
    code: Option<&'error CommandCode>,
    killed: bool,
}

impl<'error> Run<'error> {
    fn of(error: &'error BoardError) -> Self {
        match error {
            BoardError::Command(CommandFailure {
                stderr,
                code,
                killed,
                ..
            }) => Self {
                stderr: stderr.as_deref().unwrap_or_default(),
                code: code.as_ref(),
                killed: *killed,
            },
            _ => Self::default(),
        }
    }

    fn has_code(&self, name: &str) -> bool {
        matches!(self.code, Some(CommandCode::Name(code)) if code == name)
    }

    fn ran_too_long(&self) -> bool {
        self.killed || self.has_code("ETIMEDOUT")
    }

    fn stderr_without_urls(&self) -> String {
        static URL: LazyLock<Regex> = LazyLock::new(|| pattern(&format!("https?://{NOT_SPACE}+")));
        URL.replace_all(self.stderr, "").into_owned()
    }

    /// The line that says why: the first that starts with `error`, or else the first.
    fn reason(&self) -> Option<&'error str> {
        static ERROR_LINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?i-u:error\b)"));
        let lines = || {
            self.stderr
                .split('\n')
                .map(trim)
                .filter(|line| !line.is_empty())
        };
        lines()
            .find(|line| ERROR_LINE.is_match(line))
            .or_else(|| lines().next())
    }

    /// `classifyGhError`
    fn cause(&self, text: &str) -> Cause {
        static NO_SIGN_IN: LazyLock<Regex> =
            LazyLock::new(|| pattern("(?i-u:HTTP 401|not logged|auth|login)"));
        static BUSY: LazyLock<Regex> = LazyLock::new(|| {
            pattern(concat!(
                "(?i-u:HTTP 4(?:03|29)|HTTP 5[0-9][0-9]|rate limit|ECONNRESET|ENOTFOUND|EAI_AGAIN|ETIMEDOUT",
                "|timed? ?out|network|temporar)",
            ))
        });
        if self.ran_too_long() {
            Cause::Transient
        } else if NO_SIGN_IN.is_match(text) {
            Cause::Unavailable
        } else if BUSY.is_match(text) {
            Cause::Transient
        } else {
            Cause::Other
        }
    }
}

/// `ghErrorToThrow`: why a pull request could not be read. `None` when `gh` answered that there is none.
///
/// The original searches the command line too, so a branch named `network` counts as a failed connection.
pub(super) fn read_failure(error: &BoardError) -> Option<BoardError> {
    static OTHER_HOST: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            "(?i-u:none of the git remotes|no git remotes (?:found|configured)|known GitHub host)",
        )
    });
    static NO_REPOSITORY: LazyLock<Regex> =
        LazyLock::new(|| pattern("(?i-u:not a git repository)"));
    static USAGE: LazyLock<Regex> = LazyLock::new(|| pattern("(?i-u:unknown flag|Usage:)"));
    let (message, run) = (error.to_string(), Run::of(error));
    let text = format!("{message}\n{}", run.stderr);
    if OTHER_HOST.is_match(&text) {
        return Some(unavailable(format!(
            "This repository's git remotes do not point at a GitHub host, so gh cannot resolve a PR here.\n{message}"
        )));
    }
    if NO_REPOSITORY.is_match(&text) {
        return Some(unavailable(format!(
            "This folder is not a git repository, so gh cannot resolve a PR here.\n{message}"
        )));
    }
    if USAGE.is_match(&text) {
        return Some(unavailable(format!(
            "gh rejected the command, so it cannot resolve a PR here.\n{message}"
        )));
    }
    match run.cause(&text) {
        Cause::Unavailable => Some(unavailable(format!(
            "gh CLI not authenticated. Run: gh auth login\n{message}"
        ))),
        Cause::Transient => Some(transient(format!(
            "Temporary GitHub/gh error - try again.\n{message}"
        ))),
        Cause::Other => None,
    }
}

static SIGN_IN_REFUSED: LazyLock<Regex> = LazyLock::new(|| {
    pattern("(?i-u:HTTP 401|Bad credentials|not logged in|authentication token|gh auth login)")
});

/// `importGhErrorToThrow`: a failed import with a text for the user, or the failure as it was.
pub(super) fn import_failure(error: BoardError) -> BoardError {
    let run = Run::of(&error);
    let stderr = run.stderr_without_urls();
    let detail = run
        .reason()
        .map(|reason| format!("\n{reason}"))
        .unwrap_or_default();
    match run.cause(&stderr) {
        Cause::Unavailable if SIGN_IN_REFUSED.is_match(&stderr) => unavailable(format!(
            "gh CLI is not signed in or lacks a scope. Run: gh auth login{detail}"
        )),
        Cause::Transient => transient(format!("GitHub did not answer. Try again.{detail}")),
        Cause::Unavailable | Cause::Other => error,
    }
}

/// `createPrGhErrorToThrow`
pub(super) fn create_failure(error: &BoardError) -> BoardError {
    static NO_ANSWER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            "(?i-u:HTTP 5[0-9][0-9]|HTTP 429|rate limit|ECONNRESET|ENOTFOUND|EAI_AGAIN|could not resolve host",
            "|error connecting|connection (?:refused|reset|timed out))",
        ))
    });
    let run = Run::of(error);
    let stderr = run.stderr_without_urls();
    if run.has_code("ENOENT") {
        return unavailable(NOT_INSTALLED);
    }
    if run.ran_too_long() {
        return transient("GitHub did not answer.");
    }
    if SIGN_IN_REFUSED.is_match(&stderr) {
        return unavailable("gh CLI is not signed in or lacks a scope. Run: gh auth login");
    }
    if NO_ANSWER.is_match(&stderr) {
        return transient(run.reason().unwrap_or("GitHub did not answer."));
    }
    let output = match trim(run.stderr) {
        "" => "gh exited with no message",
        output => output,
    };
    BoardError::PullRequestRefused {
        output: output.to_owned(),
    }
}

/// `describeGhFailure`: one line for a log.
pub(super) fn describe(error: &BoardError) -> String {
    let first_line = Run::of(error)
        .stderr
        .split('\n')
        .map(trim)
        .find(|line| !line.is_empty());
    match first_line {
        Some(line) => line.to_owned(),
        None => error
            .to_string()
            .split('\n')
            .next()
            .unwrap_or_default()
            .to_owned(),
    }
}
