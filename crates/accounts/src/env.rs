//! The environment variables a session starts with.

use kangentic_agent_common::shared::child_env::Environment;

/// What the agent's adapter sets (`buildEnv`), with the account's own variables over it. `None` when neither sets any.
#[must_use]
pub fn build_session_env(
    adapter_env: Option<Environment>,
    account_env: Option<&Environment>,
) -> Option<Environment> {
    let Some(account_env) = account_env.filter(|env| !env.is_empty()) else {
        return adapter_env;
    };
    let mut env = adapter_env.unwrap_or_default();
    env.extend(
        account_env
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    Some(env)
}
