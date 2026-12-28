//! `startup-failure.ts`: why Grok ended, when the user has to do something about it.

use kangentic_agent_launch::terminal::identify_login_failure;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;

const LOGIN_SENTENCES: [&str; 5] = [
    "Not signed in. Run `grok login` to authenticate (or `grok login --device-code` if no browser is available).",
    "Headless mode requires a grok.com session. Run `grok login` to sign in, or use `grok agent stdio` for API-key access.",
    "Your session has expired. Run `grok login` to sign in again.",
    "Your auth token is invalid or expired. Run `grok login` to re-authenticate.",
    "Your GROK_DEPLOYMENT_KEY is invalid or expired. Please contact a team admin.",
];

/// `identifyGrokUserSetupFailure(finalOutput)`
#[must_use]
pub fn identify_grok_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
    identify_login_failure(final_output, |line| LOGIN_SENTENCES.contains(&line))
}
