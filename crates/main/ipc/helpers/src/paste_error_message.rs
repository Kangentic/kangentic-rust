//! `paste-error-message.ts`: a paste that failed, as whoever sent it reads it.

use kangentic_pty_lifecycle::terminal_submit::SESSION_EXITED_REASON;
use serde::Deserialize;

/// `PasteSubmitError['code']`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasteFailure {
    Aborted,
    Timeout,
    NoSubmissionEvidence,
    Held,
}

/// `translatePasteSubmitError`. `message` is the error's own text.
#[must_use]
pub fn translate_paste_submit_error(
    failure: PasteFailure,
    message: &str,
    held_reason: Option<&str>,
) -> &'static str {
    match failure {
        PasteFailure::Timeout => "Paste timed out - the agent may be busy. Try again.",
        PasteFailure::NoSubmissionEvidence if message.contains("bracketed-paste mode") => {
            "Agent has a permission prompt or modal open. Resolve it in the terminal, then send again."
        }
        PasteFailure::NoSubmissionEvidence => {
            "Paste landed but Enter did not submit. Press Enter in the terminal to submit."
        }
        PasteFailure::Aborted | PasteFailure::Held
            if held_reason == Some(SESSION_EXITED_REASON) =>
        {
            "The agent exited before it took the message. Send it again."
        }
        PasteFailure::Aborted | PasteFailure::Held => "Paste was cancelled.",
    }
}
