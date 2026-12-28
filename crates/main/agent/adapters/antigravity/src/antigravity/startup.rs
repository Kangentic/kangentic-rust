//! `startup-failure.ts`: the screens agy can open on, and why it may not start.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::{
    StartupScreenWords, identify_login_failure, named_startup_screen,
};
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::AgentStartupScreen;

const STARTUP_SCREENS: [StartupScreenWords<'_>; 3] = [
    StartupScreenWords {
        screen: AgentStartupScreen::SignIn,
        words: &["Select login method:", "Continue with Google", "Navigate"],
    },
    StartupScreenWords {
        screen: AgentStartupScreen::SignIn,
        words: &[
            "No authentication methods available.",
            "ADC authentication failed.",
            "Press ctrl+c or ctrl+d twice to exit.",
        ],
    },
    StartupScreenWords {
        screen: AgentStartupScreen::TrustPrompt,
        words: &[
            "Do you trust the contents of this project?",
            "requires permission to read, edit, and execute files here.",
            "Yes, I trust this folder",
        ],
    },
];

/// `antigravityNamesStartupScreen(finalOutput)`
#[must_use]
pub fn names_startup_screen(final_output: &str) -> Option<AgentStartupScreen> {
    named_startup_screen(final_output, &STARTUP_SCREENS)
}

/// `antigravityStartupScreenWaitsOnUser(screen)`: the app answers the question about trust before agy can ask it.
#[must_use]
pub fn startup_screen_waits_on_user(screen: AgentStartupScreen) -> bool {
    screen == AgentStartupScreen::SignIn
}

/// `identifyAntigravityUserSetupFailure(finalOutput)`
#[must_use]
pub fn identify_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
    static LOGIN_SENTENCES: LazyLock<[JsRegex; 2]> = LazyLock::new(|| {
        [
            r"^Error: authentication required\. Run '.+' to log in(?:, then retry)?\.$",
            r"^Print mode: not logged in and no controlling terminal; cannot complete interactive login$",
        ]
        .map(|sentence| JsRegex::new(sentence, ""))
    });
    identify_login_failure(final_output, |line| {
        LOGIN_SENTENCES
            .iter()
            .any(|sentence| sentence.is_match(line))
    })
}
