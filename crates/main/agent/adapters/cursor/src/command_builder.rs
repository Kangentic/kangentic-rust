//! The command that starts Cursor, and what it is told through its variables.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_agent_launch::hooks::mcp_bridge_script_env;
use kangentic_shared_domain::js;
use kangentic_shared_types::PermissionMode;

use super::hook_config::{CURSOR_HOOK_EVENTS_ENV, CURSOR_WSL_HOOK_FLAG};
use crate::SpawnCommandOptions;
use crate::text::{filled, prompt_argument};

/// `options.prompt`, when there is more than space in it.
fn prompt_text(prompt: Option<&str>) -> Option<&str> {
    prompt.filter(|prompt| !js::trim(prompt).is_empty())
}

/// `cursorKeepsSessionScreen(start)`: whether a start shows Cursor's screen, and not only what a run prints.
pub(super) fn keeps_session_screen(
    permission_mode: PermissionMode,
    non_interactive: bool,
    prompt: Option<&str>,
) -> bool {
    let is_screen_mode = matches!(
        permission_mode,
        PermissionMode::Default | PermissionMode::AcceptEdits | PermissionMode::Plan
    );
    // There is nothing to print without a prompt.
    prompt_text(prompt).is_none() || (!non_interactive && is_screen_mode)
}

fn shows_screen(options: &SpawnCommandOptions) -> bool {
    let prompt = options.prompt.as_deref();
    keeps_session_screen(options.permission_mode, options.non_interactive, prompt)
}

/// The events file of a session that reports through hooks: one with a screen. A run that prints says all itself.
pub(super) fn hooked_events_path(options: &SpawnCommandOptions) -> Option<&str> {
    let resumes = options.resume && filled(options.session_id.as_deref()).is_some();
    filled(options.events_output_path.as_deref()).filter(|_| resumes || shows_screen(options))
}

/// The command, for a model and with the app's tools as they were settled before.
pub(super) fn build_cursor_command(
    options: &SpawnCommandOptions,
    platform: Platform,
    model: &str,
    approves_mcps: bool,
) -> String {
    let shell = options.shell.as_deref();
    let quoted = |argument: &str| quote_arg(argument, shell, platform);
    let there = options.cli_target.as_ref().map(CliTarget::linux_cli_path);
    let mut parts = vec![quoted(there.unwrap_or(&options.agent_path))];
    let mut push =
        |arguments: &[&str]| parts.extend(arguments.iter().map(|argument| (*argument).to_owned()));

    if approves_mcps {
        push(&["--approve-mcps"]);
    }
    let shows_screen = shows_screen(options);
    match options.permission_mode {
        // Cursor asks whether it may trust the folder, as it asks for everything else.
        PermissionMode::Default if shows_screen => {}
        PermissionMode::AcceptEdits if shows_screen => push(&["--trust", "--force"]),
        PermissionMode::Plan if shows_screen => push(&["--trust", "--mode", "plan"]),
        _ => push(&["--trust"]),
    }
    if let Some(session_id) = filled(options.session_id.as_deref()) {
        push(&[&format!("--resume={}", quoted(session_id))]);
        if options.resume {
            return parts.join(" ");
        }
    }
    if let Some(prompt) = prompt_text(options.prompt.as_deref()) {
        if !shows_screen {
            push(&["-p"]);
        }
        push(&[&prompt_argument(prompt, shell, platform)]);
    }
    if !model.is_empty() {
        push(&["--model", &quoted(model)]);
    }
    if !shows_screen {
        push(&["--output-format", "stream-json"]);
    }
    parts.join(" ")
}

/// `buildEnv(options)`: the variables of a session, `None` when it needs none.
pub(super) fn cursor_env(
    options: &SpawnCommandOptions,
    platform: Platform,
) -> Option<IndexMap<String, String>> {
    let place = options.place();
    let mut env = IndexMap::new();
    if let Some(events_path) = hooked_events_path(options) {
        let value = if place.is_some() {
            CURSOR_WSL_HOOK_FLAG
        } else {
            events_path
        };
        env.insert(CURSOR_HOOK_EVENTS_ENV.to_owned(), value.to_owned());
    }
    if let Some(connection) = options.mcp_connection() {
        env.insert(KANGENTIC_MCP_URL_ENV.to_owned(), connection.url.to_owned());
        env.insert(
            KANGENTIC_MCP_TOKEN_ENV.to_owned(),
            connection.token.to_owned(),
        );
        if let Some(place) = place
            && let Some(events_path) = filled(options.events_output_path.as_deref())
        {
            env.extend(mcp_bridge_script_env(
                &platform.dirname(events_path),
                place,
                platform,
            ));
        }
    }
    (!env.is_empty()).then_some(env)
}

/// The model a command names as its last option.
pub(super) fn model_of_command(command: &str) -> Option<String> {
    static MODEL_FLAG: LazyLock<JsRegex> = LazyLock::new(|| {
        let source = r#"\s--model\s+(?:"([^"]*)"|'([^']*)'|([^\s"']+))(?:\s+--output-format\s+stream-json)?\s*$"#;
        JsRegex::new(source, "")
    });
    let found = MODEL_FLAG.captures(command)?;
    let value = (1..=3).find_map(|group| found.get(group))?;
    filled(Some(js::trim(value.as_str()))).map(str::to_owned)
}
