//! A caught error, as a report reads it.
//!
//! The original reads whatever fields an error object happens to have, and remembers which objects it has
//! reported. A Rust error has neither, so the code that catches one says what it knows in [`Facts`], and
//! passes on the same [`Caught`]. Its clones share the marks.

use std::error::Error;
use std::fmt;
use std::panic::Location;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::Number;
use serde::Deserialize;

/// What is known of a caught error. A field nobody knows stays out of the report.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Facts {
    #[serde(flatten)]
    pub error: CaughtError,
    /// `isUserConfigurationError`: a refusal the user can do something about. It is never reported.
    pub is_user_configuration: bool,
    /// Why git refused, as a fixed word.
    pub git_cause: Option<String>,
    /// What the system said, beside a [`git_cause`](Self::git_cause).
    pub os_reason: Option<String>,
    /// What kind of text git wrote as an error: `empty`, `fatal_line`, `error_line` or `other_text`.
    pub stderr_kind: Option<String>,
    pub git_subcommand: Option<String>,
    /// What kind of file `git` is: `exe`, `script_shim` or `other`.
    pub git_binary: Option<String>,
    /// `TF51005`, or `none`.
    pub az_server_code: Option<String>,
    pub exit_code: Option<Number>,
    pub signal: Option<String>,
    pub timed_out: Option<bool>,
    /// Whether it is a rejection of `execFile`, whose numeric code is an exit code. The original tells by
    /// its `killed` member.
    pub killed: Option<bool>,
    /// For a `WorktreeSetupScriptError`: the script ran and said no.
    pub plain_exit: bool,
    /// For a `PasteSubmitError`.
    #[serde(rename = "facts")]
    pub paste: Option<PasteFacts>,
}

/// What a paste that failed saw. The words are fixed, and any other is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PasteFacts {
    pub reason: Option<String>,
    pub first_window_takes_data: Option<bool>,
    pub retried: Option<bool>,
    pub paste_mode_off: Option<bool>,
    pub settle_output: Option<bool>,
    pub first_window_bytes: Option<String>,
    pub retry_window_bytes: Option<String>,
}

/// A caught error. A clone is the same error, so what one is marked with, all are.
#[derive(Debug, Clone)]
pub struct Caught(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    facts: Facts,
    cause: Option<Caught>,
    reported: AtomicBool,
    sent: AtomicBool,
}

/// One frame of a stack, written as JavaScript writes it.
pub(crate) fn frame(place: &Location<'_>) -> String {
    format!("\n    at {place}")
}

impl Caught {
    /// An error with no stack gets one frame, the place this is called at, so that two places are still
    /// told apart.
    #[must_use]
    #[track_caller]
    pub fn new(mut facts: Facts, cause: Option<Self>) -> Self {
        if let (Some(name), None) = (&facts.error.name, &facts.error.stack) {
            let place = frame(Location::caller());
            facts.error.stack = Some(format!("{name}: {}{place}", facts.error.message));
        }
        Self(Arc::new(Inner {
            facts,
            cause,
            reported: AtomicBool::new(false),
            sent: AtomicBool::new(false),
        }))
    }

    /// An error of which only its class and message are known.
    #[must_use]
    #[track_caller]
    pub fn named(name: &str, message: &str) -> Self {
        let error = CaughtError {
            name: Some(name.to_owned()),
            message: message.to_owned(),
            ..CaughtError::default()
        };
        Self::new(
            Facts {
                error,
                ..Facts::default()
            },
            None,
        )
    }

    #[must_use]
    pub fn facts(&self) -> &Facts {
        &self.0.facts
    }

    #[must_use]
    pub fn error(&self) -> &CaughtError {
        &self.0.facts.error
    }

    #[must_use]
    pub fn cause(&self) -> Option<&Self> {
        self.0.cause.as_ref()
    }

    /// The error, and the one it wraps.
    pub(crate) fn with_cause(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(self.cause())
    }

    /// Whether this is an error, and not some other thrown value, such as a text.
    #[must_use]
    pub fn is_error(&self) -> bool {
        self.error().name.is_some()
    }

    pub(crate) fn has_name(&self, name: &str) -> bool {
        self.error().name.as_deref() == Some(name)
    }

    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Keeps every other reporter from reporting this error. A thrown text cannot be marked.
    pub fn mark_reported(&self) {
        self.0.reported.store(self.is_error(), Ordering::Relaxed);
    }

    /// Whether a reporter had this error, or the one it wraps.
    #[must_use]
    pub fn is_reported(&self) -> bool {
        self.with_cause()
            .any(|error| error.0.reported.load(Ordering::Relaxed))
    }

    pub(crate) fn mark_sent(&self) {
        self.0.sent.store(self.is_error(), Ordering::Relaxed);
    }

    /// Whether a report of this error, or of the one it wraps, was sent.
    #[must_use]
    pub fn was_sent(&self) -> bool {
        self.with_cause()
            .any(|error| error.0.sent.load(Ordering::Relaxed))
    }
}

impl fmt::Display for Caught {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.error().message)
    }
}

impl Error for Caught {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause().map(|cause| cause as &(dyn Error + 'static))
    }
}
