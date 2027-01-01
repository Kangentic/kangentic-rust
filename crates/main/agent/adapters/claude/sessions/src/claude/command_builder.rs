//! `command-builder.ts`: the command line of a session, its settings file, and the variables it starts with.
//!
//! The settings of the project, the hooks of the app and the app's MCP server go into the session's own folder and reach
//! Claude through `--settings` and `--mcp-config`. Nothing is written into the project. Everything here blocks.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_claude::claude::launch::auto_memory_folder::account_auto_memory_directory;
use kangentic_agent_claude::claude::launch::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::launch::claude_json_lock::claude_home_dir;
use kangentic_agent_claude::claude::launch::hook_manager::*;
use kangentic_agent_claude::claude::model_display_name::to_claude_model_argument;
use kangentic_agent_claude::claude::plan::plan_tool_approval::{
    ClaudePermissionLists, claude_plan_tool_approval_spec, plan_tool_approval_rules,
};
use kangentic_agent_claude::{Machine, MatchedCommand};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, cli_home_dir, cli_path_for_target,
};
use kangentic_agent_common::agent::hooks::background_shell_hint_hook::background_shell_hint_command;
use kangentic_agent_common::agent::hooks::browser_policy_hook::{
    browser_policy_command, browser_server_tool_prefix,
};
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, HookCommandError, HookScript, encode_hook_spec,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::*;
use kangentic_agent_common::agent::prompt::appended_system_prompt::appended_system_prompt;
use kangentic_agent_common::shared::child_env::{Environment, variable};
use kangentic_agent_common::shared::paths::{quote_arg, quote_multiline_arg, to_forward_slash};
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, SessionMcpServer, design_edit_command, design_edit_matcher,
    kangentic_mcp_server, offers_mark_background_service, plan_approval_command,
};
use kangentic_agent_launch::plan_approval::plan_approval_decision_path;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::is_unix_like_shell;
use kangentic_shared_types::{EventType, PermissionMode, RendererChoiceSource};
use serde::Serialize;
use serde_json::{Value, json};

use super::settings_layers::*;
use crate::adapter::{SpawnCommandOptions, filled};
use crate::held;

/// Claude runs the status line only after events, so an idle session would not tell its model and its context for a
/// long time. It also runs it each this many seconds.
const STATUS_LINE_REFRESH_INTERVAL_SECONDS: u32 = 10;

const NO_FLICKER: &str = "CLAUDE_CODE_NO_FLICKER";
/// Has Claude draw on the classic renderer.
pub(super) const CLASSIC_RENDERER: &str = "CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN";
/// Has Claude draw on the classic renderer too, whatever the other two say.
const SCREEN_READER: &str = "CLAUDE_AX_SCREEN_READER";
const NO_ACCOUNT_DIALOG: &str = "CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG";
/// `HYPERLINK_ENV_KEY`
const FORCE_HYPERLINK: &str = "FORCE_HYPERLINK";
/// Set inside a Claude session. The variables there are those of that session, not the user's.
const INSIDE_CLAUDE: &str = "CLAUDECODE";

/// Allows the app's own tools, in the modes that ask before a tool runs.
const KANGENTIC_MCP_ALLOW_RULE: &str = "mcp__kangentic";
const READ_ONLY_TOOLS: &str = "Read,Grep,Glob,ToolSearch";
/// The same for the mode `auto`, whose classifier does not look at the rules above.
const KANGENTIC_AUTO_MODE_ALLOW_RULE: &str = "Kangentic's own board and session tools (mcp__kangentic__*) are always allowed: they only read or mutate this local Kanban board's own state (tasks, columns, sessions) inside a project the user has already opened in Kangentic, never external systems or files outside the project.";

/// Why a session has no command.
#[derive(Debug, thiserror::Error)]
pub enum ClaudeCommandError {
    #[error("Cannot create session directory at {folder}: {source}")]
    SessionFolder {
        folder: String,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Hook(#[from] HookCommandError),
    /// A settings file of the project has something else there. The original fails on it as well.
    #[error("{0} in the project's Claude settings is not a list")]
    NotAList(String),
}

/// `claudeMcpServerEntry(server)`: the app's MCP server as Claude's `mcp.json` names it.
#[must_use]
pub fn claude_mcp_server_entry(server: &KangenticMcpServer) -> Value {
    match server {
        KangenticMcpServer::Http { url, token } => {
            json!({ "type": "http", "url": url, "headers": { "X-Kangentic-Token": token } })
        }
        KangenticMcpServer::Stdio {
            launch,
            token_env,
            token,
        } => json!({
            "type": "stdio",
            "command": launch.command,
            "args": launch.args,
            "env": { token_env.as_str(): token },
        }),
    }
}

/// The settings with the app's own tools allowed.
fn with_kangentic_allowed(mut settings: Record) -> Result<Record, ClaudeCommandError> {
    for (section, standard, rule) in [
        ("permissions", &[][..], KANGENTIC_MCP_ALLOW_RULE),
        ("autoMode", &["$defaults"], KANGENTIC_AUTO_MODE_ALLOW_RULE),
    ] {
        let known = settings.get(section);
        let allowed = known.and_then(|known| known.get("allow"));
        if let Some(allowed) = with_rule(&format!("{section}.allow"), allowed, standard, rule)? {
            let mut known = spread(known);
            known.insert("allow".to_owned(), allowed);
            settings.insert(section.to_owned(), Value::Object(known));
        }
    }
    Ok(settings)
}

/// The variables of a start, by name.
pub type SpawnVariables = IndexMap<String, String>;

fn one_variable(name: &str, value: &str) -> SpawnVariables {
    SpawnVariables::from_iter([(name.to_owned(), value.to_owned())])
}

fn is_flag_on(value: &str) -> bool {
    let value = js::trim(value).to_lowercase();
    ["1", "true", "yes", "on"].contains(&value.as_str())
}

/// The renderer a session draws with, and where that was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RendererDecision {
    pub is_fullscreen: bool,
    pub source: RendererChoiceSource,
}

/// A variable of the `env` block of a settings file, as the text that Claude puts in its environment. A file written by
/// hand can hold a number or a boolean.
fn settings_variable(settings: &Record, name: &str, ignores_case: bool) -> Option<String> {
    let block = settings.get("env")?.as_object()?;
    let in_any_case = || {
        let mut entries = block.iter().filter(|_| ignores_case);
        let found = entries.find(|(key, _)| key.to_uppercase() == name);
        found.map(|(_, value)| value)
    };
    match block.get(name).or_else(in_any_case)? {
        Value::String(text) => Some(text.clone()),
        value @ (Value::Number(_) | Value::Bool(_)) => Some(js::stringify(value)),
        _ => None,
    }
}

/// A setting that is set. `null` is how a reset is written, so it chooses nothing.
fn chosen<'a>(settings: &'a Record, name: &str) -> Option<&'a Value> {
    settings.get(name).filter(|choice| !choice.is_null())
}

/// Whether a choice of `tui` leaves the fullscreen renderer on.
fn chooses_fullscreen(tui: Option<&Value>) -> bool {
    tui.is_none_or(|tui| tui == "fullscreen")
}

/// `list ?? standard` with the rule at its end, or `None` when it is there already. A text counts as a list of its
/// letters, as in the original.
fn with_rule(
    name: &str,
    list: Option<&Value>,
    standard: &[&str],
    rule: &str,
) -> Result<Option<Value>, ClaudeCommandError> {
    let standard = json!(standard);
    let list = list.filter(|list| !list.is_null()).unwrap_or(&standard);
    let is_there = match list {
        Value::String(text) => text.contains(rule),
        list => list
            .as_array()
            .is_some_and(|list| list.iter().any(|entry| entry == rule)),
    };
    if is_there {
        return Ok(None);
    }
    let mut entries =
        items_of(list).ok_or_else(|| ClaudeCommandError::NotAList(name.to_owned()))?;
    entries.push(rule.into());
    Ok(Some(Value::Array(entries)))
}

fn permission_lists(permissions: Option<&Value>) -> ClaudePermissionLists {
    let list = |key: &str| {
        permissions
            .and_then(|permissions| permissions.get(key))
            .cloned()
    };
    ClaudePermissionLists {
        allow: list("allow"),
        deny: list("deny"),
        ask: list("ask"),
    }
}

/// `peekModelPickerAliasIds(cliPath)`: the aliases the CLI at this path is known to have.
pub type KnownAliases = Arc<dyn Fn(&str) -> HashSet<String> + Send + Sync>;

/// What the command lines are built with, beside the options of a session.
#[derive(Clone)]
pub struct ClaudeCommandParts {
    pub hook: AgentHook,
    /// The app's settings (`PATHS.configFile`), where the browser hook reads its switch.
    pub config_path: String,
    pub browser_servers: Arc<ClaudeBrowserServers>,
    pub known_aliases: KnownAliases,
    /// `urlNamesTaskSessionCaller`: whether the address of the app's MCP server names a task's agent or a Command
    /// Terminal as the caller.
    pub names_task_session: fn(&str) -> bool,
}

/// `CommandBuilder`
#[derive(Clone)]
pub struct ClaudeCommandLines {
    machine: Machine,
    parts: ClaudeCommandParts,
    /// The `mcp.json` of a session whose command failed after that file was written. As in the original, the next
    /// command names it when it has none of its own.
    left_over_mcp_config: Arc<Mutex<Option<String>>>,
}

impl fmt::Debug for ClaudeCommandLines {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeCommandLines")
            .finish_non_exhaustive()
    }
}

/// What can turn Claude's screen reader mode on. Claude does not take it from a project's own files, but it does from
/// `--settings`, which carries what the app read there.
struct ScreenReaderMode {
    from_settings: Option<String>,
    exported: Option<String>,
    /// `axScreenReader`, which the variable outranks.
    is_set: bool,
}

impl ScreenReaderMode {
    /// Where the mode is on from, or `None` when it is off.
    fn source(&self) -> Option<RendererChoiceSource> {
        let is_from_settings = self.from_settings.is_some();
        let variable = self.from_settings.as_deref().or(self.exported.as_deref());
        match variable.filter(|value| !js::trim(value).is_empty()) {
            Some(value) if !is_flag_on(value) => None,
            Some(_) if !is_from_settings => Some(RendererChoiceSource::Environment),
            Some(_) => Some(RendererChoiceSource::Settings),
            None => self.is_set.then_some(RendererChoiceSource::Settings),
        }
    }
}

/// The files of one session.
struct SessionFiles {
    settings_path: String,
    mcp_config_path: Option<String>,
}

/// The hooks of one session: where they report to, and how a command for them is written.
struct HookWriter<'a> {
    hook: &'a AgentHook,
    /// A Claude in WSL or on a host, and the files its hooks reach this computer through.
    elsewhere: Option<(&'a CliPlace, WslHookPaths)>,
}

impl HookWriter<'_> {
    /// The command of a hook that answers Claude. `here` writes the one for this computer.
    fn reply<Spec: Serialize>(
        &self,
        machine: &Machine,
        kind: WslHookReplyKind,
        spec: &Spec,
        here: impl FnOnce(&AgentHook, &Spec) -> Result<String, HookCommandError>,
    ) -> Result<String, HookCommandError> {
        match &self.elsewhere {
            Some((place, paths)) => {
                let spec = encode_hook_spec(spec);
                Ok(wsl_hook_reply_command(
                    paths,
                    place,
                    kind,
                    &spec,
                    machine.platform,
                ))
            }
            None => here(self.hook, spec),
        }
    }
}

impl ClaudeCommandLines {
    #[must_use]
    pub fn new(machine: Machine, parts: ClaudeCommandParts) -> Self {
        Self {
            machine,
            parts,
            left_over_mcp_config: Arc::default(),
        }
    }

    fn join(&self, parts: &[&str]) -> String {
        self.machine.platform.join(parts)
    }

    /// The settings in a file. `None` when there is no file, or no JSON object in it. Windows PowerShell 5.1 begins a
    /// file with a byte order mark, and Claude takes such a file.
    fn settings_in(&self, path: &str) -> Option<Record> {
        let text = self.machine.disk.read_text(path).ok()?;
        serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()
    }

    /// The settings of the user, for all their projects.
    fn user_settings(&self, place: Option<&CliPlace>) -> Record {
        let home = cli_home_dir(place, &self.machine.home);
        let path = self.join(&[home, ".claude", "settings.json"]);
        self.settings_in(&path).unwrap_or_default()
    }

    /// The user's file that the Claude of this session reads: in the folder of the account it runs on, else in Claude's
    /// own home, which an inherited `CLAUDE_CONFIG_DIR` can move, or in the home of the distro or the host.
    fn launch_user_settings(&self, options: &SpawnCommandOptions) -> Record {
        if let Some(place) = options.place() {
            return self.user_settings(Some(place));
        }
        let home = match &options.account_folder {
            Some(folder) => folder.clone(),
            None => claude_home_dir(&self.machine),
        };
        let path = self.join(&[&home, "settings.json"]);
        self.settings_in(&path).unwrap_or_default()
    }

    /// The settings of the project: the folder's own file, or the main checkout's when it has none, and over that the
    /// main checkout's local one.
    fn base_settings(&self, options: &SpawnCommandOptions) -> Record {
        let project_root = options.project_root_or_cwd();
        let own = self.join(&[&options.cwd, ".claude", "settings.json"]);
        let path = if self.machine.disk.exists(&own) {
            own
        } else {
            self.join(&[project_root, ".claude", "settings.json"])
        };
        let base = self.settings_in(&path).unwrap_or_default();
        let local = self.join(&[project_root, ".claude", "settings.local.json"]);
        match self.settings_in(&local) {
            Some(local) => with_local_settings(base, local),
            None => base,
        }
    }

    /// Whether the app turns the fullscreen renderer on: neither the project nor the user chose a renderer, or they
    /// chose this one. The classic one writes its whole frame into the scrollback at each change of size.
    #[must_use]
    pub fn fullscreen_by_default(&self, options: &SpawnCommandOptions) -> bool {
        let project = self.base_settings(options);
        if let Some(tui) = chosen(&project, "tui") {
            return chooses_fullscreen(Some(tui));
        }
        chooses_fullscreen(chosen(&self.launch_user_settings(options), "tui"))
    }

    /// A variable the user set for a Claude on this computer.
    fn users_own(
        &self,
        options: &SpawnCommandOptions,
        environment: &Environment,
        name: &str,
    ) -> Option<String> {
        let value = |name| variable(environment, name, self.machine.platform);
        if options.cli_target.is_some() || value(INSIDE_CLAUDE).is_some() {
            return None;
        }
        filled(value(name)).map(str::to_owned)
    }

    /// The renderer variables the user set for the app, which a session gets too.
    fn exported_renderer(
        &self,
        options: &SpawnCommandOptions,
        environment: &Environment,
    ) -> Option<SpawnVariables> {
        let own = [NO_FLICKER, CLASSIC_RENDERER]
            .into_iter()
            .filter_map(|name| {
                let value = self.users_own(options, environment, name)?;
                Some((name.to_owned(), value))
            });
        let own: SpawnVariables = own.collect();
        (!own.is_empty()).then_some(own)
    }

    /// The variables that choose the renderer, or `None` to leave it to the user's `tui`.
    ///
    /// A variable and not the setting, because Claude does not count the starts of such a session: one that is ended
    /// early would else turn the renderer off for the whole computer.
    ///
    /// The `env` block of a settings file is not read here. Claude lays it over its environment, so the user's value
    /// wins as it is. [`Self::renderer_decision`] reads it, to know what will be drawn.
    #[must_use]
    pub fn renderer_environment(
        &self,
        options: &SpawnCommandOptions,
        environment: &Environment,
    ) -> Option<SpawnVariables> {
        self.exported_renderer(options, environment).or_else(|| {
            self.fullscreen_by_default(options)
                .then(|| one_variable(NO_FLICKER, "1"))
        })
    }

    /// Tells Claude that the terminal shows links, which it cannot find out. The user's own value is inherited.
    #[must_use]
    pub fn hyperlink_environment(
        &self,
        options: &SpawnCommandOptions,
        environment: &Environment,
    ) -> Option<SpawnVariables> {
        let own = filled(variable(
            environment,
            FORCE_HYPERLINK,
            self.machine.platform,
        ));
        let is_inherited = options.cli_target.is_none() && own.is_some();
        (!is_inherited).then(|| one_variable(FORCE_HYPERLINK, "1"))
    }

    /// Turns off the question Claude asks when a conversation goes on with another account. Nothing runs before it is
    /// answered, and its first choice leaves Claude.
    #[must_use]
    pub fn account_dialog_environment(
        &self,
        options: &SpawnCommandOptions,
        environment: &Environment,
    ) -> SpawnVariables {
        let own = self.users_own(options, environment, NO_ACCOUNT_DIALOG);
        one_variable(NO_ACCOUNT_DIALOG, own.as_deref().unwrap_or("1"))
    }

    /// Which renderer the session draws with, and where that was chosen.
    ///
    /// Claude lays the `env` block of its settings files over its environment, one variable at a time. So each is looked
    /// up by itself, the highest first: what `--settings` carries, the folder's `settings.local.json`, its
    /// `settings.json`, the user's file, and then what the session is started with. Then they rank as Claude ranks them:
    /// the screen reader mode and [`CLASSIC_RENDERER`] draw classic, [`NO_FLICKER`] decides, and then `tui`.
    ///
    /// An empty value takes the session's own variable away. What Claude does then without a `tui` is its own default,
    /// taken as classic here: who wrongly expects classic waits for the drawing to settle, and who wrongly expects
    /// fullscreen waits for a screen that never comes.
    ///
    /// The settings that an administrator manages rank above all of these, and are not read.
    #[must_use]
    pub fn renderer_decision(
        &self,
        options: &SpawnCommandOptions,
        environment: &Environment,
    ) -> RendererDecision {
        let own = |name: &str| {
            let path = self.join(&[&options.cwd, ".claude", name]);
            self.settings_in(&path).unwrap_or_default()
        };
        let carried = self.base_settings(options);
        let user = self.launch_user_settings(options);
        // A Claude in a distro or on a host does not run on Windows.
        let ignores_case = self.machine.platform.is_windows() && options.cli_target.is_none();
        let first_of = |files: &[&Record], name: &str| {
            let mut files = files.iter();
            files.find_map(|settings| settings_variable(settings, name, ignores_case))
        };

        // Nothing of this computer's environment reaches a distro or a host.
        let exported = variable(environment, SCREEN_READER, self.machine.platform)
            .filter(|_| options.cli_target.is_none());
        let screen_reader = ScreenReaderMode {
            from_settings: first_of(&[&carried, &user], SCREEN_READER),
            exported: exported.map(str::to_owned),
            is_set: chosen(&carried, "axScreenReader")
                .or_else(|| chosen(&user, "axScreenReader"))
                .is_some_and(|setting| setting == true),
        };
        if let Some(source) = screen_reader.source() {
            return RendererDecision {
                is_fullscreen: false,
                source,
            };
        }

        let tui = chosen(&carried, "tui").or_else(|| chosen(&user, "tui"));
        let exported = self.exported_renderer(options, environment);
        let started_source = match (&exported, tui) {
            (Some(_), _) => RendererChoiceSource::Environment,
            (None, None) => RendererChoiceSource::Default,
            (None, Some(_)) => RendererChoiceSource::Settings,
        };
        let started = exported
            .or_else(|| chooses_fullscreen(tui).then(|| one_variable(NO_FLICKER, "1")))
            .unwrap_or_default();
        let (local, team) = (own("settings.local.json"), own("settings.json"));
        let look_up = |name: &str| {
            let from_settings = first_of(&[&carried, &local, &team, &user], name);
            let from_settings = from_settings.map(|value| (value, RendererChoiceSource::Settings));
            from_settings.or_else(|| Some((started.get(name)?.clone(), started_source)))
        };
        if let Some((value, source)) = look_up(CLASSIC_RENDERER)
            && is_flag_on(&value)
        {
            return RendererDecision {
                is_fullscreen: false,
                source,
            };
        }
        let no_flicker = look_up(NO_FLICKER);
        if let Some((value, source)) = &no_flicker
            && !js::trim(value).is_empty()
        {
            return RendererDecision {
                is_fullscreen: is_flag_on(value),
                source: *source,
            };
        }
        let is_of_settings = no_flicker.is_some() || tui.is_some();
        RendererDecision {
            is_fullscreen: tui.is_some_and(|tui| tui == "fullscreen"),
            source: if is_of_settings {
                RendererChoiceSource::Settings
            } else {
                started_source
            },
        }
    }

    /// `buildClaudeCommand(options)`: the command that starts a session. It writes the session's files.
    ///
    /// # Errors
    /// When one of those files cannot be written, or a shell cannot carry a path of a hook.
    pub fn build(&self, options: &SpawnCommandOptions) -> Result<String, ClaudeCommandError> {
        let platform = self.machine.platform;
        let place = options.place();
        let shell = options.shell.as_deref();
        let quoted = |argument: &str| quote_arg(argument, shell, platform);
        let cli_path = options.cli_target.as_ref().map(CliTarget::linux_cli_path);
        let mut parts = vec![quoted(cli_path.unwrap_or(&options.agent_path))];
        let mut add = |arguments: &[&str]| {
            parts.extend(arguments.iter().map(|&argument| argument.to_owned()))
        };

        let status_path = filled(options.status_output_path.as_deref());
        let files = status_path
            .map(|path| self.write_session_files(options, path))
            .transpose()?;

        let keeps_mode = options.keep_session_permission_mode && options.resume;
        // A mode this version does not know adds nothing, as in the original.
        let mode = options.permission_mode.known();
        match mode.filter(|_| !keeps_mode) {
            None | Some(PermissionMode::Default) => {}
            Some(PermissionMode::BypassPermissions) => add(&["--dangerously-skip-permissions"]),
            Some(mode) => add(&["--permission-mode", mode.as_str()]),
        }
        // A plan that is approved can go on in bypass only in a session that started like this.
        let is_bypass = mode == Some(PermissionMode::BypassPermissions);
        if options.bypass_available && !is_bypass {
            add(&["--allow-dangerously-skip-permissions"]);
        }
        let named = |path: &str| quoted(&cli_path_for_target(path, place, platform));
        if let Some(files) = &files {
            add(&["--settings", &named(&files.settings_path)]);
        }
        let left_over = held(&self.left_over_mcp_config).take();
        if let Some(path) = files.and_then(|files| files.mcp_config_path).or(left_over) {
            add(&["--mcp-config", &named(&path)]);
        }
        if options.read_only {
            add(&[
                "--tools",
                &quoted(READ_ONLY_TOOLS),
                "--strict-mcp-config",
                "--no-chrome",
            ]);
        }
        let system_prompt = appended_system_prompt(
            options.system_prompt.as_deref(),
            options.browser_automation_enabled,
        );
        if let Some(system_prompt) = filled(system_prompt.as_deref()) {
            add(&["--append-system-prompt", &quoted(system_prompt)]);
        }
        if options.browser_automation_enabled && !options.read_only {
            add(&["--no-chrome"]);
        }
        for directory in &options.readable_directories {
            let directory = match place {
                Some(_) => cli_path_for_target(directory, place, platform),
                None => directory.clone(),
            };
            add(&["--add-dir", &quoted(&directory)]);
        }
        if let Some(session_id) = filled(options.session_id.as_deref()) {
            let flag = if options.resume {
                "--resume"
            } else {
                "--session-id"
            };
            add(&[flag, &quoted(session_id)]);
        }
        let has_text = |text: &&str| !js::trim(text).is_empty();
        if let Some(model) = options.model.as_deref().filter(has_text) {
            let aliases = (self.parts.known_aliases)(&options.agent_path);
            add(&[
                "--model",
                &quoted(&to_claude_model_argument(model, &aliases)),
            ]);
        }
        if let Some(effort) = options.effort.as_deref().filter(has_text) {
            add(&["--effort", &quoted(js::trim(effort))]);
        }
        if options.non_interactive {
            add(&["--print"]);
        }
        if let Some(prompt) = filled(options.prompt.as_deref()) {
            // Outside the shells of Unix a double quote in the prompt becomes a single one.
            let keeps_quotes = filled(shell).map_or(!platform.is_windows(), is_unix_like_shell);
            let prompt = if keeps_quotes {
                prompt.to_owned()
            } else {
                prompt.replace('"', "'")
            };
            add(&[
                &quoted("--"),
                &quote_multiline_arg(&prompt, shell, platform),
            ]);
        }
        Ok(parts.join(" "))
    }

    /// `createMergedSettings(options)`: writes `settings.json` and `mcp.json` into the folder of the session.
    fn write_session_files(
        &self,
        options: &SpawnCommandOptions,
        status_path: &str,
    ) -> Result<SessionFiles, ClaudeCommandError> {
        let machine = &self.machine;
        let (disk, platform) = (&*machine.disk, machine.platform);
        let place = options.place();
        let mut base = self.base_settings(options);
        if options
            .project_root
            .as_ref()
            .is_some_and(|root| *root != options.cwd)
        {
            let path = self.join(&[&options.cwd, ".claude", "settings.local.json"]);
            let own = self.settings_in(&path);
            base =
                with_granted_permissions(base, own.as_ref().and_then(|own| own.get("permissions")));
        }
        let base = without_refused_default_mode(base);

        let folder = platform.dirname(status_path);
        if let Err(source) = disk.create_directories(&folder) {
            tracing::error!("[spawn_agent] Failed to create session directory: {folder} {source}");
            return Err(ClaudeCommandError::SessionFolder { folder, source });
        }
        let elsewhere = match place {
            Some(place) => Some((place, prepare_wsl_hook_transport(disk, &folder, platform)?)),
            None => None,
        };
        let hook = &self.parts.hook;
        let writer = HookWriter { hook, elsewhere };
        let status_line = match &writer.elsewhere {
            Some((place, paths)) => wsl_status_line_command(paths, place, status_path, platform),
            None => {
                let path = hook.quote_path(&to_forward_slash(status_path), CLAUDE_BRIDGE_SHELL)?;
                hook.command(CLAUDE_BRIDGE_SHELL, HookScript::Status, &[path])?
            }
        };
        let mut merged = base.clone();
        let mut set = |key: &str, value: Value| merged.insert(key.to_owned(), value);
        set(
            "statusLine",
            json!({
                "type": "command",
                "command": status_line,
                "refreshInterval": STATUS_LINE_REFRESH_INTERVAL_SECONDS,
            }),
        );
        if let Some(events_path) = filled(options.events_output_path.as_deref()) {
            set(
                "hooks",
                self.hooks(options, &base, &writer, &folder, events_path)?,
            );
        }
        let memory_folder = match place {
            Some(_) => None,
            None => account_auto_memory_directory(
                machine,
                options.account_folder.as_deref(),
                &claude_home_dir(machine),
                &options.cwd,
                &base,
            ),
        };
        if let Some(memory_folder) = filled(memory_folder.as_deref()) {
            set("autoMemoryDirectory", memory_folder.into());
        }
        let is_bypass = options.permission_mode.known() == Some(PermissionMode::BypassPermissions);
        if options.skip_bypass_warning && is_bypass {
            set("skipDangerousModePermissionPrompt", true.into());
        }

        let Some((url, token)) = options.mcp_server_unless_off() else {
            let settings_path = self.write_settings(&folder, merged)?;
            return Ok(SessionFiles {
                settings_path,
                mcp_config_path: None,
            });
        };
        let directory = &folder;
        let input = McpServerInput {
            url,
            token,
            place,
            directory,
        };
        let server = kangentic_mcp_server(disk, platform, input)?;
        let config = json!({ "mcpServers": { "kangentic": claude_mcp_server_entry(&server) } });
        let mcp_config_path = self.join(&[&folder, "mcp.json"]);
        disk.write(&mcp_config_path, js::stringify_pretty(&config).as_bytes())?;
        let written =
            with_kangentic_allowed(merged).and_then(|merged| self.write_settings(&folder, merged));
        match written {
            Ok(settings_path) => Ok(SessionFiles {
                settings_path,
                mcp_config_path: Some(mcp_config_path),
            }),
            Err(error) => {
                *held(&self.left_over_mcp_config) = Some(mcp_config_path);
                Err(error)
            }
        }
    }

    fn write_settings(&self, folder: &str, settings: Record) -> Result<String, ClaudeCommandError> {
        let path = self.join(&[folder, "settings.json"]);
        let text = js::stringify_pretty(&Value::Object(settings));
        self.machine.disk.write(&path, text.as_bytes())?;
        Ok(path)
    }

    /// The hooks of the settings, with the app's own after them.
    fn hooks(
        &self,
        options: &SpawnCommandOptions,
        base: &Record,
        writer: &HookWriter<'_>,
        folder: &str,
        events_path: &str,
    ) -> Result<Value, ClaudeCommandError> {
        let machine = &self.machine;
        let platform = machine.platform;
        let place = options.place();
        let events_path = to_forward_slash(events_path);
        let decision_path = to_forward_slash(&plan_approval_decision_path(folder, platform));
        let servers = self.parts.browser_servers.names(&options.cwd, place);

        let user_settings = self.user_settings(place);
        let layers =
            [base.get("permissions"), user_settings.get("permissions")].map(permission_lists);
        let browser_prefixes: Vec<String> = if options.browser_automation_enabled {
            servers
                .iter()
                .map(|name| browser_server_tool_prefix(name))
                .collect()
        } else {
            Vec::new()
        };
        let rules = plan_tool_approval_rules(&layers, &browser_prefixes);
        let kind = WslHookReplyKind::PlanApproval;
        let answers_plan =
            writer.reply(machine, kind, &claude_plan_approval_spec(), |hook, spec| {
                plan_approval_command(
                    hook,
                    CLAUDE_BRIDGE_SHELL,
                    &decision_path,
                    &events_path,
                    spec,
                )
            })?;
        let answers_tools = rules.map(|rules| {
            writer.reply(
                machine,
                kind,
                &claude_plan_tool_approval_spec(rules),
                |hook, spec| {
                    plan_approval_command(
                        hook,
                        CLAUDE_BRIDGE_SHELL,
                        &decision_path,
                        &events_path,
                        spec,
                    )
                },
            )
        });
        let answers_tools = answers_tools.transpose()?;

        let server = SessionMcpServer {
            enabled: options.mcp_server_enabled,
            url: options.mcp_server_url.as_deref(),
            token: options.mcp_server_token.as_deref(),
        };
        let background_shell_hint_command =
            offers_mark_background_service(server, self.parts.names_task_session)
                .then(|| {
                    let spec = claude_background_shell_hint_spec();
                    writer.reply(
                        machine,
                        WslHookReplyKind::BackgroundShellHint,
                        &spec,
                        |hook, spec| background_shell_hint_command(hook, CLAUDE_BRIDGE_SHELL, spec),
                    )
                })
                .transpose()?;

        let spec = claude_browser_policy_spec(servers, &self.parts.config_path);
        let browser_policy = MatchedCommand {
            matcher: spec.matcher(),
            command: writer.reply(
                machine,
                WslHookReplyKind::BrowserPolicy,
                &spec,
                |hook, spec| browser_policy_command(hook, CLAUDE_BRIDGE_SHELL, spec),
            )?,
        };
        let design_edit = options
            .edit_folders
            .as_deref()
            .map(|folders| {
                let spec = claude_design_edit_spec(machine, folders, place);
                let command = writer.reply(
                    machine,
                    WslHookReplyKind::DesignEdit,
                    &spec,
                    |hook, spec| design_edit_command(hook, CLAUDE_BRIDGE_SHELL, spec),
                );
                command.map(|command| MatchedCommand {
                    matcher: design_edit_matcher(&spec.tools),
                    command,
                })
            })
            .transpose()?;

        let context = filled(options.session_start_context.as_deref());
        let (session_start_context, session_start_context_command) =
            match (context, &writer.elsewhere) {
                (Some(text), Some((place, paths))) => {
                    let spec = encode_hook_spec(
                        &json!({ "reply": claude_session_start_context_reply(text) }),
                    );
                    let kind = WslHookReplyKind::SessionStartContext;
                    let command = wsl_hook_reply_command(paths, place, kind, &spec, platform);
                    (None, Some(command))
                }
                (text, _) => (text.map(str::to_owned), None),
            };
        let hook_options = BuildHooksOptions {
            capture_prompt_text: options.capture_prompt_text,
            plan_approval_command: Some(answers_plan),
            plan_tool_approval_command: answers_tools,
            background_shell_hint_command,
            browser_policy: Some(browser_policy),
            design_edit,
            session_start_context,
            session_start_context_command,
        };

        // A setting that is text comes in letter by letter, as in the original.
        let mut all = spread(truthy(base.get("hooks")));
        let lists = all
            .iter()
            .filter_map(|(event, entries)| Some((event.clone(), items_of(entries)?)));
        let lists: ClaudeHooks = lists.collect();
        let built = match &writer.elsewhere {
            Some((place, paths)) => {
                let command = |event: EventType, directives: &[String]| {
                    let event = event.as_str();
                    Ok(wsl_hook_event_command(
                        paths, place, event, directives, platform,
                    ))
                };
                build_hooks(&command, lists, &hook_options)?
            }
            None => build_hooks(
                &claude_event_command(writer.hook, &events_path),
                lists,
                &hook_options,
            )?,
        };
        for (event, entries) in built {
            // What is no list stands in the way only where the app adds an entry, and stays as it is where it adds none.
            if let Some(known) = truthy(all.get(&event)) {
                match items_of(known) {
                    None => return Err(ClaudeCommandError::NotAList(format!("hooks.{event}"))),
                    Some(items) if items.len() == entries.len() => continue,
                    Some(_) => {}
                }
            }
            all.insert(event, Value::Array(entries));
        }
        Ok(Value::Object(all))
    }
}
