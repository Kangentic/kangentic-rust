//! `command-builder.ts`: the command that starts Gemini, and the settings it reads from the folder.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::{CliTarget, cli_path_for_target, pulled_project_root};
use kangentic_agent_common::agent::mcp_relay_env::{KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV};
use kangentic_agent_common::agent::wsl_hook_transport::{
    WSL_MCP_REQUEST_HEAD, WSL_MCP_TOKEN_ENV, WslHookCopyError, WslHookPaths, copy_wsl_hook_script_into,
    prepare_wsl_hook_transport,
};
use kangentic_agent_common::shared::paths::{is_unix_like_shell, quote_arg, quote_multiline_arg};
use kangentic_agent_launch::git_exclude::{SettingsTrackingLedger, ensure_local_git_excludes};
use kangentic_agent_launch::hooks::{
    KANGENTIC_MCP_BRIDGE_SCRIPT_ENV, KangenticMcpServer, McpServerInput, background_shell_hint_command_for,
    kangentic_mcp_server, mcp_bridge_script_env, wsl_background_shell_hint_command_for,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::PermissionMode;
use serde_json::{Value, json};

use super::hooks::{
    GEMINI_HOOK_SHELL, GeminiHookCall, GeminiHooksError, build_gemini_hooks, gemini_background_command_spec,
    settings_path, strip_kangentic_entries,
};
use crate::json::{Record, members_of, parse_record};
use crate::text::filled;
use crate::{AgentServices, SpawnCommandOptions};

/// The script in a folder's `.kangentic` for a Gemini in a distro or on a host.
pub const GEMINI_WSL_HOOK_COPY_NAME: &str = "gemini-wsl-hook.sh";

/// Why there is no command to start Gemini with.
#[derive(Debug, thiserror::Error)]
pub enum GeminiCommandError {
    /// A file Gemini cannot do without could not be written.
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Script(#[from] WslHookCopyError),
    #[error(transparent)]
    Hooks(#[from] GeminiHooksError),
}

/// `shouldWriteMergedSettings(options)`
pub(super) fn writes_settings(options: &SpawnCommandOptions) -> bool {
    filled(options.events_output_path.as_deref()).is_some() || options.mcp_connection().is_some()
}

/// `buildGeminiEnv(options)`: the folder's settings name these variables, so the token is in no file.
pub(super) fn gemini_environment(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Option<IndexMap<String, String>> {
    let connection = options.mcp_connection()?;
    let platform = services.machine.platform;
    let mut environment = IndexMap::from([
        (KANGENTIC_MCP_URL_ENV.to_owned(), connection.url.to_owned()),
        (KANGENTIC_MCP_TOKEN_ENV.to_owned(), connection.token.to_owned()),
    ]);
    let events_path = filled(options.events_output_path.as_deref());
    if let Some((place, events_path)) = options.place().zip(events_path) {
        let directory = platform.dirname(events_path);
        environment.extend(mcp_bridge_script_env(&directory, place, platform));
    }
    Some(environment)
}

/// One launch, with what it is built from.
pub(super) struct Launch<'a> {
    pub services: &'a AgentServices,
    pub tracking: &'a SettingsTrackingLedger,
    pub options: &'a SpawnCommandOptions,
}

impl Launch<'_> {
    /// `buildGeminiCommand(options)`
    pub(super) fn build(&self) -> Result<String, GeminiCommandError> {
        let (options, platform) = (self.options, self.services.machine.platform);
        let shell = options.shell.as_deref();
        let quoted = |word: &str| quote_arg(word, shell, platform);
        let target = options.cli_target.as_ref();
        let program = target.map_or(options.agent_path.as_str(), CliTarget::linux_cli_path);
        let mut parts = vec![quoted(program)];

        if writes_settings(options) {
            self.seed_git_excludes();
            self.write_merged_settings()?;
        }

        let mode = match options.permission_mode {
            PermissionMode::Plan | PermissionMode::DontAsk => Some("plan"),
            PermissionMode::AcceptEdits | PermissionMode::Auto => Some("auto_edit"),
            PermissionMode::BypassPermissions => Some("yolo"),
            PermissionMode::Default => None,
        };
        if let Some(mode) = mode {
            parts.extend(["--approval-mode".to_owned(), mode.to_owned()]);
        }
        if let Some(session) = filled(options.session_id.as_deref()) {
            let flag = if options.resume {
                "--resume"
            } else {
                "--session-id"
            };
            parts.extend([flag.to_owned(), quoted(session)]);
        }
        for directory in &options.readable_directories {
            let directory = match options.place() {
                Some(place) => cli_path_for_target(directory, Some(place), platform),
                None => directory.clone(),
            };
            parts.extend(["--include-directories".to_owned(), quoted(&directory)]);
        }
        if let Some(model) = filled(options.model.as_deref().map(js::trim)) {
            parts.extend(["--model".to_owned(), quoted(model)]);
        }
        if let Some(prompt) = filled(options.prompt.as_deref()) {
            if options.non_interactive {
                parts.push("-p".to_owned());
            }
            let keeps_double_quotes = filled(shell).map_or(!platform.is_windows(), is_unix_like_shell);
            let prompt = if keeps_double_quotes {
                prompt.to_owned()
            } else {
                prompt.replace('"', "'")
            };
            parts.push(quote_multiline_arg(&prompt, shell, platform));
        }
        Ok(parts.join(" "))
    }

    /// `seedGitExcludes(options)`: the user's own settings file stays in sight of git.
    fn seed_git_excludes(&self) {
        let machine = &self.services.machine;
        let (disk, platform, cwd) = (&*machine.disk, machine.platform, self.options.cwd.as_str());
        let mut patterns = vec![".kangentic/"];
        if !disk.exists(&settings_path(platform, cwd)) {
            patterns.push(".gemini/settings.json");
        }
        ensure_local_git_excludes(disk, platform, cwd, &patterns);
    }

    /// `readBaseSettings(directory)`: what of a settings file is the user's.
    ///
    /// As in the original, a file that is not JSON counts as an empty one, and is then written over.
    fn read_base_settings(&self, directory: &str) -> Result<Record, GeminiHooksError> {
        let machine = &self.services.machine;
        let path = settings_path(machine.platform, directory);
        let settings = machine.disk.read_text(&path).ok();
        let mut settings = settings.as_deref().and_then(parse_record).unwrap_or_default();
        strip_kangentic_entries(&self.services.hook, &mut settings)?;
        Ok(settings)
    }

    /// The hooks of a session that reports its events.
    fn merged_hooks(&self, events_path: &str, existing: &Value) -> Result<Record, GeminiCommandError> {
        let (services, options) = (self.services, self.options);
        let (disk, platform) = (&*services.machine.disk, services.machine.platform);
        let spec = gemini_background_command_spec();
        let is_offered = options.offers_mark_background_service(services);
        let (call, hint) = if let Some(place) = options.place() {
            let session = prepare_wsl_hook_transport(disk, &platform.dirname(events_path), platform)?;
            // Every session of the folder shares the commands, and one session's own script goes with its task.
            // The copy finds the session's folder through its environment.
            let paths = WslHookPaths {
                script: copy_wsl_hook_script_into(disk, &options.cwd, GEMINI_WSL_HOOK_COPY_NAME, platform)?,
                ..session
            };
            let hint = wsl_background_shell_hint_command_for(is_offered, spec, &paths, place, platform);
            let call = GeminiHookCall::Script {
                paths,
                place,
                platform,
            };
            (call, hint)
        } else {
            let hint = background_shell_hint_command_for(is_offered, spec, GEMINI_HOOK_SHELL, &services.hook);
            let hint = hint.map_err(GeminiHooksError::from)?;
            (GeminiHookCall::Program(&services.hook), hint)
        };
        Ok(build_gemini_hooks(
            &services.hook,
            &call,
            existing,
            hint.as_deref(),
        )?)
    }

    /// The app's server as the folder's settings name it. Gemini fills in `${...}` from its environment.
    fn server_entry(&self) -> io::Result<Option<Value>> {
        let Some(connection) = self.options.mcp_connection() else {
            return Ok(None);
        };
        let from_environment = |name: &str| format!("${{{name}}}");
        let url = from_environment(KANGENTIC_MCP_URL_ENV);
        let token = from_environment(KANGENTIC_MCP_TOKEN_ENV);
        let machine = &self.services.machine;
        let events_path = filled(self.options.events_output_path.as_deref());
        if let Some((place, events_path)) = self.options.place().zip(events_path) {
            let input = McpServerInput {
                url: connection.url,
                token: connection.token,
                place: Some(place),
                directory: &machine.platform.dirname(events_path),
            };
            let server = kangentic_mcp_server(&*machine.disk, machine.platform, input)?;
            if matches!(server, KangenticMcpServer::Stdio { .. }) {
                let script = from_environment(KANGENTIC_MCP_BRIDGE_SCRIPT_ENV);
                return Ok(Some(json!({
                    "command": "sh",
                    "args": [script, WSL_MCP_REQUEST_HEAD, url],
                    "env": { WSL_MCP_TOKEN_ENV: token },
                })));
            }
        }
        Ok(Some(
            json!({ "httpUrl": url, "headers": { "X-Kangentic-Token": token } }),
        ))
    }

    /// `createMergedSettings(options)`
    fn write_merged_settings(&self) -> Result<(), GeminiCommandError> {
        let (machine, options) = (&self.services.machine, self.options);
        let (disk, platform) = (&*machine.disk, machine.platform);
        let project_root =
            pulled_project_root(&options.cwd, options.project_root.as_deref(), options.place());
        let base = self.tracking.base_directory(&options.cwd, project_root);
        let mut settings = self.read_base_settings(base)?;
        let events_path = filled(options.events_output_path.as_deref());
        if let Some(events_path) = events_path {
            let existing = settings.get("hooks").unwrap_or(&Value::Null);
            let hooks = self.merged_hooks(events_path, existing)?;
            settings.insert("hooks".to_owned(), Value::Object(hooks));
        }
        if let Some(server) = self.server_entry()? {
            let user_servers = settings.get("mcpServers").map(members_of).unwrap_or_default();
            let mut servers: Record = user_servers.into_iter().collect();
            servers.insert("kangentic".to_owned(), server);
            settings.insert("mcpServers".to_owned(), Value::Object(servers));
        }

        let path = settings_path(platform, &options.cwd);
        let folder = platform.dirname(&path);
        if let Err(error) = disk.create_directories(&folder) {
            // Kept from the original: Gemini then starts without the app's hooks.
            tracing::error!("[gemini] Failed to create .gemini directory: {folder} {error}");
            return Ok(());
        }
        let count = |key: &str| settings.get(key).map_or(0, |value| members_of(value).len());
        let (hooks, servers) = (count("hooks"), count("mcpServers"));
        disk.write(&path, js::stringify_pretty(&Value::Object(settings)).as_bytes())?;
        let events = events_path.unwrap_or("none");
        tracing::info!(
            "[gemini] Wrote settings to {path} ({hooks} hook event types, {servers} mcp servers, events -> {events})"
        );
        Ok(())
    }
}
