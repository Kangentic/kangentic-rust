//! `command-builder.ts`: the command and the environment that start OpenCode.
//!
//! OpenCode 1 takes its agent and its model as flags, and OpenCode 2 takes them in its config. A session on a server of
//! OpenCode's own is `attach` in OpenCode 1 and `--server` in OpenCode 2.

use std::io;
use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, cli_path_for_target, pulled_project_root,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::hooks::{KangenticMcpServer, McpServerInput, kangentic_mcp_server};
use kangentic_shared_types::{AgentExecutionServerAuth, PermissionMode, ResolvedExecutionTarget};
use serde_json::{Map, Value, json};

use super::plugin::{build_hooks, packaged_plugin_script, remove_leftover_plugin};
use super::version::{
    OPENCODE_REMOTE_NEEDS_SERVER_FLAG, OPENCODE_REMOTE_SESSION_NOT_CREATED,
    OPENCODE_VERSION_UNREADABLE, is_open_code_v2, open_code_has_server_flag,
    open_code_spawn_wires_v2, open_code_supports_auto_approve,
};
use crate::js;
use crate::spawn::{PluginFolders, SpawnOptions, full, quote_prompt};

/// Why a session on a server cannot be started.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenCodeCommandError {
    #[error("{OPENCODE_REMOTE_NEEDS_SERVER_FLAG}")]
    NeedsServerFlag,
    #[error("{OPENCODE_REMOTE_SESSION_NOT_CREATED}")]
    SessionNotCreated,
    /// `seen` says what `opencode --version` answered.
    #[error("{OPENCODE_VERSION_UNREADABLE} {seen}")]
    VersionUnreadable { seen: String },
}

/// `openCodeKangenticMcpEntry(server)`: the app's tools as OpenCode's config names them.
#[must_use]
pub fn open_code_kangentic_mcp_entry(server: &KangenticMcpServer) -> Value {
    match server {
        KangenticMcpServer::Stdio {
            launch,
            token_env,
            token,
        } => {
            let command: Vec<&String> = std::iter::once(&launch.command)
                .chain(&launch.args)
                .collect();
            json!({ "type": "local", "command": command, "environment": { token_env: token }, "enabled": true })
        }
        KangenticMcpServer::Http { url, token } => {
            json!({ "type": "remote", "url": url, "enabled": true, "headers": { "X-Kangentic-Token": token } })
        }
    }
}

/// `runsActivityPlugin(options)`: a session on a server has the server's plugins, and none of this app's.
#[must_use]
pub fn runs_activity_plugin(options: &SpawnOptions<'_>) -> bool {
    options.events_output_path().is_some() && options.execution_target.is_none()
}

/// `namesActivityPlugin(options)`: whether the config names the app's own copy of the plugin.
#[must_use]
pub fn names_activity_plugin(options: &SpawnOptions<'_>, cli_version: Option<&str>) -> bool {
    let is_on_a_host = options
        .cli_target
        .is_some_and(|target| target.place().is_ssh());
    runs_activity_plugin(options) && !open_code_spawn_wires_v2(cli_version) && !is_on_a_host
}

/// `installsActivityPlugin(options)`: whether the project gets a copy of the plugin.
#[must_use]
pub fn installs_activity_plugin(options: &SpawnOptions<'_>, cli_version: Option<&str>) -> bool {
    runs_activity_plugin(options) && !names_activity_plugin(options, cli_version)
}

/// `activityPluginUrl(scriptPath, place)`. `None` when the distro cannot read the file from its place.
#[must_use]
pub fn activity_plugin_url(
    script_path: &str,
    place: Option<&CliPlace>,
    platform: Platform,
) -> Option<String> {
    if place.is_none() {
        return Some(js::file_url(script_path, platform));
    }
    let distro_path = cli_path_for_target(script_path, place, platform);
    let is_readable = distro_path.starts_with('/') && !distro_path.starts_with("//");
    is_readable.then(|| js::file_url(&distro_path, Platform::Linux))
}

/// `activityPluginRoot(options)`: the folder whose `.opencode` this session's OpenCode reads.
#[must_use]
pub fn activity_plugin_root<'a>(options: &SpawnOptions<'a>) -> &'a str {
    pulled_project_root(
        options.cwd,
        options.project_root,
        options.cli_target.map(CliTarget::place),
    )
}

/// `openCodeV2ModelSelection(model, effort)`: an effort is the variant of a model whose provider is named.
#[must_use]
pub fn open_code_v2_model_selection(model: &str, effort: Option<&str>) -> Value {
    let variant = full(effort.map(js::trim));
    let named = model
        .split_once('/')
        .filter(|(provider, model)| !provider.is_empty() && !model.is_empty());
    match (variant, named) {
        (Some(variant), Some((provider, model))) => {
            json!({ "providerID": provider, "model": model, "variant": variant })
        }
        _ => model.into(),
    }
}

/// `openCodeModelFromCommand(command)`: the model a command was built with, never one its prompt mentions.
#[must_use]
pub fn open_code_model_from_command(command: &str) -> Option<String> {
    static PROMPT_FLAG: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\s--prompt(?:\s|$)", ""));
    static MODEL_FLAG: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r#"(?:^|\s)--model\s+(?:'([^']*)'|"([^"]*)"|([^\s'"]+))"#,
            "",
        )
    });
    let flags = PROMPT_FLAG.split(command).into_iter().next()?;
    let found = MODEL_FLAG.captures(flags)?;
    let model = (1..=3).find_map(|group| found.get(group))?;
    full(Some(js::trim(model.as_str()))).map(str::to_owned)
}

/// `mapPermissionModeToAgent(mode)`: `None` leaves OpenCode the agent of its own config.
const fn agent_of(mode: Option<PermissionMode>) -> Option<&'static str> {
    match mode {
        Some(PermissionMode::Plan) => Some("plan"),
        Some(PermissionMode::AcceptEdits | PermissionMode::BypassPermissions) => Some("build"),
        Some(PermissionMode::Default | PermissionMode::DontAsk | PermissionMode::Auto) | None => {
            None
        }
    }
}

fn passes_auto_approve(options: &SpawnOptions<'_>, cli_version: Option<&str>) -> bool {
    options.permission_mode.known() == Some(PermissionMode::BypassPermissions)
        && (open_code_spawn_wires_v2(cli_version) || open_code_supports_auto_approve(cli_version))
}

/// A command line that is being put together.
struct Line<'a> {
    parts: Vec<String>,
    shell: Option<&'a str>,
    platform: Platform,
}

impl<'a> Line<'a> {
    fn new(options: &SpawnOptions<'a>, platform: Platform) -> Self {
        let mut line = Self {
            parts: Vec::new(),
            shell: options.shell,
            platform,
        };
        let program = options
            .cli_target
            .map_or(options.agent_path, CliTarget::linux_cli_path);
        line.quoted(program);
        line
    }

    fn word(&mut self, word: &str) {
        self.parts.push(word.to_owned());
    }

    fn quoted(&mut self, word: &str) {
        self.parts.push(quote_arg(word, self.shell, self.platform));
    }

    fn flag(&mut self, flag: &str, value: &str) {
        self.word(flag);
        self.quoted(value);
    }

    fn prompt(&mut self, prompt: Option<&str>) {
        if let Some(prompt) = prompt {
            self.word("--prompt");
            self.parts
                .push(quote_prompt(prompt, self.shell, self.platform));
        }
    }

    fn finish(self) -> String {
        self.parts.join(" ")
    }
}

/// `OpenCodeCommandBuilder`. Both its functions read and write files, so they block.
#[derive(Clone)]
pub struct OpenCodeCommandBuilder {
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    pub plugins: PluginFolders,
}

impl OpenCodeCommandBuilder {
    /// `buildOpenCodeCommand(options)`. It also installs the activity plugin, or takes out a leftover copy.
    ///
    /// # Errors
    /// When the session is on a server this OpenCode cannot open, or that made no session for it.
    pub fn command(
        &self,
        options: &SpawnOptions<'_>,
        cli_version: Option<&str>,
    ) -> Result<String, OpenCodeCommandError> {
        if let Some(target) = options.execution_target {
            if !is_open_code_v2(cli_version) {
                return Ok(self.attach_command(options, target));
            }
            if !open_code_has_server_flag(cli_version) {
                return Err(OpenCodeCommandError::NeedsServerFlag);
            }
            return self.server_command(options, target, cli_version);
        }
        let open_code_2 = open_code_spawn_wires_v2(cli_version);
        let root = activity_plugin_root(options);
        if names_activity_plugin(options, cli_version) {
            remove_leftover_plugin(&*self.disk, self.platform, root);
        } else if installs_activity_plugin(options, cli_version) {
            build_hooks(&*self.disk, self.platform, &self.plugins, root, open_code_2);
        }

        let mut line = Line::new(options, self.platform);
        if open_code_2 {
            line.word("--standalone");
        }
        if passes_auto_approve(options, cli_version) {
            line.word("--auto");
        }
        let resumed = options.session_id().filter(|_| options.resume);
        // Only OpenCode 2 opens a new session under an id this app made.
        let session_id = if open_code_2 {
            options.session_id()
        } else {
            resumed
        };
        if let Some(session_id) = session_id {
            line.flag("--session", session_id);
        }
        if resumed.is_some() {
            return Ok(line.finish());
        }
        if !open_code_2 {
            if let Some(agent) = agent_of(options.permission_mode.known()) {
                line.flag("--agent", agent);
            }
            if let Some(model) = full(options.model.map(js::trim)) {
                line.flag("--model", model);
            }
        }
        line.prompt(options.prompt());
        Ok(line.finish())
    }

    fn attach_command(
        &self,
        options: &SpawnOptions<'_>,
        target: &ResolvedExecutionTarget,
    ) -> String {
        let mut line = Line::new(options, self.platform);
        line.flag("attach", &target.url);
        if let Some(directory) = full(target.working_directory.as_deref()) {
            line.flag("--dir", directory);
        }
        if let AgentExecutionServerAuth::Basic { username, password } = &target.auth {
            line.flag("--username", username);
            line.flag("--password", &password.0);
        }
        if let Some(session_id) = options.session_id().filter(|_| options.resume) {
            line.flag("--session", session_id);
            return line.finish();
        }
        if let Some(agent) = agent_of(options.permission_mode.known()) {
            line.flag("--agent", agent);
        }
        line.prompt(options.prompt());
        line.finish()
    }

    fn server_command(
        &self,
        options: &SpawnOptions<'_>,
        target: &ResolvedExecutionTarget,
        cli_version: Option<&str>,
    ) -> Result<String, OpenCodeCommandError> {
        let session_id = options
            .session_id()
            .ok_or(OpenCodeCommandError::SessionNotCreated)?;
        let mut line = Line::new(options, self.platform);
        line.flag("--server", &target.url);
        if passes_auto_approve(options, cli_version) {
            line.word("--auto");
        }
        line.flag("--session", session_id);
        line.prompt(options.prompt().filter(|_| !options.resume));
        Ok(line.finish())
    }

    /// `buildOpenCodeEnv(options)`. `None` when there is nothing to tell OpenCode.
    ///
    /// # Errors
    /// When the script an OpenCode elsewhere reaches the app's tools with cannot be written.
    pub fn env(
        &self,
        options: &SpawnOptions<'_>,
        cli_version: Option<&str>,
    ) -> io::Result<Option<IndexMap<String, String>>> {
        let one = |name: &str, value: String| Some(IndexMap::from([(name.to_owned(), value)]));
        if let Some(target) = options.execution_target {
            return Ok(match &target.auth {
                AgentExecutionServerAuth::Basic { password, .. }
                    if is_open_code_v2(cli_version) && !password.0.is_empty() =>
                {
                    one("OPENCODE_PASSWORD", password.0.clone())
                }
                _ => None,
            });
        }
        let mut config = Map::new();
        let resumes = options.resume && options.session_id().is_some();
        if open_code_spawn_wires_v2(cli_version) && !resumes {
            if let Some(agent) = agent_of(options.permission_mode.known()) {
                config.insert("default_agent".to_owned(), agent.into());
            }
            if let Some(model) = full(options.model.map(js::trim)) {
                let model = open_code_v2_model_selection(model, options.effort);
                config.insert("model".to_owned(), model);
            }
        }
        let place = options.cli_target.map(CliTarget::place);
        if names_activity_plugin(options, cli_version) {
            let script = packaged_plugin_script(&*self.disk, self.platform, &self.plugins, false);
            let url = script.and_then(|script| activity_plugin_url(&script, place, self.platform));
            if let Some(url) = url {
                config.insert("plugin".to_owned(), json!([url]));
            }
        }
        if let Some(server) = self.mcp_server(options, place)? {
            let entry = open_code_kangentic_mcp_entry(&server);
            config.insert("mcp".to_owned(), json!({ "kangentic": entry }));
        }
        if config.is_empty() {
            return Ok(None);
        }
        Ok(one(
            "OPENCODE_CONFIG_CONTENT",
            Value::Object(config).to_string(),
        ))
    }

    fn mcp_server(
        &self,
        options: &SpawnOptions<'_>,
        place: Option<&CliPlace>,
    ) -> io::Result<Option<KangenticMcpServer>> {
        let wiring = full(options.mcp_server_url).zip(full(options.mcp_server_token));
        let Some((url, token)) = wiring.filter(|_| options.mcp_server_enabled == Some(true)) else {
            return Ok(None);
        };
        let server = match options.events_output_path() {
            Some(events_output_path) if place.is_some() => {
                let input = McpServerInput {
                    url,
                    token,
                    place,
                    directory: &self.platform.dirname(events_output_path),
                };
                kangentic_mcp_server(&*self.disk, self.platform, input)?
            }
            _ => KangenticMcpServer::Http {
                url: url.to_owned(),
                token: token.to_owned(),
            },
        };
        Ok(Some(server))
    }
}
