//! Stops a session a CLI keeps in the background, which only the home it runs in knows.

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;

use crate::error::AccountError;
use crate::service::AccountService;

/// An adapter's `stopBackgroundSession` for one session, in the environment of an account. `None` is the app's own.
/// True when the CLI stopped it.
pub type StopBackgroundSession<'stop> =
    &'stop (dyn Fn(Option<&Environment>) -> Later<Result<bool, AnyError>> + Send + Sync);

/// Stops the session on the account it ran on, or tries each account when that is not known. It begins when it is
/// first waited for. An adapter without background sessions has nothing to stop, and does not call this.
///
/// # Errors
/// When the adapter failed.
pub async fn stop_background_session_on_account(
    service: Option<&AccountService>,
    agent: &str,
    account_id: Option<&str>,
    stop: StopBackgroundSession<'_>,
) -> Result<bool, AccountError> {
    let envs = service.map(|service| service.envs_for_background_stop(agent, account_id));
    let envs = envs
        .unwrap_or_else(|| Ok(vec![None]))
        .unwrap_or_else(|error| {
            tracing::warn!(
                "[ACCOUNTS] Could not list the accounts to stop a background session on: {error}"
            );
            vec![None]
        });
    for env in &envs {
        if stop(env.as_ref()).await? {
            return Ok(true);
        }
    }
    Ok(false)
}
