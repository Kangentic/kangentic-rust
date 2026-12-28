//! `startup-failure.ts`: why Gemini ended, when the user has to do something about it.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::{FINAL_LINES, final_lines_of, identify_login_failure};
use kangentic_shared_content::error_reporting::user_configuration_error::{
    UserSetupFailure, UserSetupMatch,
};

use super::home::gemini_home_directory;
use crate::Machine;

const ERROR_LINE_LEAD: &str = "Error in ";
const FIX_LINE: &str = "Please fix the configuration file(s) and try again.";

fn is_login_sentence(line: &str) -> bool {
    const FIXED: [&str; 3] = [
        "When using Gemini API, you must specify the GEMINI_API_KEY environment variable.",
        "Authentication consent could not be obtained.",
        "Manual authorization is required but the current session is non-interactive. Please run the Gemini CLI in an interactive terminal to log in, provide a GEMINI_API_KEY, or ensure Application Default Credentials are configured.",
    ];
    static NO_METHOD: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            "^Please set an Auth method in your .+ or specify one of the following environment variables before running: GEMINI_API_KEY, GOOGLE_GENAI_USE_VERTEXAI, GOOGLE_GENAI_USE_GCA$",
            "",
        )
    });
    FIXED.contains(&line) || NO_METHOD.is_match(line)
}

fn comparable_path(path: &str, platform: Platform) -> String {
    if platform.is_windows() {
        path.to_lowercase().replace('/', "\\")
    } else {
        path.to_owned()
    }
}

/// `identifyRejectedHomeSettings(finalOutput, homeSettingsPath)`: the line in which the CLI refuses the user's own
/// settings file. Qwen Code, a copy of Gemini, says it in the same words.
#[must_use]
pub fn identify_rejected_home_settings(
    final_output: &str,
    home_settings_path: &str,
    platform: Platform,
) -> Option<UserSetupMatch> {
    let lines = final_lines_of(final_output, FINAL_LINES);
    // The newest line comes first.
    let fix_line = lines.iter().position(|line| line == FIX_LINE)?;
    let error_line = lines.get(fix_line + 1)?;
    let refused_file = comparable_path(error_line.strip_prefix(ERROR_LINE_LEAD)?, platform);
    let home_file = comparable_path(&platform.normalize(home_settings_path), platform);
    let is_home_file = refused_file
        .strip_prefix(&home_file)
        .is_some_and(|rest| rest.starts_with(':'));
    is_home_file.then(|| UserSetupMatch {
        failure: UserSetupFailure::BadConfiguration,
        line: error_line.clone(),
    })
}

/// `identifyGeminiUserSetupFailure(finalOutput)`
#[must_use]
pub fn identify_gemini_user_setup_failure(
    machine: &Machine,
    final_output: &str,
) -> Option<UserSetupMatch> {
    identify_login_failure(final_output, is_login_sentence).or_else(|| {
        let platform = machine.platform;
        let settings = platform.join(&[&gemini_home_directory(machine, None), "settings.json"]);
        identify_rejected_home_settings(final_output, &settings, platform)
    })
}
