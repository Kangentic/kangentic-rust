//! What can go wrong in an import, by the class the original throws.
//!
//! The classes matter beyond this crate: error reports leave some out by their name, a refusal is shown to
//! the user as it is, and a lookup answers "unavailable" for some and passes the others on.

use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, is_runtime_defect,
};
use thiserror::Error;

/// A failure of an import, a sign-in or a lookup. Its text is the original's `message`.
///
/// It can be cloned, because callers that wait for one token renewal all get its failure.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum BoardError {
    /// `RefusalError`: something the user can put right, such as a wrong link. Never reported.
    #[error("{0}")]
    Refusal(String),
    /// A provider's command line tool that is missing or not signed in: `GhUnavailableError`,
    /// `AzUnavailableError`.
    #[error("{message}")]
    CliUnavailable {
        /// The original's class.
        name: &'static str,
        /// What to show.
        message: String,
    },
    /// A provider's command line tool that may answer the next time: `GhTransientError`, `AzTransientError`.
    #[error("{message}")]
    CliTransient {
        /// The original's class.
        name: &'static str,
        /// What to show.
        message: String,
    },
    /// `GhPrCreateError`: `gh` refused to create the pull request, and `output` says why.
    #[error("gh refused to create the pull request")]
    PullRequestRefused {
        /// What `gh` printed.
        output: String,
    },
    /// A service answered with an error: `LinearError`, `TrelloError` and their like.
    #[error(transparent)]
    Service(#[from] ServiceError),
    /// A program ended badly, or did not start.
    #[error(transparent)]
    Command(#[from] CommandFailure),
    /// A request got no answer.
    #[error(transparent)]
    Network(#[from] NetworkFailure),
    /// `LoopbackSignInFailure`: a sign-in in the browser that cannot be finished, with a text for the user.
    #[error("{0}")]
    SignInFailed(String),
    /// A defect, or an answer that does not have the shape the code relies on.
    #[error("{message}")]
    Defect {
        /// The original's class.
        kind: DefectKind,
        /// The original's text, where it is known.
        message: String,
    },
    /// A plain `Error`.
    #[error("{0}")]
    Other(String),
}

/// JavaScript's own error classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefectKind {
    /// Reading into a value that is not there.
    Type,
    /// A value out of its range.
    Range,
    /// A name that does not exist.
    Reference,
    /// JSON that does not parse.
    Syntax,
}

/// A service's own answer that something is wrong.
#[derive(Debug, Clone, PartialEq, Error)]
#[error("{message}")]
pub struct ServiceError {
    /// The original's class, such as `LinearError`.
    pub name: &'static str,
    /// What the service said, or a line with the status.
    pub message: String,
    /// The HTTP status.
    pub status: u16,
    /// The service's own code.
    pub code: Option<String>,
    /// How long the service asked to wait, in milliseconds.
    pub retry_after_ms: Option<f64>,
}

/// A program that ended badly, was stopped, or did not start.
#[derive(Debug, Clone, PartialEq, Default, Error)]
#[error("{message}")]
pub struct CommandFailure {
    /// `Command failed: ` with the command line, and what it printed.
    pub message: String,
    /// What it printed on its error stream. `None` when it never ran.
    pub stderr: Option<String>,
    /// How it ended.
    pub code: Option<CommandCode>,
    /// Whether it was stopped, at its time limit.
    pub killed: bool,
}

/// How a program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandCode {
    /// Its exit code.
    Exit(i64),
    /// Why it did not start, such as `ENOENT`.
    Name(String),
}

/// A request that got no answer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NetworkFailure {
    /// The connection failed or broke, with the operating system's name for it, such as `ENOTFOUND`.
    #[error("fetch failed")]
    Failed {
        /// The name, when there is one.
        code: Option<String>,
    },
    /// No answer in time.
    #[error("The operation was aborted due to timeout")]
    TimedOut,
}

impl BoardError {
    /// A refusal with this text.
    pub fn refusal(message: impl Into<String>) -> Self {
        Self::Refusal(message.into())
    }

    /// The defect JavaScript raises when an answer does not have the fields the code reads.
    pub fn unexpected_shape(message: impl Into<String>) -> Self {
        Self::Defect {
            kind: DefectKind::Type,
            message: message.into(),
        }
    }

    /// JSON that does not parse. The text is not JavaScript's, which quotes its input.
    pub fn unreadable_json(error: &serde_json::Error) -> Self {
        Self::Defect {
            kind: DefectKind::Syntax,
            message: error.to_string(),
        }
    }

    /// The name of the original's class.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Refusal(_) => "RefusalError",
            Self::SignInFailed(_) => "LoopbackSignInFailure",
            Self::CliUnavailable { name, .. } | Self::CliTransient { name, .. } => name,
            Self::PullRequestRefused { .. } => "GhPrCreateError",
            Self::Service(error) => error.name,
            Self::Network(NetworkFailure::TimedOut) => "TimeoutError",
            Self::Network(NetworkFailure::Failed { .. })
            | Self::Defect {
                kind: DefectKind::Type,
                ..
            } => "TypeError",
            Self::Defect { kind, .. } => match kind {
                DefectKind::Type => "TypeError",
                DefectKind::Range => "RangeError",
                DefectKind::Reference => "ReferenceError",
                DefectKind::Syntax => "SyntaxError",
            },
            Self::Command(_) | Self::Other(_) => "Error",
        }
    }

    /// What an error report starts from.
    #[must_use]
    pub fn caught(&self) -> CaughtError {
        CaughtError {
            name: Some(self.name().to_owned()),
            message: self.to_string(),
            ..CaughtError::default()
        }
    }

    /// Whether this is something the user can put right.
    #[must_use]
    pub const fn is_refusal(&self) -> bool {
        matches!(self, Self::Refusal(_))
    }

    /// `isRuntimeDefect`. A failed connection is one too, because `fetch` throws a `TypeError` for it.
    #[must_use]
    pub fn is_runtime_defect(&self) -> bool {
        is_runtime_defect(&self.caught())
    }

    /// The service's answer, when this is one.
    #[must_use]
    pub const fn service(&self) -> Option<&ServiceError> {
        match self {
            Self::Service(error) => Some(error),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report is grouped by the name, which is JavaScript's for the same fault.
    #[test]
    fn a_fault_of_the_program_keeps_the_name_it_has_in_javascript() {
        for (kind, name) in [
            (DefectKind::Type, "TypeError"),
            (DefectKind::Range, "RangeError"),
            (DefectKind::Reference, "ReferenceError"),
        ] {
            let message = String::new();
            assert_eq!(BoardError::Defect { kind, message }.name(), name);
        }
    }
}
