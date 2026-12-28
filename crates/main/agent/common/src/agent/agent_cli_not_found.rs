//! `agent-cli-not-found.ts`: the error of a start whose agent is not installed.

use kangentic_shared_content::error_reporting::user_configuration_error::UserConfigurationError;

/// `agentCliNotFoundMessage(displayName)`
#[must_use]
pub fn agent_cli_not_found_message(display_name: &str) -> String {
    format!("{display_name} not found on PATH. Install it, or set its path in Settings > Agent.")
}

/// `AgentCliNotFoundError`. The original extends `UserConfigurationError`, which a report skips. Here a
/// caller that classifies an error passes [`Self::as_user_configuration_error`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{error}")]
pub struct AgentCliNotFoundError {
    error: UserConfigurationError,
    agent_name: String,
    display_name: String,
}

impl AgentCliNotFoundError {
    /// The name the original's class has, in a report and across IPC.
    pub const NAME: &'static str = "AgentCliNotFoundError";

    #[must_use]
    pub fn new(agent_name: impl Into<String>, display_name: impl Into<String>) -> Self {
        let display_name = display_name.into();
        Self {
            error: UserConfigurationError::new(agent_cli_not_found_message(&display_name)),
            agent_name: agent_name.into(),
            display_name,
        }
    }

    /// The error it is a kind of.
    #[must_use]
    pub const fn as_user_configuration_error(&self) -> &UserConfigurationError {
        &self.error
    }

    #[must_use]
    pub fn agent_name(&self) -> &str {
        &self.agent_name
    }

    #[must_use]
    pub fn display_name(&self) -> &str {
        &self.display_name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_shared_content::error_reporting::user_configuration_error::is_user_configuration_error;

    #[test]
    fn has_the_message_and_the_kind_of_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "cli-not-found") {
            let error =
                AgentCliNotFoundError::new(case.argument::<String>(0), case.argument::<String>(1));
            case.assert_returns(&(
                agent_cli_not_found_message(error.display_name()),
                error.to_string(),
                AgentCliNotFoundError::NAME,
                error.agent_name(),
                error.display_name(),
                is_user_configuration_error(error.as_user_configuration_error()),
            ));
        }
    }
}
