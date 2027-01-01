//! `command-builder.ts`: the command that starts Qwen, and the files it reads before that.

use std::io;
use std::sync::LazyLock;

use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, cli_path_for_target, pulled_project_root,
};
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, EVENTS_PATH_FROM_ENVIRONMENT};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookCopyError, WslHookPaths, copy_wsl_hook_script_into, prepare_wsl_hook_transport,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::paths::{quote_arg, quote_multiline_arg, to_forward_slash};
use kangentic_agent_launch::git_exclude::{SettingsTrackingLedger, ensure_local_git_excludes};
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, SessionMcpServer, background_shell_hint_command_for,
    copy_hook_program_into, kangentic_mcp_server, offers_mark_background_service,
    wsl_background_shell_hint_command_for,
};
use kangentic_shared_domain::utils::is_unix_like_shell;
use kangentic_shared_types::PermissionMode;
use serde_json::{Map, Value, json};

use super::hooks::{
    HOOK_SHELL, HookCall, HooksError, background_command_spec, build_hooks, settings_path,
    strip_kangentic_entries,
};
use crate::js;
use crate::spawn::{AdapterServices, SpawnOptions, full};

/// The script in a folder's `.kangentic` for a Qwen in a distro or on a host.
pub const QWEN_WSL_HOOK_COPY_NAME: &str = "qwen-wsl-hook.sh";
/// The copy of the app's program in a folder's `.kangentic`, without the ending the program has.
const QWEN_HOOK_COPY_NAME: &str = "qwen-agent-hook";

/// Why there is no command to start Qwen with.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    /// A file Qwen cannot do without could not be written.
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Script(#[from] WslHookCopyError),
    #[error(transparent)]
    Hooks(#[from] HooksError),
}

/// `QwenMcpDelivery`: how Qwen is told of the app's server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum McpDelivery {
    /// `--mcp-config`. Qwen asks the user about a server in the folder's settings, and never about this one.
    Flag,
    /// The folder's settings, for a Qwen before 0.16.
    Settings,
    None,
}

/// `isAtLeastMinor(cliVersion, minMinor, whenUnknown)`
fn is_at_least_minor(cli_version: Option<&str>, min_minor: f64, when_unknown: bool) -> bool {
    static VERSION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^v?(\d+)\.(\d+)", ""));
    let Some(found) = cli_version.and_then(|version| VERSION.captures(js::trim(version))) else {
        return when_unknown;
    };
    let part = |group| {
        let digits = found.get(group).map_or("", |digits| digits.as_str());
        digits.parse::<f64>().unwrap_or_default()
    };
    part(1) > 0.0 || part(2) >= min_minor
}

/// `supportsMcpConfigFlag(cliVersion)`: a Qwen of an unknown version is taken for a new one.
#[must_use]
pub fn supports_mcp_config_flag(cli_version: Option<&str>) -> bool {
    is_at_least_minor(cli_version, 16.0, true)
}

/// `supportsAutoApprovalMode(cliVersion)`: a Qwen that does not know the mode would not start, so an unknown version
/// does not get it.
#[must_use]
pub fn supports_auto_approval_mode(cli_version: Option<&str>) -> bool {
    is_at_least_minor(cli_version, 16.0, false)
}

/// `kangenticServerEntry(server)`
fn server_entry(server: &KangenticMcpServer) -> Value {
    match server {
        KangenticMcpServer::Stdio {
            launch,
            token_env,
            token,
        } => json!({ "command": launch.command, "args": launch.args, "env": { token_env: token } }),
        KangenticMcpServer::Http { url, token } => {
            json!({ "httpUrl": url, "headers": { "X-Kangentic-Token": token } })
        }
    }
}

/// `QwenCommandOptions`: one launch, with what it is built from.
pub(super) struct Launch<'a> {
    pub services: &'a AdapterServices,
    pub tracking: &'a SettingsTrackingLedger,
    pub options: &'a SpawnOptions<'a>,
    pub cli_version: Option<String>,
}

impl Launch<'_> {
    fn place(&self) -> Option<&CliPlace> {
        self.options.cli_target.map(CliTarget::place)
    }

    /// `mcpDelivery(options)`
    fn mcp_delivery(&self) -> McpDelivery {
        if self.options.mcp_server().is_none() {
            McpDelivery::None
        } else if supports_mcp_config_flag(self.cli_version.as_deref()) {
            McpDelivery::Flag
        } else {
            McpDelivery::Settings
        }
    }

    /// `shouldWriteMergedSettings(options)`
    pub(super) fn writes_settings(&self) -> bool {
        full(self.options.events_output_path).is_some()
            || self.mcp_delivery() == McpDelivery::Settings
    }

    /// `buildQwenCommand(options)`
    pub(super) fn build(&self) -> Result<String, CommandError> {
        let (options, platform) = (self.options, self.services.platform);
        let quoted = |word: &str| quote_arg(word, options.shell, platform);
        let program = options
            .cli_target
            .map_or(options.agent_path, CliTarget::linux_cli_path);
        let mut parts = vec![quoted(program)];

        let server = self.kangentic_server()?;
        self.seed_git_excludes();
        if self.writes_settings() {
            self.write_merged_settings(server.as_ref())?;
        }

        let mode = match options.permission_mode.known() {
            Some(PermissionMode::Plan | PermissionMode::DontAsk) => Some("plan"),
            Some(PermissionMode::Auto)
                if supports_auto_approval_mode(self.cli_version.as_deref()) =>
            {
                Some("auto")
            }
            Some(PermissionMode::Auto | PermissionMode::AcceptEdits) => Some("auto-edit"),
            Some(PermissionMode::BypassPermissions) => Some("yolo"),
            Some(PermissionMode::Default) | None => None,
        };
        if let Some(mode) = mode {
            parts.extend(["--approval-mode".to_owned(), mode.to_owned()]);
        }
        let session_flag = if options.resume {
            "--resume"
        } else {
            "--session-id"
        };
        let flags = [
            (session_flag, options.session_id),
            ("--model", options.model.map(js::trim)),
        ];
        for (flag, value) in flags {
            if let Some(value) = full(value) {
                parts.extend([flag.to_owned(), quoted(value)]);
            }
        }
        if let Some(server) = server.filter(|_| self.mcp_delivery() == McpDelivery::Flag)
            && let Some(config) = self.write_mcp_config(&server)?
        {
            let config = cli_path_for_target(&config, self.place(), platform);
            parts.extend(["--mcp-config".to_owned(), quoted(&config)]);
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

    /// `kangenticServer(options)`: elsewhere it needs the session's folder.
    fn kangentic_server(&self) -> io::Result<Option<KangenticMcpServer>> {
        let Some((url, token)) = self.options.mcp_server() else {
            return Ok(None);
        };
        let platform = self.services.platform;
        let session_file = self
            .options
            .events_output_path
            .or(self.options.status_output_path);
        let session_folder = full(session_file).map(|file| platform.dirname(file));
        let place = self.place();
        if place.is_some() && session_folder.is_none() {
            return Ok(None);
        }
        let input = McpServerInput {
            url,
            token,
            place,
            directory: session_folder.as_deref().unwrap_or(self.options.cwd),
        };
        kangentic_mcp_server(&*self.services.disk, platform, input).map(Some)
    }

    /// `writeMcpConfigFile(options, server)`: the path of the session's own file. The token is in it, and so never
    /// in the command.
    fn write_mcp_config(&self, server: &KangenticMcpServer) -> io::Result<Option<String>> {
        let (disk, platform) = (&*self.services.disk, self.services.platform);
        let session_file = self
            .options
            .status_output_path
            .or(self.options.events_output_path);
        let Some(session_file) = full(session_file) else {
            tracing::warn!(
                "[qwen] MCP server enabled but no session directory to write mcp.json into - skipping MCP wiring"
            );
            return Ok(None);
        };
        let folder = platform.dirname(session_file);
        disk.create_directories(&folder)?;
        let path = platform.join(&[&folder, "mcp.json"]);
        let config = json!({ "mcpServers": { "kangentic": server_entry(server) } });
        disk.write(&path, js::stringify_pretty(&config).as_bytes())?;
        Ok(Some(path))
    }

    /// `seedGitExcludes(options, mcpDelivery, writesSettings)`: the user's own settings file stays in sight of git.
    fn seed_git_excludes(&self) {
        let (disk, platform, cwd) = (
            &*self.services.disk,
            self.services.platform,
            self.options.cwd,
        );
        let writes_settings = self.writes_settings();
        if !writes_settings && self.mcp_delivery() != McpDelivery::Flag {
            return;
        }
        let mut patterns = vec![".kangentic/"];
        if writes_settings && !disk.exists(&settings_path(platform, cwd)) {
            patterns.push(".qwen/settings.json");
        }
        ensure_local_git_excludes(disk, platform, cwd, &patterns);
    }

    /// `readBaseSettings(directory)`: what of a settings file is the user's.
    ///
    /// As in the original, a file that is not JSON counts as an empty one, and is then written over.
    fn read_base_settings(&self, directory: &str) -> Result<Map<String, Value>, HooksError> {
        let path = settings_path(self.services.platform, directory);
        let settings = self.services.disk.read_text(&path).ok();
        let mut settings = settings
            .as_deref()
            .and_then(js::parse_object)
            .unwrap_or_default();
        strip_kangentic_entries(&self.services.hook, &mut settings)?;
        Ok(settings)
    }

    /// The program a folder's hooks start.
    ///
    /// cmd and Git Bash both start a whole path of bare characters, so the app's own is the first choice. A copy
    /// in the folder is for a path that is not bare. When the folder's path is not bare either, the copy goes by
    /// its relative path. cmd wants backslashes in that, and Git Bash reads one of two. Measured on Windows 11, both
    /// start it with each backslash written twice.
    fn local_hook(&self) -> io::Result<AgentHook> {
        let (hook, platform, cwd) = (
            &self.services.hook,
            self.services.platform,
            self.options.cwd,
        );
        let is_bare = |path: &str| hook.quote_path(&to_forward_slash(path), HOOK_SHELL).is_ok();
        if !platform.is_windows() || is_bare(hook.program()) {
            return Ok(hook.clone());
        }
        let name = format!("{QWEN_HOOK_COPY_NAME}{}", platform.extname(hook.program()));
        let copy =
            copy_hook_program_into(&*self.services.disk, platform, hook.program(), cwd, &name)?;
        let path = if is_bare(&copy) {
            copy
        } else {
            platform.relative(cwd, &copy).replace('\\', r"\\")
        };
        Ok(AgentHook::new(&path, platform))
    }

    /// How the folder's hooks call the app, with the command of the hint about background commands.
    fn hook_call(&self, events_path: &str) -> Result<(HookCall<'_>, Option<String>), CommandError> {
        let (services, options) = (self.services, self.options);
        let (disk, platform) = (&*services.disk, services.platform);
        let spec = background_command_spec();
        let server = SessionMcpServer {
            enabled: options.mcp_server_enabled,
            url: options.mcp_server_url,
            token: options.mcp_server_token,
        };
        let is_offered =
            offers_mark_background_service(server, |url| (services.names_task_session)(url));
        if let Some(place) = self.place() {
            let session =
                prepare_wsl_hook_transport(disk, &platform.dirname(events_path), platform)?;
            // Every session of the folder shares the commands, and one session's own script goes when its task is
            // done. The copy finds the session's folder through its environment.
            let paths = WslHookPaths {
                script: copy_wsl_hook_script_into(
                    disk,
                    options.cwd,
                    QWEN_WSL_HOOK_COPY_NAME,
                    platform,
                )?,
                ..session
            };
            let hint =
                wsl_background_shell_hint_command_for(is_offered, spec, &paths, place, platform);
            let call = HookCall::Script {
                paths,
                place,
                platform,
            };
            return Ok((call, hint));
        }
        let hook = self.local_hook()?;
        let hint = background_shell_hint_command_for(is_offered, spec, HOOK_SHELL, &hook)
            .map_err(HooksError::from)?;
        let events_path = if platform.is_windows() {
            EVENTS_PATH_FROM_ENVIRONMENT.to_owned()
        } else {
            to_forward_slash(events_path)
        };
        Ok((HookCall::Program { hook, events_path }, hint))
    }

    /// `createMergedSettings(options, mcpDelivery, kangenticServer)`
    fn write_merged_settings(
        &self,
        server: Option<&KangenticMcpServer>,
    ) -> Result<(), CommandError> {
        let (services, options) = (self.services, self.options);
        let (disk, platform) = (&*services.disk, services.platform);
        let project_root = pulled_project_root(options.cwd, options.project_root, self.place());
        let base = self.tracking.base_directory(options.cwd, project_root);
        let mut settings = self.read_base_settings(base)?;
        if let Some(events_path) = full(options.events_output_path) {
            let (call, hint) = self.hook_call(events_path)?;
            let existing = settings.get("hooks").unwrap_or(&Value::Null);
            let hooks = build_hooks(
                &services.hook,
                &call,
                existing,
                hint.as_deref(),
                options.capture_prompt_text,
            )?;
            settings.insert("hooks".to_owned(), Value::Object(hooks));
        }
        let user_servers = settings
            .get("mcpServers")
            .filter(|servers| js::is_truthy(servers));
        if let Some(server) = server.filter(|_| self.mcp_delivery() == McpDelivery::Settings) {
            let mut servers: Map<String, Value> = user_servers
                .map_or_else(Vec::new, js::entries_of)
                .into_iter()
                .collect();
            servers.insert("kangentic".to_owned(), server_entry(server));
            settings.insert("mcpServers".to_owned(), Value::Object(servers));
        } else if user_servers.is_none() {
            settings.shift_remove("mcpServers");
        }

        let path = settings_path(platform, options.cwd);
        let folder = platform.dirname(&path);
        if let Err(error) = disk.create_directories(&folder) {
            tracing::error!("[qwen] Failed to create .qwen directory: {folder}: {error}");
            return Ok(());
        }
        disk.write(
            &path,
            js::stringify_pretty(&Value::Object(settings)).as_bytes(),
        )?;
        tracing::info!("[qwen] Wrote settings to {path}");
        Ok(())
    }
}
