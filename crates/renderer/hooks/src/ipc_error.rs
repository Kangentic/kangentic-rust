//! What a toast says of a call to the main process that failed: `lib/ipc-error.ts`.

use std::sync::LazyLock;

use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::reported_failure_marker::{
    has_reported_failure_marker, without_reported_failure_marker,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::SeenByCore;
use kangentic_ui_utils_board::open::FailureFields;
use regex::Regex;

pub use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;

#[expect(
    clippy::expect_used,
    reason = "every pattern here is a constant a test runs"
)]
pub(crate) fn pattern(text: &str) -> Regex {
    // `\s` of JavaScript, which has U+FEFF and not U+0085.
    Regex::new(&text.replace(r"\s", js::SPACE)).expect("a constant pattern")
}

/// What Electron puts in front of an error that crossed from the main process.
static REMOTE_METHOD_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^Error invoking remote method '[^']*':\s*"));
static ERROR_CLASS_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(?:[A-Z][A-Za-z0-9_$]*)?Error:\s*"));
static ERROR_CLASS_NAME: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^((?:[A-Z][A-Za-z0-9_$]*)?Error):\s"));
static LOWERCASE_FIRST_WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[a-z]+(?:\s|[,:;]|$)"));

/// `None` for a thrown value that is no error, and for an error that says nothing.
fn message_without_channel(error: &CaughtError) -> Option<String> {
    if error.name.is_none() || error.message.is_empty() {
        return None;
    }
    let without_channel = REMOTE_METHOD_PREFIX.replace(&error.message, "");
    Some(without_reported_failure_marker(&without_channel).to_owned())
}

/// Whether the main process sent this error to error reporting.
#[must_use]
pub fn ipc_error_was_reported(error: &CaughtError) -> bool {
    error.seen == SeenByCore::Reported
        || (error.name.is_some() && has_reported_failure_marker(&error.message))
}

/// The text of a toast for a failed call.
#[must_use]
pub fn ipc_failure_toast_fields(error: &CaughtError) -> FailureFields {
    ipc_failure_toast_fields_or(error, None, None)
}

/// The same. `reason_fallback` stands in for an error with no text of its own, and `sentence_fallback` for a
/// reason that is empty.
#[must_use]
pub fn ipc_failure_toast_fields_or(
    error: &CaughtError,
    reason_fallback: Option<&str>,
    sentence_fallback: Option<&str>,
) -> FailureFields {
    FailureFields {
        message: as_sentence_or(
            &describe_ipc_error(error, reason_fallback),
            sentence_fallback,
        ),
        reported: ipc_error_was_reported(error),
    }
}

/// The class of the error the main process threw, such as `RefusalError`.
#[must_use]
pub fn ipc_error_class_name(error: &CaughtError) -> Option<String> {
    let without_channel = message_without_channel(error)?;
    let class = ERROR_CLASS_NAME.captures(&without_channel)?;
    Some(class[1].to_owned())
}

/// The error's own text, or `fallback` when it has none. With no fallback that is "Unknown error".
#[must_use]
pub fn describe_ipc_error(error: &CaughtError, fallback: Option<&str>) -> String {
    let own_text = message_without_channel(error)
        .map(|text| js::trim(&ERROR_CLASS_PREFIX.replace(&text, "")).to_owned())
        .filter(|text| !text.is_empty());
    own_text.unwrap_or_else(|| fallback.map_or_else(|| t!("Unknown error"), str::to_owned))
}

/// Starts the text with a capital, when it starts with a plain lowercase word. A path or a file name stays.
#[must_use]
pub fn capitalize_first_word(text: &str) -> String {
    if LOWERCASE_FIRST_WORD.is_match(text) {
        js::capitalize(text)
    } else {
        text.to_owned()
    }
}

/// A reason as a sentence of its own.
#[must_use]
pub fn as_sentence(reason: &str) -> String {
    as_sentence_or(reason, None)
}

/// The same, with `fallback` for an empty reason. With no fallback that is "No reason was given."
#[must_use]
pub fn as_sentence_or(reason: &str, fallback: Option<&str>) -> String {
    let trimmed = js::trim(reason);
    if trimmed.is_empty() {
        return fallback.map_or_else(|| t!("No reason was given."), str::to_owned);
    }
    let mut sentence = capitalize_first_word(trimmed);
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}
