//! `startup-failure.ts`: why a Codex did not get to its first turn, from what it showed.

use kangentic_agent_launch::terminal::{
    FINAL_LINES, StartupScreenWords, final_lines_of, identify_login_failure, named_startup_screen,
};
use kangentic_shared_content::error_reporting::user_configuration_error::{
    UserSetupFailure, UserSetupMatch,
};
use kangentic_shared_types::{AgentStartupScreen, SpawnHookTrust, StartupScreenFacts};

use super::program_status_parser::codex_open_startup_dialog;
use crate::shared::js_regex;

/// The screens Codex waits on before its first turn, in the words of its source at 0.172.0.
const STARTUP_SCREENS: [StartupScreenWords<'static>; 3] = [
    StartupScreenWords {
        screen: AgentStartupScreen::TrustPrompt,
        words: &[
            "Trust this folder? Codex can read, edit, and run files here",
            "Trust and continue",
        ],
    },
    StartupScreenWords {
        screen: AgentStartupScreen::HooksReview,
        words: &[
            "Hooks need review",
            "Hooks can run outside the sandbox after you trust them.",
            "Trust all and continue",
        ],
    },
    // The last two are its footer, so a prompt that quotes the heading does not match.
    StartupScreenWords {
        screen: AgentStartupScreen::ModelMigration,
        words: &[
            "Codex just got an upgrade. Introducing",
            "enter/esc",
            "quit",
        ],
    },
];

/// `codexNamesStartupScreen(finalOutput)`: by Codex's own record, or else by the words on the screen.
#[must_use]
pub fn codex_names_startup_screen(final_output: &str) -> Option<AgentStartupScreen> {
    codex_open_startup_dialog(final_output)
        .or_else(|| named_startup_screen(final_output, &STARTUP_SCREENS))
}

/// `codexStartupScreenWaitsOnUser(screen, facts)`: whether the screen is the user's to answer.
///
/// A review of hooks is, once Codex trusts the app's own. The app trusts the folder before every launch, so the
/// prompt for that means the app failed.
#[must_use]
pub fn codex_startup_screen_waits_on_user(
    screen: AgentStartupScreen,
    facts: &StartupScreenFacts,
) -> bool {
    match screen {
        AgentStartupScreen::ModelMigration => true,
        AgentStartupScreen::HooksReview => facts.hook_trust == Some(SpawnHookTrust::Confirmed),
        _ => false,
    }
}

/// Codex's words for a login it can no longer refresh.
fn is_login_sentence(line: &str) -> bool {
    js_regex!(
        r"^Your access token could not be refreshed because your refresh token (?:has expired|was already used|was revoked)\. Please log out and sign in again\.$"
    )
    .is_match(line)
        || line == "Your access token could not be refreshed. Please log out and sign in again."
}

/// `identifyCodexUserSetupFailure(finalOutput)`: a login that ended, or a `.codex/config.toml` of the project that
/// Codex cannot read.
#[must_use]
pub fn identify_codex_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
    identify_login_failure(final_output, is_login_sentence).or_else(|| {
        let refused = js_regex!(r"^Error: Error parsing project config file \S");
        let mut lines = final_lines_of(final_output, FINAL_LINES).into_iter();
        let line = lines.find(|line| refused.is_match(line))?;
        Some(UserSetupMatch {
            failure: UserSetupFailure::BadConfiguration,
            line,
        })
    })
}

const RESUME_MISS_LEAD: &str = "ERROR: No saved session found with ID ";

/// `codexNamesMissingConversation(finalOutput, agentSessionId)`: whether Codex says it has no such conversation.
#[must_use]
pub fn codex_names_missing_conversation(final_output: &str, agent_session_id: &str) -> bool {
    let expected = format!("{RESUME_MISS_LEAD}{agent_session_id}.");
    final_lines_of(final_output, FINAL_LINES)
        .iter()
        .any(|line| line.starts_with(&expected))
}

/// `describeCodexStartupFailure(finalOutput, exitCode)`. The exit code says nothing here.
#[must_use]
pub fn describe_codex_startup_failure(final_output: &str) -> Option<String> {
    let lines = final_lines_of(final_output, FINAL_LINES);
    let resume_miss = js_regex!(r"^ERROR: No saved session found with ID ([0-9a-fA-F-]{8,})\.");
    if let Some(id) = lines.iter().find_map(|line| resume_miss.group(line, 1)) {
        return Some(format!(
            "Codex found no conversation to resume (session {}). Its history was cleaned up or moved. Move the task to To Do and back to start fresh.",
            &id[..8]
        ));
    }
    // The conversation is there and Codex cannot read it, so it is not a missing one.
    if lines
        .iter()
        .any(|line| line.starts_with("Error: thread/read failed: "))
    {
        return Some(
            "Codex could not read this conversation's saved history. Move the task to To Do and back to start fresh."
                .to_owned(),
        );
    }
    let UserSetupMatch { failure, line } = identify_codex_user_setup_failure(final_output)?;
    if failure == UserSetupFailure::LoginRequired {
        return Some(format!("Codex needs a new sign-in. {line}"));
    }
    // A narrow terminal wraps the place off the line.
    let position = js_regex!(r": (TOML parse error at line \d+, column \d+)")
        .group(&line, 1)
        .map(|position| format!(" ({position})"))
        .unwrap_or_default();
    Some(format!(
        "Codex could not read this project's .codex/config.toml{position}. Fix the file, then start the task again."
    ))
}
