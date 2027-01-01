//! `hook-manager.ts`: the plugin in a project's folder that tells the app what Goose does.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookCommandError, HookShell};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookCopyError, copy_wsl_hook_script_into, prepare_wsl_hook_transport, wsl_hook_event_command,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    Directive, DirectiveError, extract_detail, extract_tool, extract_tool_id,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::launch::{
    append_path_folder, git_for_windows_bin_candidates, path_key_of, windows_path_folders,
};
use kangentic_shared_types::EventType;
use serde::Serialize;

/// The variable that leads a hook to its session's events. The plugin's file is the same for every session.
pub const GOOSE_EVENTS_PATH_ENV: &str = "KANGENTIC_GOOSE_EVENTS_PATH";
pub const GOOSE_PLUGIN_NAME: &str = "kangentic-goose";
pub const GOOSE_WSL_HOOK_COPY_NAME: &str = "goose-wsl-hook.sh";

/// Goose runs a hook with sh, and on Windows with PowerShell when there is no sh.
const GOOSE_HOOK_SHELL: HookShell = HookShell::ShOrPowerShell;
const GOOSE_HOOK_TIMEOUT_SECONDS: u32 = 10;
const GOOSE_TOOL_DETAIL_FIELDS: [&str; 3] = ["command", "path", "source"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GooseHookAction {
    #[serde(rename = "type")]
    kind: &'static str,
    pub command: String,
    pub timeout: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GooseHookRule {
    pub hooks: Vec<GooseHookAction>,
}

/// The plugin's `hooks.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GooseHooksFile {
    pub hooks: IndexMap<&'static str, Vec<GooseHookRule>>,
}

#[derive(Serialize)]
struct PluginManifest {
    name: &'static str,
    version: &'static str,
    description: &'static str,
}

/// Why the hooks were not written.
#[derive(Debug, thiserror::Error)]
pub enum GooseHookError {
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Command(#[from] HookCommandError),
    #[error(transparent)]
    Directive(#[from] DirectiveError),
    #[error(transparent)]
    Script(#[from] WslHookCopyError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// `gooseWindowsHookPath(environment, exists)`: the `PATH` that lets Goose find an sh for its hooks. `None` when one
/// is on it, or when Git for Windows has none.
pub fn goose_windows_hook_path(
    environment: &Environment,
    exists: impl Fn(&str) -> bool,
) -> Option<(String, String)> {
    let path_key = path_key_of(environment);
    let current_path = environment.get(path_key).map_or("", String::as_str);
    let folders = windows_path_folders(current_path);
    let holds_sh = |folder: &String| exists(&Platform::Windows.join(&[folder, "sh.exe"]));
    if folders.iter().any(holds_sh) {
        return None;
    }
    let candidates = git_for_windows_bin_candidates(environment, &folders, &exists);
    let git_bin = candidates.into_iter().find(holds_sh)?;
    Some((
        path_key.to_owned(),
        append_path_folder(current_path, &git_bin),
    ))
}

/// `buildGooseHooks(eventBridge, eventCommand)`. `event_command` writes the command for an event and its directives.
///
/// # Errors
/// What `event_command` says.
pub fn build_goose_hooks(
    event_command: impl Fn(EventType, &[String]) -> Result<String, GooseHookError>,
) -> Result<GooseHooksFile, GooseHookError> {
    let tool = || -> Result<Vec<String>, DirectiveError> {
        Ok(vec![
            extract_tool("tool_name"),
            extract_tool_id(&["tool_call_id"], None)?,
        ])
    };
    let detail: Directive = extract_detail(&GOOSE_TOOL_DETAIL_FIELDS, Some("tool_input"), None);
    let started = [tool()?, vec![detail?]].concat();
    let events = [
        ("SessionStart", EventType::SessionStart, Vec::new()),
        ("UserPromptSubmit", EventType::Prompt, Vec::new()),
        ("PreToolUse", EventType::ToolStart, started),
        ("PostToolUse", EventType::ToolEnd, tool()?),
        ("PostToolUseFailure", EventType::ToolEnd, tool()?),
        ("Stop", EventType::Idle, Vec::new()),
        ("SessionEnd", EventType::SessionEnd, Vec::new()),
    ];
    let rules = events.into_iter().map(|(hook, event, directives)| {
        let action = GooseHookAction {
            kind: "command",
            command: event_command(event, &directives)?,
            timeout: GOOSE_HOOK_TIMEOUT_SECONDS,
        };
        Ok((
            hook,
            vec![GooseHookRule {
                hooks: vec![action],
            }],
        ))
    });
    let hooks = rules.collect::<Result<_, GooseHookError>>()?;
    Ok(GooseHooksFile { hooks })
}

/// `goosePluginDirectory(directory)`
#[must_use]
pub fn goose_plugin_directory(directory: &str, platform: Platform) -> String {
    platform.join(&[directory, ".agents", "plugins", GOOSE_PLUGIN_NAME])
}

/// Where a Goose that is not on this computer runs, and its session's own folder.
#[derive(Debug, Clone, Copy)]
pub struct GooseHookTransport<'a> {
    pub place: &'a CliPlace,
    pub session_directory: &'a str,
}

/// `writeGooseHooks(directory, wsl)`. A failure is logged, and the terminal's own signs are left to the app.
pub fn write_goose_hooks(
    files: &dyn Files,
    platform: Platform,
    hook: &AgentHook,
    directory: &str,
    transport: Option<GooseHookTransport<'_>>,
) {
    if let Err(error) = try_write(files, platform, hook, directory, transport) {
        let plugin = goose_plugin_directory(directory, platform);
        tracing::error!("[goose] Failed to write hook plugin: {plugin} {error}");
    }
}

fn try_write(
    files: &dyn Files,
    platform: Platform,
    hook: &AgentHook,
    directory: &str,
    transport: Option<GooseHookTransport<'_>>,
) -> Result<(), GooseHookError> {
    let distro_hook = match transport {
        None => None,
        Some(GooseHookTransport {
            place,
            session_directory,
        }) => {
            // The hooks run the folder's copy, because the folder's sessions share one hooks file.
            let mut paths = prepare_wsl_hook_transport(files, session_directory, platform)?;
            paths.script =
                copy_wsl_hook_script_into(files, directory, GOOSE_WSL_HOOK_COPY_NAME, platform)?;
            Some((paths, place))
        }
    };
    let manifest = PluginManifest {
        name: GOOSE_PLUGIN_NAME,
        version: "1.0.0",
        description: "Kangentic activity hooks",
    };
    let plugin = goose_plugin_directory(directory, platform);
    let hooks_directory = platform.join(&[&plugin, "hooks"]);
    files.create_directories(&hooks_directory)?;
    files.write(
        &platform.join(&[&plugin, "plugin.json"]),
        serde_json::to_string_pretty(&manifest)?.as_bytes(),
    )?;
    let hooks = build_goose_hooks(|event, directives| match &distro_hook {
        None => {
            let events_path = format!("env:{GOOSE_EVENTS_PATH_ENV}");
            Ok(hook.event_command(GOOSE_HOOK_SHELL, &events_path, event.as_str(), directives)?)
        }
        Some((paths, place)) => {
            let event = event.as_str();
            Ok(wsl_hook_event_command(
                paths, place, event, directives, platform,
            ))
        }
    })?;
    files.write(
        &platform.join(&[&hooks_directory, "hooks.json"]),
        serde_json::to_string_pretty(&hooks)?.as_bytes(),
    )?;
    Ok(())
}

/// `removeGooseHooks(directory)`. The folders above the plugin go too when nothing else is in them.
pub fn remove_goose_hooks(files: &dyn Files, platform: Platform, directory: &str) {
    let plugin = goose_plugin_directory(directory, platform);
    if let Err(error) = files.remove_tree(&plugin) {
        tracing::error!("[goose] Failed to remove hook plugin: {plugin} {error}");
        return;
    }
    let plugins = platform.dirname(&plugin);
    for folder in [&plugins, &platform.dirname(&plugins)] {
        // Another tool's plugin keeps the folder, and then this fails.
        let _ = files.remove_directory(folder);
    }
}
