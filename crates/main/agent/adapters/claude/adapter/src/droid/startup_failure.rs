//! `startup-failure.ts`

use kangentic_agent_launch::terminal::identify_login_failure;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;

/// Droid's own words for a login it lacks. Each is a whole line.
const LOGIN_SENTENCES: [&str; 4] = [
    "Not authenticated. Please log in using /login or set a valid FACTORY_API_KEY environment variable.",
    "Authentication failed. FACTORY_API_KEY is set but appears to be invalid. Unset it or replace it with a valid key.",
    "Authentication failed. Your login session may have expired. Please log in again using /login.",
    "Authentication failed. Please log in using /login or set a valid FACTORY_API_KEY environment variable.",
];

/// What the user has to set up, when that is why Droid ended.
#[must_use]
pub fn identify_droid_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
    identify_login_failure(final_output, |line| LOGIN_SENTENCES.contains(&line))
}
