//! `command-builder.ts`: the command that starts agy, and the files it reads before that.

use std::collections::HashSet;
use std::io;
use std::sync::{Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, cli_path_for_target};
use kangentic_agent_common::agent::hooks::hook_utils::{HookCommandError, HookScript, HookShell};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookCopyError, WslHookPaths, copy_wsl_hook_script_into, prepare_wsl_hook_transport,
    wsl_status_line_command,
};
use kangentic_agent_common::shared::paths::{quote_arg, quote_multiline_arg, to_forward_slash};
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_agent_launch::hooks::{
    KangenticMcpRelay, kangentic_mcp_relay, kangentic_mcp_relay_env,
};
use kangentic_shared_domain::utils::is_unix_like_shell;
use kangentic_shared_types::PermissionMode;
use serde_json::{Map, Value, json};

use super::capabilities::AntigravityCapabilities;
use super::hooks::{
    AGY_WSL_HOOK_COPY_NAME, HookCall, HooksError, build_hooks, hooks_path, space_free_agents_token,
};
use super::trust::AntigravityTrust;
use crate::js;
use crate::spawn::{AdapterServices, SpawnOptions, full};

/// agy runs the status line's command with `cmd /c` on Windows, and may escape the quotes in it.
const AGY_STATUS_LINE_SHELL: HookShell = HookShell::BareTokens;
pub const AGY_SESSION_SETTINGS_FILE: &str = "antigravity-settings.json";
const KANGENTIC_TOOLS_ALLOW_RULE: &str = "mcp(kangentic_kangentic/*)";
/// What a session's own settings file repeats from the user's, because agy reads one of the two.
const AGY_SESSION_GUARD_KEYS: [&str; 5] = [
    "trustedWorkspaces",
    "permissions",
    "toolPermission",
    "enableTerminalSandbox",
    "agentMode",
];

/// Why there is no command to start agy with.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    /// The session's folder for an agy elsewhere could not be made.
    #[error(transparent)]
    Transport(#[from] io::Error),
    #[error(transparent)]
    Hooks(#[from] HooksError),
}

#[derive(Debug, thiserror::Error)]
enum SettingsError {
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Command(#[from] HookCommandError),
}

/// `AntigravityCommandBuilder`
pub(super) struct CommandLines {
    undiscovered_logged: Mutex<HashSet<String>>,
}

/// What a launch is built from.
pub(super) struct Launch<'a> {
    pub services: &'a AdapterServices,
    pub capabilities: &'a AntigravityCapabilities,
    pub trust: &'a AntigravityTrust,
    pub options: &'a SpawnOptions<'a>,
}

impl CommandLines {
    pub(super) fn new() -> Self {
        Self {
            undiscovered_logged: Mutex::default(),
        }
    }

    /// `sessionSettingsEnabled(options)`, as the path of the status file to report to.
    fn status_line_path<'a>(&self, launch: &Launch<'a>) -> Option<&'a str> {
        let agent_path = launch.options.agent_path;
        let path = full(launch.options.status_output_path)?;
        let features = launch.capabilities.help_features(agent_path);
        if features.is_none() {
            let mut logged = self
                .undiscovered_logged
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if logged.insert(agent_path.to_owned()) {
                tracing::warn!(
                    "[antigravity] Spawning {agent_path} before its --help was read; no --settings status line or --mode auto for this session"
                );
            }
        }
        features?.session_settings.then_some(path)
    }

    /// `buildAntigravityCommand(options)`
    pub(super) fn build(&self, launch: &Launch<'_>) -> Result<String, CommandError> {
        let (options, services) = (launch.options, launch.services);
        let platform = services.platform;
        let place = options.cli_target.map(CliTarget::place);
        let quoted = |word: &str| quote_arg(word, options.shell, platform);
        let program = options
            .cli_target
            .map_or(options.agent_path, CliTarget::linux_cli_path);
        let mut parts = vec![quoted(program)];

        launch.seed_git_excludes();
        let events_path = full(options.events_output_path);
        let status_path = self.status_line_path(launch);
        // As in the original, an empty events path still wins over the status path.
        let session_file = full(options.events_output_path.or(status_path));
        let transport = match session_file.filter(|_| place.is_some()) {
            Some(path) => {
                let folder = platform.dirname(path);
                Some(prepare_wsl_hook_transport(
                    &*services.disk,
                    &folder,
                    platform,
                )?)
            }
            None => None,
        };
        if events_path.is_some() {
            launch.write_merged_hooks()?;
        }
        let relay = options.mcp_server().and_then(|_| launch.mcp_relay());
        if let Some(relay) = &relay {
            launch.write_mcp_plugin(relay);
        }

        match options.permission_mode.known() {
            Some(PermissionMode::Plan | PermissionMode::DontAsk) => {
                parts.extend(words(["--mode", "plan"]))
            }
            Some(PermissionMode::Auto) => {
                let features = launch.capabilities.help_features(options.agent_path);
                let has_auto = features
                    .is_some_and(|features| features.modes.iter().any(|mode| mode == "auto"));
                parts.extend(words([
                    "--mode",
                    if has_auto { "auto" } else { "accept-edits" },
                ]));
            }
            Some(PermissionMode::AcceptEdits) => parts.extend(words(["--mode", "accept-edits"])),
            Some(PermissionMode::BypassPermissions) => {
                parts.push("--dangerously-skip-permissions".to_owned());
            }
            Some(PermissionMode::Default) | None => {}
        }
        let settings = status_path.and_then(|path| {
            launch.write_session_settings(path, transport.as_ref(), relay.is_some())
        });
        if let Some(settings) = settings {
            let settings = if place.is_some() {
                cli_path_for_target(&settings, place, platform)
            } else {
                settings
            };
            parts.extend(["--settings".to_owned(), quoted(&settings)]);
        }
        let flags = [
            (
                "--conversation",
                options.session_id.filter(|_| options.resume),
            ),
            ("--model", options.model.map(js::trim)),
            ("--effort", options.effort.map(js::trim)),
        ];
        for (flag, value) in flags {
            if let Some(value) = full(value) {
                parts.extend([flag.to_owned(), quoted(value)]);
            }
        }
        if let Some(prompt) = full(options.prompt) {
            let keeps_double_quotes =
                full(options.shell).map_or(!platform.is_windows(), is_unix_like_shell);
            let prompt = if keeps_double_quotes {
                prompt.to_owned()
            } else {
                prompt.replace('"', "'")
            };
            let flag = if options.non_interactive { "-p" } else { "-i" };
            parts.extend([
                flag.to_owned(),
                quote_multiline_arg(&prompt, options.shell, platform),
            ]);
        }
        Ok(parts.join(" "))
    }
}

fn words<const COUNT: usize>(words: [&str; COUNT]) -> [String; COUNT] {
    words.map(str::to_owned)
}

/// `buildAntigravityEnv(options)`
pub(super) fn build_env(options: &SpawnOptions<'_>) -> Option<IndexMap<String, String>> {
    let (url, token) = options.mcp_server()?;
    Some(kangentic_mcp_relay_env(url, token))
}

impl Launch<'_> {
    fn place(&self) -> Option<&CliPlace> {
        self.options.cli_target.map(CliTarget::place)
    }

    /// `seedGitExcludes(options)`: the user's own hooks file stays in sight of git.
    fn seed_git_excludes(&self) {
        let (disk, platform, cwd) = (
            &*self.services.disk,
            self.services.platform,
            self.options.cwd,
        );
        let mut patterns = Vec::new();
        if full(self.options.events_output_path).is_some() {
            patterns.push(".kangentic/");
            if !disk.exists(&hooks_path(platform, cwd)) {
                patterns.push(".agents/hooks.json");
            }
        }
        if self.options.mcp_server().is_some() {
            patterns.push(".agents/plugins/kangentic/");
        }
        if !patterns.is_empty() {
            ensure_local_git_excludes(disk, platform, cwd, &patterns);
        }
    }

    /// How the folder's hooks call the app, when a bare word can say it.
    fn hook_call(&self) -> Result<Option<HookCall>, WslHookCopyError> {
        let (disk, platform, cwd) = (
            &*self.services.disk,
            self.services.platform,
            self.options.cwd,
        );
        if self.place().is_none() {
            return Ok(HookCall::deploy_program(
                disk,
                platform,
                &self.services.hook,
                cwd,
            )?);
        }
        let script = copy_wsl_hook_script_into(disk, cwd, AGY_WSL_HOOK_COPY_NAME, platform)?;
        Ok(space_free_agents_token(platform, cwd, &script).map(HookCall::Script))
    }

    /// `writeMergedHooks(cwd, eventsOutputPath, wslHooks)`
    ///
    /// As in the original, a hooks file that is not JSON is written over.
    fn write_merged_hooks(&self) -> Result<(), HooksError> {
        let (disk, platform) = (&*self.services.disk, self.services.platform);
        let call = self.hook_call().unwrap_or_else(|error| {
            tracing::error!(
                "[antigravity] Could not put the hook program into the folder: {error}"
            );
            None
        });
        let Some(call) = call else {
            tracing::warn!(
                "[antigravity] Skipping hook wiring (no hook script, or no space-free relative path to it); PTY fallback will drive activity"
            );
            return Ok(());
        };
        let path = hooks_path(platform, self.options.cwd);
        let existing = disk.read_text(&path).ok();
        let existing = existing
            .as_deref()
            .and_then(js::parse_object)
            .unwrap_or_default();
        let merged = Value::Object(build_hooks(&self.services.hook, &call, &existing)?);
        let written = disk
            .create_directories(&platform.dirname(&path))
            .and_then(|()| disk.write(&path, js::stringify_pretty(&merged).as_bytes()));
        match written {
            Ok(()) => tracing::info!("[antigravity] Wrote hooks to {path}"),
            Err(error) => {
                tracing::error!("[antigravity] Failed to write hooks file: {path}: {error}")
            }
        }
        Ok(())
    }

    /// `kangenticMcpEntry(options, place)`: elsewhere the relay needs the session's folder, which only a session
    /// with events has.
    fn mcp_relay(&self) -> Option<KangenticMcpRelay> {
        if self.place().is_some() && full(self.options.events_output_path).is_none() {
            return None;
        }
        let relay = kangentic_mcp_relay(
            &*self.services.disk,
            self.services.platform,
            &self.services.hook,
            self.place(),
            self.options.cwd,
            AGY_WSL_HOOK_COPY_NAME,
        );
        relay
            .inspect_err(|error| {
                tracing::error!(
                    "[antigravity] Could not write the folder's MCP relay script; the session runs without Kangentic tools: {error}"
                );
            })
            .ok()
    }

    /// `writeMcpPlugin(cwd, entry)`
    fn write_mcp_plugin(&self, relay: &KangenticMcpRelay) {
        let (disk, platform) = (&*self.services.disk, self.services.platform);
        let folder = platform.join(&[self.options.cwd, ".agents", "plugins", "kangentic"]);
        let write = |name: &str, contents: &Value| {
            let path = platform.join(&[&folder, name]);
            disk.write(&path, js::stringify_pretty(contents).as_bytes())
        };
        let entry = json!({ "command": relay.command, "args": relay.args });
        let written = disk
            .create_directories(&folder)
            .and_then(|()| write("plugin.json", &json!({ "name": "kangentic" })))
            .and_then(|()| {
                write(
                    "mcp_config.json",
                    &json!({ "mcpServers": { "kangentic": entry } }),
                )
            });
        match written {
            Ok(()) => tracing::info!("[antigravity] Wrote MCP plugin to {folder}"),
            Err(error) => {
                tracing::error!("[antigravity] Failed to write MCP plugin: {folder}: {error}")
            }
        }
    }

    /// `writeSessionSettings(...)`: the path of the session's own settings file.
    fn write_session_settings(
        &self,
        status_path: &str,
        transport: Option<&WslHookPaths>,
        allow_kangentic_tools: bool,
    ) -> Option<String> {
        let written = self.try_session_settings(status_path, transport, allow_kangentic_tools);
        written
            .inspect_err(|error| {
                tracing::warn!(
                    "[antigravity] No per-session status line for this spawn; live telemetry is off: {error}"
                );
            })
            .ok()
            .flatten()
    }

    fn try_session_settings(
        &self,
        status_path: &str,
        transport: Option<&WslHookPaths>,
        allow_kangentic_tools: bool,
    ) -> Result<Option<String>, SettingsError> {
        let (disk, platform) = (&*self.services.disk, self.services.platform);
        let command = if let Some(place) = self.place() {
            let Some(transport) = transport else {
                return Ok(None);
            };
            wsl_status_line_command(transport, place, status_path, platform)
        } else {
            let hook = &self.services.hook;
            let status_path =
                hook.quote_path(&to_forward_slash(status_path), AGY_STATUS_LINE_SHELL)?;
            hook.command(AGY_STATUS_LINE_SHELL, HookScript::Status, &[status_path])?
        };
        let saved = self.trust.settings(self.place());
        let mut settings = Map::new();
        for key in AGY_SESSION_GUARD_KEYS {
            if let Some(value) = saved.get(key) {
                settings.insert(key.to_owned(), value.clone());
            }
        }
        if allow_kangentic_tools {
            let permissions = with_kangentic_tools_allowed(saved.get("permissions"));
            settings.insert("permissions".to_owned(), permissions);
        }
        let status_line =
            json!({ "type": "command", "command": command, "stack_with_default": true });
        settings.insert("statusLine".to_owned(), status_line);

        let folder = platform.dirname(status_path);
        let path = platform.join(&[&folder, AGY_SESSION_SETTINGS_FILE]);
        disk.create_directories(&folder)?;
        disk.write(
            &path,
            js::stringify_pretty(&Value::Object(settings)).as_bytes(),
        )?;
        Ok(Some(path))
    }
}

/// `withKangenticToolsAllowed(saved)`: what is not in agy's shape stays as it is.
fn with_kangentic_tools_allowed(saved: Option<&Value>) -> Value {
    let rule = json!(KANGENTIC_TOOLS_ALLOW_RULE);
    let Some(saved) = saved else {
        return json!({ "allow": [rule] });
    };
    let mut permissions = saved.clone();
    if let Some(members) = permissions.as_object_mut() {
        let allow = members.entry("allow").or_insert_with(|| json!([]));
        if let Some(rules) = allow.as_array_mut()
            && !rules.contains(&rule)
        {
            rules.push(rule);
        }
    }
    permissions
}
