//! Accounts, models, effort levels and background commands of any agent.

mod accounts;
mod background_command;
mod effort_levels;
mod model_id;

pub use accounts::*;
pub use background_command::*;
pub use effort_levels::*;
pub use model_id::*;

use kangentic_shared_types::{AppConfigAgent, Number};

/// How many agents may run at once, or `None` when the queue has no limit.
#[must_use]
pub fn agent_session_cap(agent: Option<&AppConfigAgent>) -> Option<Number> {
    agent
        .filter(|agent| agent.max_concurrent_sessions_enabled)
        .map(|agent| agent.max_concurrent_sessions)
}
