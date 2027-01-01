//! `startup-failure.ts`: what a Claude Code that ended at once says about it, and the screens it waits on.

use kangentic_agent_launch::terminal::{
    FINAL_LINES, FINAL_OUTPUT_TAIL_CHARACTERS, StartupScreenWords, final_lines_of,
    identify_login_failure, named_startup_screen, screen_ends_with_prompt,
};
use kangentic_error_reporting::user_configuration_error::{UserSetupFailure, UserSetupMatch};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::readable_terminal_text;
use kangentic_shared_types::AgentStartupScreen;

use crate::pattern;

pattern!(
    RESUME_NOT_FOUND,
    r"No conversation found with session ID:?\s*([0-9a-fA-F-]{8,})?"
);

const LOGIN_SENTENCES: [&str; 7] = [
    "Not logged in · Please run /login",
    "Login expired · Please run /login",
    "OAuth token revoked · Please run /login",
    "Login reached its time limit · Please run /login",
    "Invalid API key · Fix external API key",
    "Invalid auth token · Fix external auth token",
    "Authentication required · Sign in again to continue",
];

/// Claude Code refuses this as root, for a flag that only allows the mode as well.
const ROOT_BYPASS_REFUSED: &str =
    "--dangerously-skip-permissions cannot be used with root/sudo privileges";

/// Each is drawn before Claude tells of its start, and before it takes the whole screen. At the trust prompt and the
/// warning a bare Enter ends Claude, and at the question about one MCP server it starts Claude without that server.
const STARTUP_SCREENS: [StartupScreenWords<'static>; 5] = [
    StartupScreenWords {
        screen: AgentStartupScreen::BypassWarning,
        words: &[
            "WARNING: Claude Code running in Bypass Permissions mode",
            "No, exit",
            "Yes, I accept",
            "Enter to confirm · Esc to cancel",
        ],
    },
    StartupScreenWords {
        screen: AgentStartupScreen::TrustPrompt,
        words: &[
            "Quick safety check: Is this a project you created or one you trust?",
            "No, exit",
            "Yes, I trust this folder",
            "Enter to confirm · Esc to cancel",
        ],
    },
    // The same since Claude 2.1.358.
    StartupScreenWords {
        screen: AgentStartupScreen::TrustPrompt,
        words: &[
            "Trust this folder?",
            "No, exit",
            "Yes, I trust this folder",
            "Enter to confirm · Esc to cancel",
        ],
    },
    StartupScreenWords {
        screen: AgentStartupScreen::McpApproval,
        words: &[
            "New MCP server found in this project",
            "Use this MCP server",
            "Continue without using this MCP server",
            "Enter to confirm · Esc to reject",
        ],
    },
    StartupScreenWords {
        screen: AgentStartupScreen::McpApproval,
        words: &[
            "new MCP servers found in this project",
            "Select any you wish to enable",
            "Enable selected",
            "Space to select · Esc to reject all",
        ],
    },
];

const ACCOUNT_PROMPT_WORDS: [&str; 4] = [
    "This session belongs to another account",
    "Exit Claude Code",
    "Change login",
    "enter to confirm · esc to exit",
];

fn root_bypass_refusal_line(final_output: &str) -> Option<String> {
    let mut lines = final_lines_of(final_output, FINAL_LINES).into_iter();
    lines.find(|line| line.starts_with(ROOT_BYPASS_REFUSED))
}

/// `describeClaudeStartupFailure(finalOutput, exitCode)`. The exit code says nothing more.
#[must_use]
pub fn describe_claude_startup_failure(final_output: &str) -> Option<String> {
    if root_bypass_refusal_line(final_output).is_some() {
        let refused = "Claude Code will not allow skipping permission checks when it runs as root. Use a permission mode other than Bypass here, or connect to the host as another user.";
        return Some(refused.to_owned());
    }
    let text = readable_terminal_text(js::last_units(final_output, FINAL_OUTPUT_TAIL_CHARACTERS));
    let missing = RESUME_NOT_FOUND.captures(&text)?;
    let which = missing
        .get(1)
        .map(|id| format!(" (session {})", &id.as_str()[..8]));
    let which = which.unwrap_or_default();
    Some(format!(
        "Claude Code found no conversation to resume{which}. Its transcript was cleaned up or the project folder moved. Move the task to To Do and back to start fresh."
    ))
}

/// `claudeNamesMissingConversation(finalOutput, agentSessionId)`
#[must_use]
pub fn claude_names_missing_conversation(final_output: &str, agent_session_id: &str) -> bool {
    let expected = format!("No conversation found with session ID: {agent_session_id}");
    final_lines_of(final_output, FINAL_LINES).contains(&expected)
}

/// `identifyClaudeUserSetupFailure(finalOutput)`: what only the user can put right.
#[must_use]
pub fn identify_claude_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
    let login = identify_login_failure(final_output, |line| LOGIN_SENTENCES.contains(&line));
    login.or_else(|| {
        Some(UserSetupMatch {
            failure: UserSetupFailure::BadConfiguration,
            line: root_bypass_refusal_line(final_output)?,
        })
    })
}

/// `claudeNamesStartupScreen(finalOutput)`
#[must_use]
pub fn claude_names_startup_screen(final_output: &str) -> Option<AgentStartupScreen> {
    named_startup_screen(final_output, &STARTUP_SCREENS)
}

/// `claudePromptHoldingKeys(screen)`: what a prompt that takes the keys is about.
#[must_use]
pub fn claude_prompt_holding_keys(screen: &str) -> Option<&'static str> {
    screen_ends_with_prompt(screen, &ACCOUNT_PROMPT_WORDS)
        .then_some("the agent is asking which account to use")
}
