//! What the session manager asks of an agent, beyond what the start of its terminal needs.

use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{AgentStartupScreen, StartupScreenFacts};

/// The parts of `AgentParser` that this crate reads and `pty-lifecycle` does not. An agent that lacks one
/// keeps the default.
pub trait SessionAgent: AgentParser {
    /// `identifyUserSetupFailure`: its own words for a failure that is the user's to fix.
    fn identify_user_setup_failure(&self, _final_output: &str) -> Option<UserSetupMatch> {
        None
    }

    /// `namesMissingConversation`: it says that it does not have the conversation it was to go on with.
    fn names_missing_conversation(&self, _final_output: &str, _agent_session_id: &str) -> bool {
        false
    }

    /// `namesStartupScreen`: the screen it shows before it takes a prompt.
    fn names_startup_screen(&self, _final_output: &str) -> Option<AgentStartupScreen> {
        None
    }

    /// `startupScreenWaitsOnUser`
    fn startup_screen_waits_on_user(&self, _screen: AgentStartupScreen, _facts: &StartupScreenFacts) -> bool {
        false
    }

    /// `runtime.streamOutput.recordsEveryTurn`: a version of it that notes each turn in its records, so none
    /// noted means none ran.
    fn records_every_turn(&self, _cli_version: Option<&str>) -> bool {
        false
    }
}
