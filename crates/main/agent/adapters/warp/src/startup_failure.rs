//! `startup-failure.ts`

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::identify_login_failure;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;

/// Oz's own words for a login it lacks. Each is a whole line.
static LOGIN_SENTENCES: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    [
        r"^Your API key is invalid\. Please provide a valid key via '--api-key' or the WARP_API_KEY environment variable\.$",
        "^Failed to authenticate with server - please log in via 'oz login', provide an API key via '--api-key <key>', or set the WARP_API_KEY environment variable$",
        r"^You are not logged in - please log in with `.+ login` to continue\.$",
        r"^Your credentials are invalid\. Please log in again with `.+ login`\.$",
        r"^Authentication required\. Log in via '.+ login', provide an API key via '--api-key', or set the WARP_API_KEY environment variable\.$",
    ]
    .map(|pattern| JsRegex::new(pattern, ""))
    .into()
});

/// What the user has to set up, when that is why Oz ended.
#[must_use]
pub fn identify_warp_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
    identify_login_failure(final_output, |line| {
        LOGIN_SENTENCES
            .iter()
            .any(|sentence| sentence.is_match(line))
    })
}
