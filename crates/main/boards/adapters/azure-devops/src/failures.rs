//! What a failed run of `az` means.

use std::sync::LazyLock;

use kangentic_boards_shared::error::{BoardError, CommandCode, CommandFailure};
use kangentic_shared_domain::js::{SPACE, trim};
use regex::Regex;
use thiserror::Error;

use crate::js::{ANY, pattern};

pub(super) const OUTPUT_UNREADABLE: &str =
    "The Azure DevOps CLI answered with output Kangentic could not read. Try again.";
pub(super) const OUTPUT_EMPTY: &str = "The Azure DevOps CLI answered with nothing. Try again.";
/// The code of a work item that is not there.
const WORK_ITEM_NOT_FOUND: &str = "TF401232";
/// The code of a project that is not there.
const PROJECT_NOT_FOUND: &str = "TF200016";
/// The codes of a missing sign-in.
const SIGN_IN: [&str; 2] = ["TF400813", "VS30063"];

/// `AzUnavailableError`: `az` is missing, not signed in, or lacks its extension.
pub(super) fn unavailable(message: impl Into<String>) -> BoardError {
    BoardError::CliUnavailable {
        name: "AzUnavailableError",
        message: message.into(),
    }
}

/// `AzTransientError`: it may work the next time.
pub(super) fn transient(message: impl Into<String>) -> BoardError {
    BoardError::CliTransient {
        name: "AzTransientError",
        message: message.into(),
    }
}

/// Why a pull request was not created.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum AzureCreateError {
    /// `AzPrCreateError`: Azure DevOps refused it, and `output` says why.
    #[error("Azure DevOps refused to create the pull request")]
    Refused {
        /// What `az` printed.
        output: String,
    },
    /// Azure DevOps could not be asked.
    #[error(transparent)]
    NotAsked(#[from] BoardError),
}

enum Cause {
    Unavailable,
    Transient,
    Other,
}

/// How a program ended. Any other failure has nothing of it.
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

    fn stderr_without_urls(&self) -> String {
        static URL: LazyLock<Regex> = LazyLock::new(|| pattern(&format!("https?://[^{SPACE}]+")));
        URL.replace_all(self.stderr, "").into_owned()
    }

    fn lines(&self) -> impl Iterator<Item = &'error str> {
        self.stderr
            .split('\n')
            .map(trim)
            .filter(|line| !line.is_empty())
    }

    /// `stderrReasonLine`, after a line break: the first line that starts with `error`, or else the first.
    fn detail(&self) -> String {
        static ERROR_LINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?i-u:error\b)"));
        self.lines()
            .find(|line| ERROR_LINE.is_match(line))
            .or_else(|| self.lines().next())
            .map(|reason| format!("\n{reason}"))
            .unwrap_or_default()
    }

    /// `classifyAzError`
    fn cause(&self, text: &str) -> Cause {
        static NOT_READY: LazyLock<Regex> = LazyLock::new(|| {
            pattern(concat!(
                "(?i-u:is not recognized as an internal or external command|command not found",
                r"|az extension add|azure-devops(?u:[^\n\r\u{2028}\u{2029}])*extension",
                r"|extension(?u:[^\n\r\u{2028}\u{2029}])*azure-devops",
                "|is misspelled or not recognized",
                "|az login|AADSTS[0-9]+|refresh token|HTTP 401|Unauthorized|TF400813|VS30063|no subscription)",
            ))
        });
        static BUSY: LazyLock<Regex> = LazyLock::new(|| {
            pattern(concat!(
                "(?i-u:HTTP 4(?:03|29)|HTTP 5[0-9][0-9]|ECONNRESET|ENOTFOUND|EAI_AGAIN|timed? ?out|network|temporar",
                "|ServiceUnavailable|Max retries exceeded|getaddrinfo failed|NameResolutionError",
                r"|requests\.exceptions\.ConnectionError)",
            ))
        });
        if self.killed || self.has_code("ETIMEDOUT") {
            Cause::Transient
        } else if self.has_code("ENOENT") || NOT_READY.is_match(text) {
            Cause::Unavailable
        } else if BUSY.is_match(text) {
            Cause::Transient
        } else {
            Cause::Other
        }
    }
}

/// `AZ_SERVER_CODE_PATTERN`: the codes Azure DevOps Server starts its refusals with.
fn server_codes(text: &str) -> impl Iterator<Item = &str> {
    static SERVER_CODE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?-u:\b)(?:TF|VS)[0-9]{5,6}(?-u:\b)"));
    SERVER_CODE.find_iter(text).map(|code| code.as_str())
}

/// `azErrorToThrow`: why a pull request could not be read. `None` when `az` answered that there is none.
///
/// The original searches the command line too, so a branch named `network` counts as a failed connection.
pub(super) fn read_failure(error: &BoardError) -> Option<BoardError> {
    let (message, run) = (error.to_string(), Run::of(error));
    match run.cause(&format!("{message}\n{}", run.stderr)) {
        Cause::Unavailable => Some(unavailable(format!(
            "Azure CLI unavailable for PR lookup. Check: az login, az extension add --name azure-devops\n{message}"
        ))),
        Cause::Transient => Some(transient(format!(
            "Temporary Azure DevOps error - try again.\n{message}"
        ))),
        Cause::Other => None,
    }
}

/// What `az` said of its own accord in a failed import: no address, and not the part of the query it repeats.
fn own_words(run: &Run<'_>) -> String {
    static QUERY_ECHO: LazyLock<Regex> =
        LazyLock::new(|| pattern(&format!("(?i-u:The error is caused by){ANY}*")));
    QUERY_ECHO
        .replace_all(&run.stderr_without_urls(), "")
        .into_owned()
}

/// `importAzErrorToThrow`: a failed import with a text for the user, or the failure as it was.
///
/// The original has a class of its own for a project that is not there, `AzProjectNotFoundError`. It is
/// treated as every refusal is: shown, and never reported.
pub(super) fn import_failure(error: BoardError) -> BoardError {
    static NO_PROJECT: LazyLock<Regex> =
        LazyLock::new(|| pattern("(?i-u:The project specified is not found in hierarchy)"));
    let run = Run::of(&error);
    let (words, detail) = (own_words(&run), run.detail());
    if NO_PROJECT.is_match(&words) || server_codes(&words).any(|code| code == PROJECT_NOT_FOUND) {
        return BoardError::refusal(format!(
            "Azure DevOps cannot find this project. Check the source's organization and project.{detail}"
        ));
    }
    if server_codes(&words).any(|code| !SIGN_IN.contains(&code)) {
        return error;
    }
    match run.cause(&words) {
        Cause::Unavailable => unavailable(format!(
            "Azure CLI is not signed in or lacks the azure-devops extension. Run: az login, or az extension add --name azure-devops{detail}"
        )),
        Cause::Transient => transient(format!("Azure DevOps did not answer. Try again.{detail}")),
        Cause::Other => error,
    }
}

/// `azServerCode`: the code Azure DevOps refused an import or the lookup of a title with, for a report of
/// that failure. `none` when it gave none.
///
/// The original keeps it on the error. For the title it also looks where [`own_words`] does not, in the
/// addresses and in the query, which a title's lookup does not have.
#[must_use]
pub fn azure_server_code(error: &BoardError) -> Option<String> {
    let BoardError::Command(_) = error else {
        return None;
    };
    let words = own_words(&Run::of(error));
    let code = server_codes(&words).find(|code| !SIGN_IN.contains(code));
    Some(code.unwrap_or("none").to_owned())
}

/// Whether `az` says that there is no such work item.
pub(super) fn is_missing_work_item(error: &BoardError) -> bool {
    server_codes(Run::of(error).stderr).any(|code| code == WORK_ITEM_NOT_FOUND)
}

/// `createPrAzErrorToThrow`
pub(super) fn create_failure(error: &BoardError) -> AzureCreateError {
    let run = Run::of(error);
    let words = run.stderr_without_urls();
    if !server_codes(&words).any(|code| !SIGN_IN.contains(&code)) {
        match run.cause(&words) {
            // The original turns an object into text when `az` printed nothing, so this is what it shows.
            Cause::Transient => {
                return transient(run.lines().next().unwrap_or("[object Object]")).into();
            }
            Cause::Unavailable => {
                return unavailable(
                    "Azure CLI is not ready. Check: az login, az extension add --name azure-devops",
                )
                .into();
            }
            Cause::Other => {}
        }
    }
    let output = match trim(run.stderr) {
        "" => "az exited with no message",
        output => output,
    };
    AzureCreateError::Refused {
        output: output.to_owned(),
    }
}

/// `describeAzFailure`: one line for a log.
pub(super) fn describe(error: &BoardError) -> String {
    match Run::of(error).lines().next() {
        Some(line) => line.to_owned(),
        None => error
            .to_string()
            .split('\n')
            .next()
            .unwrap_or_default()
            .to_owned(),
    }
}
