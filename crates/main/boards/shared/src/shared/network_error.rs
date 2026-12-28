//! Tells a service that said no from one that did not answer.

use crate::error::{BoardError, NetworkFailure};

/// `networkCode`: the operating system's name for a failed connection, or `ETIMEDOUT` for no answer in
/// time. `None` for any other failure.
#[must_use]
pub fn network_code(error: &BoardError) -> Option<&str> {
    match error {
        BoardError::Network(NetworkFailure::TimedOut) => Some("ETIMEDOUT"),
        BoardError::Network(NetworkFailure::Failed { code }) => code.as_deref(),
        _ => None,
    }
}

/// `isNoAnswerStatus`: whether a status says nothing about the thing that was asked for.
#[must_use]
pub const fn is_no_answer_status(status: u16) -> bool {
    matches!(status, 401 | 403 | 408 | 429 | 500..)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_failed_connection() {
        let failed = |code: Option<&str>| {
            BoardError::from(NetworkFailure::Failed {
                code: code.map(str::to_owned),
            })
        };
        assert_eq!(network_code(&failed(Some("ENOTFOUND"))), Some("ENOTFOUND"));
        assert_eq!(network_code(&failed(None)), None);
        assert_eq!(
            network_code(&NetworkFailure::TimedOut.into()),
            Some("ETIMEDOUT")
        );
        assert_eq!(network_code(&BoardError::refusal("ENOTFOUND")), None);
    }

    #[test]
    fn reads_a_status_as_the_original_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "no-answer-status") {
            case.assert_returns(&is_no_answer_status(case.argument(0)));
        }
    }
}
