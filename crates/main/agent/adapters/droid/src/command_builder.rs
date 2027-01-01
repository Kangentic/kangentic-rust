//! `command-builder.ts`: the command line of a session, and the files it needs.
//!
//! Droid reads MCP servers only from `.factory/mcp.json` in its folder, which all sessions there share. So the app's
//! entry in it names no session, and each session has its own address and token in its environment.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, cli_path_for_target};
use kangentic_agent_common::agent::hooks::browser_policy_hook::browser_policy_command;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, HookCommandError, encode_hook_spec,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookReplyKind, prepare_wsl_hook_transport, wsl_hook_event_command, wsl_hook_reply_command,
};
use kangentic_agent_common::agent::prompt::appended_system_prompt::appended_system_prompt;
use kangentic_agent_common::shared::paths::{quote_arg, to_forward_slash};
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_agent_launch::hooks::{
    KangenticMcpRelay, design_edit_command, design_edit_matcher, kangentic_mcp_relay,
    kangentic_mcp_relay_env,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_types::PermissionMode;
use serde_json::{Map, Value, json};

use super::browser_servers::droid_browser_server_names;
use super::hook_manager::*;
use crate::adapter::{SpawnCommandOptions, filled, quoted_prompt};
use crate::json::{self, Record};
use crate::{Machine, MatchedCommand};

/// The file with a session's hooks, beside its events.
pub const DROID_HOOK_SETTINGS_FILE: &str = "droid-settings.json";

/// The name of the app's server in a CLI's settings.
const SERVER_NAME: &str = "kangentic";

/// The flags Droid has for a mode. None has it ask before each action. It has none that skips every question, so bypass
/// is the highest level.
#[must_use]
pub const fn droid_permission_flags(mode: PermissionMode) -> &'static [&'static str] {
    match mode {
        PermissionMode::Plan | PermissionMode::DontAsk => &["--use-spec"],
        PermissionMode::AcceptEdits => &["--auto", "low"],
        PermissionMode::Auto => &["--auto", "medium"],
        PermissionMode::BypassPermissions => &["--auto", "high"],
        PermissionMode::Default => &[],
    }
}

/// The address and the token of the app's MCP server, when this session gets it. One in a distro or on a host answers
/// through the session's folder, which only a session with an events file has.
#[must_use]
pub fn droid_mcp_wiring(options: &SpawnCommandOptions) -> Option<(&str, &str)> {
    let has_folder = filled(options.events_output_path.as_ref()).is_some();
    options
        .mcp_server()
        .filter(|_| options.cli_target.is_none() || has_folder)
}

#[derive(Debug, thiserror::Error)]
enum HookSettingsError {
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Command(#[from] HookCommandError),
}

/// `{ ...value }`
fn spread(value: Option<&Value>) -> Record {
    match value {
        Some(Value::Object(members)) => members.clone(),
        Some(Value::Array(items)) => {
            let numbered = items.iter().enumerate();
            numbered
                .map(|(index, item)| (index.to_string(), item.clone()))
                .collect()
        }
        Some(Value::String(text)) => {
            // By UTF-16 units, so an emoji makes two members. Rust's text has U+FFFD for each half.
            let numbered = text.encode_utf16().enumerate();
            numbered
                .map(|(index, unit)| (index.to_string(), String::from_utf16_lossy(&[unit]).into()))
                .collect()
        }
        _ => Map::new(),
    }
}

/// Builds the command lines. Everything here blocks.
#[derive(Debug)]
pub struct DroidCommandLines {
    machine: Machine,
    hook: AgentHook,
    /// The app's settings, where the browser hook reads its switch.
    config_path: String,
}

impl DroidCommandLines {
    #[must_use]
    pub fn new(machine: Machine, hook: AgentHook, config_path: String) -> Self {
        Self {
            machine,
            hook,
            config_path,
        }
    }

    fn mcp_file(&self, folder: &str) -> String {
        self.machine.join(&[folder, ".factory", "mcp.json"])
    }

    /// The command that starts a session. It writes the session's hooks and the folder's MCP entry. A session whose
    /// files cannot be written starts without them.
    #[must_use]
    pub fn build(&self, options: &SpawnCommandOptions) -> String {
        let platform = self.machine.platform;
        let place = options.place();
        let shell = options.shell.as_deref();
        let quoted = |argument: &str| quote_arg(argument, shell, platform);
        let cli_path = options
            .cli_target
            .as_ref()
            .map_or(options.agent_path.as_str(), CliTarget::linux_cli_path);
        let mut parts = vec![quoted(cli_path)];

        // The patterns depend on whether the user has an `mcp.json`, so they come before the app's own.
        self.seed_git_excludes(options);
        self.write_mcp_config(options);
        parts.push("--cwd".to_owned());
        parts.push(quoted(&cli_path_for_target(&options.cwd, place, platform)));

        if let Some(settings_path) = self.write_hook_settings(options) {
            parts.push("--settings".to_owned());
            parts.push(match place {
                Some(_) => quoted(&cli_path_for_target(&settings_path, place, platform)),
                None => quoted(&settings_path),
            });
        }
        let flags = droid_permission_flags(options.permission_mode);
        parts.extend(flags.iter().map(|&flag| flag.to_owned()));
        let system_prompt = appended_system_prompt(
            options.system_prompt.as_deref(),
            options.browser_automation_enabled,
        );
        if let Some(system_prompt) = system_prompt.filter(|prompt| !prompt.is_empty()) {
            parts.push("--append-system-prompt".to_owned());
            parts.push(quoted(&system_prompt));
        }
        if let Some(session_id) = filled(options.session_id.as_ref()).filter(|_| options.resume) {
            parts.push("--resume".to_owned());
            parts.push(quoted(session_id));
        }
        parts.extend(quoted_prompt(options, platform));
        parts.join(" ")
    }

    /// Writes the hooks of a session, and answers the file. The hooks only add detail, so a failure is logged and
    /// answers none.
    pub fn write_hook_settings(&self, options: &SpawnCommandOptions) -> Option<String> {
        let events_path = filled(options.events_output_path.as_ref())?;
        let folder = self.machine.platform.dirname(events_path);
        let settings_path = self.machine.join(&[&folder, DROID_HOOK_SETTINGS_FILE]);
        match self.try_write_hook_settings(options, events_path, &folder, &settings_path) {
            Ok(()) => Some(settings_path),
            Err(error) => {
                tracing::warn!(
                    "[droid] Could not write the hook settings file; the session runs without hooks: {settings_path} {error}"
                );
                None
            }
        }
    }

    fn try_write_hook_settings(
        &self,
        options: &SpawnCommandOptions,
        events_path: &str,
        folder: &str,
        settings_path: &str,
    ) -> Result<(), HookSettingsError> {
        let machine = &self.machine;
        let (disk, platform) = (&*machine.disk, machine.platform);
        let place = options.place();
        // The hooks of a Droid elsewhere are commands of Linux, which hand their text to this computer.
        let elsewhere = match place {
            Some(place) => Some((place, prepare_wsl_hook_transport(disk, folder, platform)?)),
            None => None,
        };
        let servers = droid_browser_server_names(machine, &options.cwd, place);
        let browser_spec = droid_browser_policy_spec(servers, &self.config_path);
        let browser_policy = MatchedCommand {
            matcher: browser_spec.matcher(),
            command: match &elsewhere {
                Some((place, paths)) => {
                    let spec = encode_hook_spec(&browser_spec);
                    wsl_hook_reply_command(
                        paths,
                        place,
                        WslHookReplyKind::BrowserPolicy,
                        &spec,
                        platform,
                    )
                }
                None => browser_policy_command(&self.hook, DROID_HOOK_SHELL, &browser_spec)?,
            },
        };
        let design_edit = match &options.edit_folders {
            Some(edit_folders) => {
                let spec = droid_design_edit_spec(machine, edit_folders, place);
                Some(MatchedCommand {
                    matcher: design_edit_matcher(&spec.tools),
                    command: match &elsewhere {
                        Some((place, paths)) => {
                            let spec = encode_hook_spec(&spec);
                            wsl_hook_reply_command(
                                paths,
                                place,
                                WslHookReplyKind::DesignEdit,
                                &spec,
                                platform,
                            )
                        }
                        None => design_edit_command(&self.hook, DROID_HOOK_SHELL, &spec)?,
                    },
                })
            }
            None => None,
        };
        let hook_options = DroidHookOptions {
            capture_prompt_text: options.capture_prompt_text,
            browser_policy: Some(browser_policy),
            design_edit,
        };
        let settings = match &elsewhere {
            Some((place, paths)) => build_droid_hook_settings(
                &|event, directives| {
                    let event = event.as_str();
                    Ok(wsl_hook_event_command(
                        paths, place, event, directives, platform,
                    ))
                },
                &hook_options,
            )?,
            None => {
                let events_path = to_forward_slash(events_path);
                build_droid_hook_settings(
                    &droid_event_command(&self.hook, &events_path),
                    &hook_options,
                )?
            }
        };
        disk.create_directories(folder)?;
        disk.write(settings_path, js::stringify_pretty(&settings).as_bytes())?;
        Ok(())
    }

    /// Hides what the app writes from git. An `mcp.json` that is there may be the user's own, for a commit.
    fn seed_git_excludes(&self, options: &SpawnCommandOptions) {
        if droid_mcp_wiring(options).is_none() {
            return;
        }
        let mut patterns = vec![".kangentic/"];
        if !self.machine.disk.exists(&self.mcp_file(&options.cwd)) {
            patterns.push(".factory/mcp.json");
        }
        ensure_local_git_excludes(
            &*self.machine.disk,
            self.machine.platform,
            &options.cwd,
            &patterns,
        );
    }

    /// The program of the app's entry. `None` when it cannot be prepared.
    fn mcp_relay(&self, options: &SpawnCommandOptions) -> Option<KangenticMcpRelay> {
        let relay = kangentic_mcp_relay(
            &*self.machine.disk,
            self.machine.platform,
            &self.hook,
            options.place(),
            &options.cwd,
            DROID_WSL_HOOK_COPY_NAME,
        );
        relay
            .inspect_err(|error| {
                tracing::warn!(
                    "[droid] Could not prepare the MCP relay; the session runs without Kangentic tools: {error}"
                );
            })
            .ok()
    }

    /// Puts the app's entry beside the servers the user has in the folder's `mcp.json`. A file that would not change is
    /// left alone, because the sessions there have read it.
    ///
    /// A bug kept from the original: a file that is no JSON object is replaced.
    pub fn write_mcp_config(&self, options: &SpawnCommandOptions) {
        if droid_mcp_wiring(options).is_none() {
            return;
        }
        let path = self.mcp_file(&options.cwd);
        let existing_text = self.machine.disk.read_text(&path).ok();
        let mut config = existing_text
            .as_deref()
            .and_then(json::parse_record)
            .unwrap_or_default();
        let Some(relay) = self.mcp_relay(options) else {
            return;
        };
        let mut servers = spread(config.get("mcpServers"));
        servers.insert(
            SERVER_NAME.to_owned(),
            json!({ "type": "stdio", "command": relay.command, "args": relay.args }),
        );
        config.insert("mcpServers".to_owned(), servers.into());
        let text = js::stringify_pretty(&config.into());
        if existing_text.as_ref() == Some(&text) {
            return;
        }
        let disk = &*self.machine.disk;
        let written = disk
            .create_directories(&self.machine.join(&[&options.cwd, ".factory"]))
            .and_then(|()| disk.write(&path, text.as_bytes()));
        if let Err(error) = written {
            tracing::error!("[droid] Failed to write MCP config: {path} {error}");
        }
    }

    /// What the app's entry reads from a session's environment.
    #[must_use]
    pub fn environment(&self, options: &SpawnCommandOptions) -> Option<IndexMap<String, String>> {
        let (url, token) = droid_mcp_wiring(options)?;
        Some(kangentic_mcp_relay_env(url, token))
    }

    /// Takes the app's entry out of a folder's `mcp.json`, and removes a file with nothing else in it.
    pub fn remove_mcp_config(&self, folder: &str) {
        let path = self.mcp_file(folder);
        let disk = &*self.machine.disk;
        let config = disk
            .read_text(&path)
            .ok()
            .as_deref()
            .and_then(json::parse_record);
        let Some(mut config) = config else {
            return;
        };
        let Some(Value::Object(servers)) = config.get_mut("mcpServers") else {
            return;
        };
        if servers.shift_remove(SERVER_NAME).is_none() {
            return;
        }
        if servers.is_empty() {
            config.shift_remove("mcpServers");
        }
        let cleaned = if config.is_empty() {
            match disk.remove_file(&path) {
                Err(error) if is_not_found(&error) => Ok(()),
                removed => removed,
            }
        } else {
            disk.write(&path, js::stringify_pretty(&config.into()).as_bytes())
        };
        if let Err(error) = cleaned {
            tracing::error!("[droid] Failed to clean up MCP config: {path} {error}");
        }
    }
}
