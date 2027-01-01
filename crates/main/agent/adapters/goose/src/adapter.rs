//! `goose-adapter.ts`: how the app starts Goose, and reads what it did.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{AgentDetector, AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_print::{CliStart, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, cli_path_for_target, place_from_stored, remote_export_path,
};
use kangentic_agent_common::agent::hooks::hook_utils::parse_bridge_event_line;
use kangentic_agent_common::agent::hooks::wsl_hook_transport::WslHookCopyError;
use kangentic_agent_common::agent::prompt::auto_name::{build_summarize_prompt, title_from_answer};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_agent_launch::answer::run_cli_print_answer;
use kangentic_agent_launch::conversation::{
    MAX_PARSE_SOURCE_BYTES, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_agent_launch::hooks::{FileChangeTool, kangentic_mcp_relay, kangentic_mcp_relay_env};
use kangentic_agent_launch::launch::RemoteFileDeclaration;
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_agent_launch::terminal::ProgramStatusParser;
use kangentic_shared_types::{
    AgentCapabilities, AgentPermissionEntry, AnswerCapabilities, Number, OrUnknown, PermissionMode,
    RemoteTranscriptSnapshot, SessionEvent, SessionUsagePatch, StoredCliTarget,
    TranscriptPageUnavailableReason, TranscriptToolCounts, TranscriptUsage,
};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::MissedTickBehavior;

use super::export::{GooseExport, read_goose_export_file};
use super::hooks::{
    GOOSE_EVENTS_PATH_ENV, GOOSE_WSL_HOOK_COPY_NAME, GooseHookTransport, goose_windows_hook_path,
    remove_goose_hooks, write_goose_hooks,
};
use super::relay::{
    GOOSE_RELAY_NAME, free_relay_name, goose_configured_names, goose_mcp_wiring, goose_word,
    resumed_relay_name,
};
use super::session_store::{
    GooseDatabaseStamp, GooseStore, goose_config_path, goose_sessions_database_path,
};
use super::terminal::{goose_detector, goose_program_status_parser};
use crate::js;
use crate::spawn::{
    AdapterServices, AgentRunError, ParsedTranscript, SpawnOptions, full, quote_prompt,
};
use crate::store::TimeWindow;

const GOOSE_USAGE_POLL: Duration = Duration::from_secs(3);

/// `GOOSE_MODE_BY_PERMISSION`. A mode this version does not know gets the default one's.
const fn goose_mode(permission: Option<PermissionMode>) -> &'static str {
    match permission {
        Some(PermissionMode::Plan | PermissionMode::DontAsk) => "chat",
        Some(PermissionMode::Default | PermissionMode::AcceptEdits) | None => "smart_approve",
        Some(PermissionMode::Auto | PermissionMode::BypassPermissions) => "auto",
    }
}

/// What a session of this app was started with.
#[derive(Debug, Clone)]
struct Launch {
    session_name: Option<String>,
    is_elsewhere: bool,
}

type Launches = Arc<Mutex<HashMap<String, Launch>>>;

fn held(launches: &Launches) -> std::sync::MutexGuard<'_, HashMap<String, Launch>> {
    launches.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whose conversation to read, and where.
#[derive(Debug, Clone, Copy, Default)]
pub struct GooseTranscriptInput<'a> {
    pub agent_session_id: Option<&'a str>,
    pub place: Option<&'a CliPlace>,
    pub window: TimeWindow,
}

/// `GooseAdapter`. The app has one. Its functions that are not `async` read files and block.
pub struct GooseAdapter {
    services: AdapterServices,
    store: Arc<GooseStore>,
    detector: AgentDetector,
    hook_holds: SharedFolderHolds,
    launches: Launches,
}

impl GooseAdapter {
    pub const NAME: &'static str = "goose";
    pub const DISPLAY_NAME: &'static str = "Goose CLI";
    pub const SESSION_TYPE: &'static str = "goose_agent";
    /// `true` in the original, whose hooks are scripts for the user's node. Here they start this app's own program.
    pub const HOOKS_RUN_NODE: bool = false;
    pub const PROCESS_NAMES: &'static [&'static str] = &["goose"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = true;
    pub const KANGENTIC_MCP: &'static str = "per-session";
    pub const RESUME_PROMPT_DELIVERY: &'static str = "command-line";
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "goose";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[],
        project: &[
            ".agents/plugins/kangentic-goose/plugin.json",
            ".agents/plugins/kangentic-goose/hooks/hooks.json",
            ".kangentic/goose-wsl-hook.sh",
        ],
        private: &[],
    };
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::Default;
    pub const PASTED_IMAGE_REFERENCE_TEMPLATE: &'static str = "Read this image: {path} ";
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    /// `runtime.activity.kind`
    pub const ACTIVITY: &'static str = "hooks_and_pty";
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = false;
    /// `runtime.streamOutput.suppressesPtyFallback`
    pub const STREAM_SUPPRESSES_PTY_FALLBACK: bool = false;
    pub const EXIT_SEQUENCE: [&'static str; 2] = ["\x03", "/exit\r"];
    pub const ANSWER_CAPABILITIES: AnswerCapabilities = AnswerCapabilities {
        streaming: false,
        search: false,
        model: true,
        effort: false,
        default_effort: None,
    };

    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        Self {
            store: Arc::new(GooseStore::new(services.store.clone())),
            detector: goose_detector(Arc::clone(&services.detection), &services.home),
            hook_holds: SharedFolderHolds::new(services.platform),
            launches: Launches::default(),
            services,
        }
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Plan, "Plan (Chat Only, No File Access)"),
            (PermissionMode::Default, "Default (Smart Approve)"),
            (
                PermissionMode::BypassPermissions,
                "Auto (Skip All Approvals)",
            ),
        ];
        let entry = |(mode, label): (PermissionMode, &str)| AgentPermissionEntry {
            mode: OrUnknown::Known(mode),
            label: label.to_owned(),
        };
        entries.map(entry).into()
    }

    /// `fileChangeTools`
    #[must_use]
    pub fn file_change_tools() -> Vec<FileChangeTool> {
        let tool = |tool: &str| FileChangeTool {
            tool: tool.to_owned(),
            path_field: "path".to_owned(),
        };
        ["write", "edit"].map(tool).into()
    }

    /// `discoverCapabilities(cliPath)`: Goose has no list of models to ask for.
    #[must_use]
    pub fn capabilities() -> AgentCapabilities {
        AgentCapabilities {
            supports_model_override: Some(true),
            ..AgentCapabilities::default()
        }
    }

    /// `runtime.statusFile.parseEvent(line)`
    #[must_use]
    pub fn parse_event(line: &str) -> Option<SessionEvent> {
        parse_bridge_event_line(line)
    }

    /// `runtime.streamOutput.createParser()`
    #[must_use]
    pub fn create_stream_parser() -> ProgramStatusParser {
        goose_program_status_parser()
    }

    #[must_use]
    pub const fn detect_first_output(data: &str) -> bool {
        !data.is_empty()
    }

    #[must_use]
    pub fn interpolate_template(template: &str, variables: &TemplateVars) -> String {
        interpolate_template(template, variables)
    }

    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        self.detector.detect(override_path, options).await
    }

    pub fn invalidate_detection_cache(&self) {
        self.detector.invalidate_cache();
    }

    fn database_path(&self) -> String {
        let environment = (self.services.environment)();
        goose_sessions_database_path(&environment, self.services.platform, &self.services.home)
    }

    /// `buildCommand(options)`. It also writes the hooks and notes the launch.
    ///
    /// # Errors
    /// When the script a Goose elsewhere needs cannot be copied into the folder.
    pub fn build_command(&self, options: &SpawnOptions<'_>) -> Result<String, WslHookCopyError> {
        let platform = self.services.platform;
        let quoted = |word: &str| quote_arg(word, options.shell, platform);
        if let Some(pty_session_id) = full(options.pty_session_id) {
            let launch = Launch {
                session_name: options.session_id.map(str::to_owned),
                is_elsewhere: options.cli_target.is_some(),
            };
            held(&self.launches).insert(pty_session_id.to_owned(), launch);
        }
        if let Some(events_output_path) = options.events_output_path() {
            self.install_hooks(options, events_output_path);
        }
        let program = options
            .cli_target
            .map_or(options.agent_path, CliTarget::linux_cli_path);
        let start = if options.prompt().is_some() {
            "run"
        } else {
            "session"
        };
        let mut parts = vec![quoted(program), start.to_owned()];
        if let Some(session_id) = options.session_id() {
            if options.resume {
                parts.push("-r".to_owned());
            }
            parts.extend(["-n".to_owned(), quoted(session_id)]);
        }
        if let Some(model) = full(options.model.map(js::trim)) {
            parts.extend(["--model".to_owned(), quoted(model)]);
        }
        if let Some(extension) = self.relay_extension(options)? {
            parts.extend(["--with-extension".to_owned(), quoted(&extension)]);
        }
        if let Some(prompt) = options.prompt() {
            parts.extend([
                "-t".to_owned(),
                quote_prompt(prompt, options.shell, platform),
            ]);
            if !options.non_interactive {
                parts.push("-s".to_owned());
            }
        }
        Ok(parts.join(" "))
    }

    fn install_hooks(&self, options: &SpawnOptions<'_>, events_output_path: &str) {
        let platform = self.services.platform;
        let place = options.cli_target.map(CliTarget::place);
        let mut excluded = vec![".agents/plugins/kangentic-goose/"];
        if place.is_some() {
            excluded.push(".kangentic/");
        }
        ensure_local_git_excludes(&*self.services.disk, platform, options.cwd, &excluded);
        let session_directory = platform.dirname(events_output_path);
        let transport = place.map(|place| GooseHookTransport {
            place,
            session_directory: &session_directory,
        });
        write_goose_hooks(
            &*self.services.disk,
            platform,
            &self.services.hook,
            options.cwd,
            transport,
        );
        self.hook_holds.retain(options.pty_session_id, options.cwd);
    }

    /// `gooseRelayExtension(options)`: `None` when the launch gets no relay, or no name for one is safe.
    fn relay_extension(
        &self,
        options: &SpawnOptions<'_>,
    ) -> Result<Option<String>, WslHookCopyError> {
        if goose_mcp_wiring(options).is_none() {
            return Ok(None);
        }
        let Some(name) = self.relay_name(options) else {
            return Ok(None);
        };
        let platform = self.services.platform;
        let relay = kangentic_mcp_relay(
            &*self.services.disk,
            platform,
            &self.services.hook,
            options.cli_target.map(CliTarget::place),
            options.cwd,
            GOOSE_WSL_HOOK_COPY_NAME,
        )?;
        let words = std::iter::once(&relay.command).chain(&relay.args);
        let words: Option<Vec<String>> = words
            .map(|word| goose_word(word, options.shell, platform))
            .collect();
        Ok(words.map(|words| format!("{name}:{}", words.join(" "))))
    }

    fn relay_name(&self, options: &SpawnOptions<'_>) -> Option<String> {
        let resumed = options.session_id().filter(|_| options.resume);
        match (resumed, options.cli_target) {
            (None, Some(_)) => Some(GOOSE_RELAY_NAME.to_owned()),
            (None, None) => Some(free_relay_name(
                self.configured_names().iter().map(String::as_str),
            )),
            // What a Goose elsewhere saved cannot be read from here.
            (Some(_), Some(_)) => None,
            (Some(session_id), None) => {
                let saved = self
                    .store
                    .saved_extensions(&self.database_path(), session_id);
                resumed_relay_name(
                    saved.as_deref(),
                    |path| self.services.disk.exists(path),
                    &self.configured_names(),
                )
            }
        }
    }

    fn configured_names(&self) -> Vec<String> {
        let environment = (self.services.environment)();
        let path = goose_config_path(&environment, self.services.platform, &self.services.home);
        let config = self.services.disk.read_text(&path);
        config.map_or_else(|_| Vec::new(), |config| goose_configured_names(&config))
    }

    /// `buildEnv(options)`
    #[must_use]
    pub fn build_env(&self, options: &SpawnOptions<'_>) -> IndexMap<String, String> {
        let mode = goose_mode(options.permission_mode.known());
        let mut env = IndexMap::from([("GOOSE_MODE".to_owned(), mode.to_owned())]);
        if let Some((url, token)) = goose_mcp_wiring(options) {
            env.extend(kangentic_mcp_relay_env(url, token));
        }
        let events_output_path = options
            .events_output_path()
            .filter(|_| options.cli_target.is_none());
        if let Some(events_output_path) = events_output_path {
            env.insert(
                GOOSE_EVENTS_PATH_ENV.to_owned(),
                events_output_path.to_owned(),
            );
            if self.services.platform.is_windows() {
                let environment = (self.services.environment)();
                let exists = |path: &str| self.services.disk.exists(path);
                env.extend(goose_windows_hook_path(&environment, exists));
            }
        }
        env
    }

    /// `removeHooks(directory, sessionId)`: takes the plugin out once no session of the folder needs it.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        if let Some(session_id) = full(session_id) {
            held(&self.launches).remove(session_id);
        }
        if let Some(folder) = self.hook_holds.release(session_id, directory) {
            remove_goose_hooks(&*self.services.disk, self.services.platform, &folder);
        }
    }

    fn export_path(
        &self,
        place: Option<&CliPlace>,
        agent_session_id: Option<&str>,
    ) -> Option<String> {
        remote_export_path(place, Self::NAME, agent_session_id, self.services.platform)
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place)`: only a Goose on a host has a file for one
    /// conversation.
    #[must_use]
    pub fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let exported = self.export_path(place, Some(agent_session_id))?;
        self.services.disk.exists(&exported).then_some(exported)
    }

    /// `remoteTranscriptSnapshot(options)`: the command that prints a conversation on its host.
    #[must_use]
    pub fn remote_transcript_snapshot(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Option<RemoteTranscriptSnapshot> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh)?;
        let local_path = self.export_path(Some(&place), Some(agent_session_id))?;
        let args = [
            "session",
            "export",
            "--name",
            agent_session_id,
            "--format",
            "json",
        ];
        Some(RemoteTranscriptSnapshot {
            file: place
                .linux_cli_path()
                .unwrap_or(Self::REMOTE_CLI_NAME)
                .to_owned(),
            args: args.map(str::to_owned).into(),
            cwd: cli_path_for_target(cwd, Some(&place), self.services.platform),
            local_path,
        })
    }

    fn read_export(&self, path: &str) -> Option<GooseExport> {
        read_goose_export_file(&*self.services.disk, path)
    }

    /// `parseTranscript(agentSessionId, cwd, place)`
    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        if let Some(path) = self.export_path(place, Some(agent_session_id)) {
            return self
                .read_export(&path)
                .map_or_else(ParsedTranscript::default, |export| ParsedTranscript {
                    entries: export.entries(MAX_PARSE_SOURCE_BYTES),
                    source_path: Some(path),
                    total_position: None,
                });
        }
        if place.is_some() {
            return ParsedTranscript::default();
        }
        let database = self.database_path();
        let tail = self
            .store
            .tail(&database, agent_session_id, MAX_PARSE_SOURCE_BYTES);
        ParsedTranscript {
            entries: tail.entries,
            source_path: Some(database),
            total_position: Some(Number::from(tail.total_position)),
        }
    }

    /// `readTranscriptPage(agentSessionId, cwd, request, place)`
    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        if place.is_some() {
            return TranscriptPageRead::Unavailable(
                TranscriptPageUnavailableReason::UnsupportedAgent,
            );
        }
        self.store
            .page(&self.database_path(), agent_session_id, request)
    }

    /// Reads a conversation where it is: the copy of a host's export, or Goose's database.
    fn read_where_it_is<T>(
        &self,
        input: &GooseTranscriptInput<'_>,
        from_export: impl FnOnce(GooseExport) -> Option<T>,
        from_store: impl FnOnce(&GooseStore, &str, &str) -> Option<T>,
    ) -> Option<T> {
        if let Some(path) = self.export_path(input.place, input.agent_session_id) {
            return from_export(self.read_export(&path)?);
        }
        let agent_session_id = full(input.agent_session_id).filter(|_| input.place.is_none())?;
        from_store(&self.store, &self.database_path(), agent_session_id)
    }

    /// `transcriptUsage(input)`
    #[must_use]
    pub fn transcript_usage(&self, input: &GooseTranscriptInput<'_>) -> Option<TranscriptUsage> {
        self.read_where_it_is(input, |export| export.usage, GooseStore::transcript_usage)
    }

    /// `transcriptToolCounts(input)`
    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        input: &GooseTranscriptInput<'_>,
    ) -> Option<TranscriptToolCounts> {
        self.read_where_it_is(
            input,
            |export| export.tool_counts(input.window),
            |store, database, id| store.tool_counts(database, id, input.window),
        )
    }

    /// `transcriptToolResultTokens(input)`
    #[must_use]
    pub fn transcript_tool_result_tokens(
        &self,
        input: &GooseTranscriptInput<'_>,
    ) -> Option<IndexMap<String, Number>> {
        self.read_where_it_is(
            input,
            |export| Some(export.tool_result_tokens(input.window)),
            |store, database, id| store.tool_result_tokens(database, id, input.window),
        )
    }

    /// `attachSession(context)`: reads the session's tokens, cost and model out of Goose's database every 3 seconds,
    /// and calls `apply_usage` when they changed. It has to be called inside a tokio runtime.
    pub fn attach_session(
        &self,
        session_id: &str,
        apply_usage: impl Fn(SessionUsagePatch) + Send + 'static,
    ) -> GooseSessionAttachment {
        let launch = held(&self.launches).get(session_id).cloned();
        let session_name = launch
            .filter(|launch| !launch.is_elsewhere)
            .and_then(|launch| launch.session_name)
            .filter(|name| !name.is_empty());
        let task = session_name.map(|session_name| {
            let poll = UsagePoll {
                store: Arc::clone(&self.store),
                database: self.database_path(),
                session_name,
                last_stamp: None,
                last_usage: None,
            };
            tokio::spawn(poll.run(apply_usage))
        });
        GooseSessionAttachment {
            task,
            launches: Arc::clone(&self.launches),
            session_id: session_id.to_owned(),
        }
    }

    /// `configuredModelFromCommand(command)`: the model a command was built with, never one its prompt mentions.
    #[must_use]
    pub fn configured_model_from_command(command: &str) -> Option<String> {
        static PROMPT_FLAG: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s-t\s", ""));
        static MODEL_FLAG: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r#"--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#, ""));
        let prompt_flag = PROMPT_FLAG
            .captures(command)
            .and_then(|found| Some(found.get(0)?.start()));
        let flags = &command[..prompt_flag.unwrap_or(command.len())];
        let found = MODEL_FLAG.captures(flags)?;
        let model = (1..=3).find_map(|group| found.get(group))?;
        full(Some(js::trim(model.as_str()))).map(str::to_owned)
    }

    /// `summarize(prompt, cliPath, cwd, options)`: a title for a task.
    ///
    /// # Errors
    /// When the run gave no title.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
    ) -> Result<String, AgentRunError> {
        let prompt = build_summarize_prompt(prompt);
        let answer = self
            .answer_from_context(prompt, cli_path, cwd, model)
            .await?;
        Ok(title_from_answer(&answer)?)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model)`: one run with no tools and no session of its own.
    ///
    /// # Errors
    /// When the run gave no answer.
    pub async fn answer_from_context(
        &self,
        prompt: String,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
    ) -> Result<String, AgentRunError> {
        let targets = &self.services.targets;
        let cli_target = targets.resolve_cli_target(Some(cli_path), true).await?;
        let options = answer_run(prompt, cli_path, cwd, model, cli_target);
        Ok(run_cli_print_answer(&self.services.runs, options).await?)
    }
}

fn answer_run(
    prompt: String,
    cli_path: &str,
    cwd: &str,
    model: Option<&str>,
    cli_target: Option<CliTarget>,
) -> RunCliPrintOptions {
    let mut args = ["run", "-i", "-", "--no-session", "-q"]
        .map(str::to_owned)
        .to_vec();
    if let Some(model) = full(model) {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    let mode = goose_mode(Some(PermissionMode::Plan));
    RunCliPrintOptions {
        start: CliStart {
            cli_path: cli_path.to_owned(),
            args,
            cwd: cwd.to_owned(),
            env: IndexMap::from([("GOOSE_MODE".to_owned(), Some(mode.to_owned()))]),
            cli_target,
        },
        prompt,
        ..RunCliPrintOptions::default()
    }
}

/// Reads one session's usage while its terminal is open.
struct UsagePoll {
    store: Arc<GooseStore>,
    database: String,
    session_name: String,
    last_stamp: Option<GooseDatabaseStamp>,
    last_usage: Option<SessionUsagePatch>,
}

impl UsagePoll {
    async fn run(mut self, apply_usage: impl Fn(SessionUsagePatch) + Send + 'static) {
        let mut ticks = tokio::time::interval(GOOSE_USAGE_POLL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            let read = spawn_blocking(move || {
                let usage = self.changed_usage();
                (self, usage)
            });
            let Ok((poll, usage)) = read.await else {
                return;
            };
            self = poll;
            if let Some(usage) = usage {
                apply_usage(usage);
            }
        }
    }

    /// The session's usage, when the database was written to and it is another one than last time.
    fn changed_usage(&mut self) -> Option<SessionUsagePatch> {
        let stamp = self.store.stamp(&self.database)?;
        if self.last_stamp == Some(stamp) {
            return None;
        }
        let session = self.store.session(&self.database, &self.session_name)?;
        self.last_stamp = Some(stamp);
        let usage = session.usage()?;
        if self.last_usage.as_ref() == Some(&usage) {
            return None;
        }
        self.last_usage = Some(usage.clone());
        Some(usage)
    }
}

/// `SessionAttachment`. Dropping it is the original's `dispose()`: the reads end, and the launch is forgotten.
#[must_use = "the reads end when it is dropped"]
pub struct GooseSessionAttachment {
    task: Option<JoinHandle<()>>,
    launches: Launches,
    session_id: String,
}

impl Drop for GooseSessionAttachment {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
        held(&self.launches).remove(&self.session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_without_tools_or_a_session() {
        let run = answer_run(
            "question".to_owned(),
            "/usr/bin/goose",
            "/home",
            Some("gpt-4o"),
            None,
        );
        assert_eq!(
            run.start.args,
            ["run", "-i", "-", "--no-session", "-q", "--model", "gpt-4o"]
        );
        assert_eq!(run.start.env["GOOSE_MODE"].as_deref(), Some("chat"));
        assert_eq!(
            (
                run.start.cli_path.as_str(),
                run.start.cwd.as_str(),
                run.prompt.as_str()
            ),
            ("/usr/bin/goose", "/home", "question")
        );
        let plain = answer_run(String::new(), "goose", "/home", None, None);
        assert_eq!(plain.start.args.len(), 5);
    }
}
