//! `src/shared/error-reporting/user-configuration-error.ts`: errors the user can fix, which are not
//! reported.
//!
//! The original has a class and others that extend it. Here each is a type of its own, and
//! [`is_user_configuration_error`] knows them all. An error enum of another crate that has one of them as a
//! variant passes that inner error.

use std::error::Error;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::refusal::is_refusal;
use kangentic_shared_types::text_enum;

/// Something the user set up wrong.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct UserConfigurationError {
    message: String,
}

impl UserConfigurationError {
    /// The name the original's class has, in a report and across IPC.
    pub const NAME: &'static str = "UserConfigurationError";

    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

text_enum! {
    /// Why an agent did not start, when the user has to act.
    pub enum UserSetupFailure {
        LoginRequired = "login_required",
        BadConfiguration = "bad_configuration",
    }
}

/// The line of an agent's output that says what the user has to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSetupMatch {
    pub failure: UserSetupFailure,
    pub line: String,
}

/// An agent that did not start because of its login or its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("Agent setup failure: {failure}")]
pub struct AgentUserSetupError {
    pub failure: UserSetupFailure,
}

impl AgentUserSetupError {
    /// The name the original's class has, in a report and across IPC.
    pub const NAME: &'static str = "AgentUserSetupError";
}

/// Whether the error is one of the user's to fix. It does not look at what the error was caused by.
#[must_use]
pub fn is_user_configuration_error(error: &(dyn Error + 'static)) -> bool {
    error.is::<UserConfigurationError>() || error.is::<AgentUserSetupError>() || is_refusal(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refusal::{RefusalError, SignInRefusedError};
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_names_and_messages() {
        let refusal = RefusalError::new("No.");
        let sign_in = SignInRefusedError::with_cause("No.", UserConfigurationError::new("why"));
        let setup = AgentUserSetupError {
            failure: UserSetupFailure::LoginRequired,
        };
        let setting = UserConfigurationError::new("No.");
        let errors: [(&str, &(dyn Error + 'static)); 4] = [
            (UserConfigurationError::NAME, &setting),
            (AgentUserSetupError::NAME, &setup),
            (RefusalError::NAME, &refusal),
            (SignInRefusedError::NAME, &sign_in),
        ];
        for case in load(env!("CARGO_MANIFEST_DIR"), "user-errors") {
            case.assert_returns(&errors.map(|(name, error)| {
                (
                    name,
                    error.to_string(),
                    is_user_configuration_error(error),
                    is_refusal(error),
                    error.source().map(ToString::to_string),
                )
            }));
        }
        assert!(!is_user_configuration_error(&std::fmt::Error));
    }

    #[test]
    fn reads_a_setup_match() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "user-setup-matches") {
            case.assert_returns(&case.argument::<UserSetupMatch>(0));
        }
    }
}
