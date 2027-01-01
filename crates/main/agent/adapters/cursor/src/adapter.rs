//! Cursor, as the app sees any agent.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_print::{
    CliStart, OnChunk, PromptVia, RunCliPrintOptions,
};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliRunError, CliTarget, RunVariables, place_from_stored,
};
use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_agent_common::agent::prompt::answer_run_directory::answer_home_for_place;
use kangentic_agent_common::agent::prompt::auto_name::{
    build_summarize_prompt, run_cli_print_summarize,
};
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions};
use kangentic_agent_launch::accounts::{AgentAccountSupport, KeyFileAccountSupport};
use kangentic_agent_launch::answer::{
    ANSWER_STREAM_OUTPUT_BUDGET, StreamLines, run_cli_print_answer,
};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, kangentic_mcp_server, mcp_bridge_script_env,
    start_run_mcp_relay,
};
use kangentic_agent_launch::launch::{
    CreateSessionRequest, DiscoveryWarmup, FreshLaunch, FreshSessionAgent, RemoteFileDeclaration,
    SPAWN_DISCOVERY_SETTLE, SessionIdRead,
};
use kangentic_agent_launch::terminal::identify_login_failure;
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCapabilities, AgentPermissionEntry, AnswerCapabilities, PermissionMode, SessionIdCreation,
    SessionUsageModel, SessionUsagePatch, StoredCliTarget,
};

use super::answer_stream::{CursorAnswerReducer, cursor_init_session_id, extract_cursor_answer};
use super::answer_workspace::{CursorMcpEntry, remove_cursor_chat, write_cursor_answer_workspace};
use super::capability_discovery::CursorModels;
use super::command_builder::{
    build_cursor_command, cursor_env, hooked_events_path, keeps_session_screen, model_of_command,
};
use super::hook_config::{CursorWslHooks, remove_cursor_project_hooks, write_cursor_project_hooks};
use super::project_mcp_config::{
    cursor_project_mcp_config_problem, remove_cursor_project_mcp_config,
    write_cursor_project_mcp_config,
};
use super::session_paths::{
    cursor_transcript_file_path, locate_cursor_transcript_file, resolve_cursor_transcript_read_path,
};
use super::stream::CursorStreamParser;
use super::transcript::{parse_cursor_transcript, read_cursor_transcript_page};
use crate::cli::run_cli;
use crate::json::{filled_text, parse_record};
use crate::text::{filled, first_units};
use crate::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, Machine, McpConnection,
    OnAnswerEvent, ParsedTranscript, SettingsChangeSpec, SpawnCommandOptions, blocking, lock,
};

const CREATE_CHAT_TIMEOUT: Duration = Duration::from_secs(20);
const ABOUT_TIMEOUT: Duration = Duration::from_secs(5);

/// Is given what a session is known to use.
pub type ApplyUsage = Box<dyn FnOnce(SessionUsagePatch) + Send>;

/// How a running session was started.
#[derive(Clone)]
struct SessionLaunch {
    cli_path: String,
    target: Option<CliTarget>,
    /// The command names a model, so nobody has to ask which it is.
    model_passed: bool,
}

type SessionLaunches = Arc<Mutex<HashMap<String, SessionLaunch>>>;

pub struct CursorAdapter {
    services: AgentServices,
    models: Arc<CursorModels>,
    detector: Arc<AgentDetector>,
    discovery_warmup: DiscoveryWarmup,
    hook_holds: SharedFolderHolds,
    mcp_holds: SharedFolderHolds,
    /// Held while the project's files and their holds change together, which the original does in one turn. Without
    /// it, a session that ends could take out what one that starts has just written.
    project_files: Mutex<()>,
    /// By the id of the terminal's session.
    session_launches: SessionLaunches,
}

impl CursorAdapter {
    pub const NAME: &'static str = "cursor";
    pub const DISPLAY_NAME: &'static str = "Cursor CLI";
    pub const REPORTS_COMPACTION: bool = true;
    pub const SESSION_TYPE: &'static str = "cursor_agent";
    /// `resumePromptDelivery` is `typed`. A new session takes its prompt from the command.
    pub const TYPES_RESUME_PROMPT: bool = true;
    /// `kangenticMcp`
    pub const HAS_MCP_PER_SESSION: bool = true;
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "cursor-agent";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[],
        project: &[
            ".cursor/mcp.json",
            ".cursor/hooks.json",
            ".kangentic/cursor-wsl-hook.sh",
        ],
        private: &[],
    };
    pub const TRANSCRIPT_HAS_TIMESTAMPS: bool = false;
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::BypassPermissions;
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = false;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    pub const ACTIVITY: ActivityDetection = ActivityDetection::HooksAndPty;
    pub const EXIT_SEQUENCE: &'static [&'static str] = &["\u{3}"];

    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        let mut config = AgentDetectorConfig::new("cursor-agent", Arc::new(parse_cursor_version));
        config.binary_aliases = vec!["agent".to_owned()];
        config.supports_wsl_cli = true;
        let platform = services.machine.platform;
        Self {
            models: Arc::default(),
            detector: Arc::new(AgentDetector::new(config, Arc::clone(&services.detection))),
            discovery_warmup: DiscoveryWarmup::new(),
            hook_holds: SharedFolderHolds::new(platform),
            mcp_holds: SharedFolderHolds::new(platform),
            project_files: Mutex::default(),
            session_launches: SessionLaunches::default(),
            services,
        }
    }

    #[must_use]
    pub fn accounts() -> AgentAccountSupport {
        AgentAccountSupport::KeyFile(KeyFileAccountSupport {
            key_env_vars: ["CURSOR_API_KEY", "CURSOR_AUTH_TOKEN"]
                .map(str::to_owned)
                .into(),
            ..KeyFileAccountSupport::default()
        })
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Default, "Interactive (Confirm Changes)"),
            (PermissionMode::AcceptEdits, "Interactive (Skip Approvals)"),
            (PermissionMode::Plan, "Plan (Read-Only)"),
            (
                PermissionMode::BypassPermissions,
                "Non-Interactive (Full Access)",
            ),
        ];
        let entries = entries.map(|(mode, label)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        });
        entries.into()
    }

    #[must_use]
    pub const fn answer_capabilities() -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: true,
            search: true,
            model: true,
            effort: false,
            default_effort: None,
        }
    }

    /// The conversation on a host, to be read from there. Also when it has not begun.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh);
        let path = place.map(|place| {
            cursor_transcript_file_path(self.machine(), cwd, agent_session_id, Some(&place))
        });
        path.into_iter().collect()
    }

    /// `identifyCursorUserSetupFailure(finalOutput)`
    #[must_use]
    pub fn identify_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
        static LOGIN_SENTENCES: LazyLock<[JsRegex; 2]> = LazyLock::new(|| {
            [
                r"^Error: Authentication required\. Run '.+ login', pass --api-key/--auth-token, or set CURSOR_API_KEY/CURSOR_AUTH_TOKEN\.$",
                r"^\S* ?Warning: The provided API key is invalid\.$",
            ]
            .map(|source| JsRegex::new(source, ""))
        });
        identify_login_failure(final_output, |line| {
            LOGIN_SENTENCES
                .iter()
                .any(|sentence| sentence.is_match(line))
        })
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
        self.discovery_warmup.reset();
    }

    /// `ensureTrust()`: waits a while for the list of models, by which a launch finds the id of a model. Has to be
    /// called inside a tokio runtime.
    pub async fn ensure_trust(&self) {
        let discover = |cli_path: &str| {
            let (models, detection) = (
                Arc::clone(&self.models),
                Arc::clone(&self.services.detection),
            );
            let cli_path = cli_path.to_owned();
            async move { Ok::<_, Infallible>(models.discover(&detection, &cli_path, false).await) }
        };
        let cli_paths = self.detector.live_found_paths();
        self.discovery_warmup
            .settle(&cli_paths, discover, SPAWN_DISCOVERY_SETTLE)
            .await;
    }

    /// `buildCommand(options)`. Adds the app's hooks and its MCP server to the project's files as well, so it
    /// blocks. A session starts without what cannot be added.
    #[must_use]
    pub fn build_command(&self, options: &SpawnCommandOptions) -> String {
        let platform = self.machine().platform;
        let session = filled(options.pty_session_id.as_deref());
        let model = filled(options.model.as_deref()).map(|model| self.models.resolve(model));
        let changing = lock(&self.project_files);
        if self.add_hooks(options) {
            self.hook_holds.retain(session, &options.cwd);
        }
        let has_mcp = self.add_mcp_server(options);
        if has_mcp {
            self.mcp_holds.retain(session, &options.cwd);
        }
        drop(changing);
        let command = build_cursor_command(options, platform, &model.unwrap_or_default(), has_mcp);
        if let Some(session) = session {
            let resumes = options.resume && filled(options.session_id.as_deref()).is_some();
            let launch = SessionLaunch {
                cli_path: options.agent_path.clone(),
                target: options.cli_target.clone(),
                model_passed: !resumes && model_of_command(&command).is_some(),
            };
            lock(&self.session_launches).insert(session.to_owned(), launch);
        }
        command
    }

    fn add_hooks(&self, options: &SpawnCommandOptions) -> bool {
        let Some(events_path) = hooked_events_path(options) else {
            return false;
        };
        let (disk, platform) = (&*self.machine().disk, self.machine().platform);
        let session_directory = platform.dirname(events_path);
        let elsewhere = options.place().map(|place| CursorWslHooks {
            place,
            session_directory: &session_directory,
        });
        write_cursor_project_hooks(disk, platform, &self.services.hook, &options.cwd, elsewhere)
    }

    fn add_mcp_server(&self, options: &SpawnCommandOptions) -> bool {
        let (disk, platform) = (&*self.machine().disk, self.machine().platform);
        let entry = options
            .mcp_connection()
            .and_then(|connection| self.session_mcp_entry(options, connection));
        entry.is_some_and(|entry| {
            write_cursor_project_mcp_config(disk, platform, &options.cwd, entry)
        })
    }

    /// `cursorSessionMcpEntry(options)`
    fn session_mcp_entry(
        &self,
        options: &SpawnCommandOptions,
        connection: McpConnection<'_>,
    ) -> Option<CursorMcpEntry> {
        let Some(place) = options.place() else {
            return Some(CursorMcpEntry::Address);
        };
        let (disk, platform) = (&*self.machine().disk, self.machine().platform);
        let input = McpServerInput {
            url: connection.url,
            token: connection.token,
            place: Some(place),
            directory: &platform.dirname(filled(options.events_output_path.as_deref())?),
        };
        match kangentic_mcp_server(disk, platform, input) {
            Ok(server) => Some(CursorMcpEntry::for_server(&server)),
            Err(error) => {
                tracing::warn!(
                    "[cursor] Could not prepare the WSL MCP bridge; the session runs without Kangentic tools: {error}"
                );
                None
            }
        }
    }

    /// `buildEnv(options)`
    #[must_use]
    pub fn build_env(&self, options: &SpawnCommandOptions) -> Option<IndexMap<String, String>> {
        cursor_env(options, self.machine().platform)
    }

    /// Why sessions in a folder would have none of the app's tools.
    #[must_use]
    pub fn kangentic_mcp_blocked_reason(&self, working_directory: &str) -> Option<String> {
        let machine = self.machine();
        let path =
            cursor_project_mcp_config_problem(&*machine.disk, machine.platform, working_directory)?;
        Some(t!(
            "{agentName} cannot load Kangentic's tools here: {configPath} is not JSON Kangentic can add its server to. Fix or remove it, then close Settings to retry.",
            agentName = Self::DISPLAY_NAME,
            configPath = path
        ))
    }

    /// `runtime.sessionId.fromOutput(data)`
    #[must_use]
    pub fn session_id_from_output(data: &str) -> Option<String> {
        static SESSION: LazyLock<JsRegex> = LazyLock::new(|| {
            let source = r#""session_id"\s*:\s*"([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})""#;
            JsRegex::new(source, "")
        });
        SESSION.group(data, 1).map(str::to_owned)
    }

    /// `runtime.streamOutput.createParser()`
    #[must_use]
    pub fn create_stream_parser(&self) -> CursorStreamParser {
        CursorStreamParser::new(Arc::clone(&self.models), Arc::clone(&self.machine().clock))
    }

    /// `attachSession(context)`: asks Cursor which model a session uses, unless its command names one. An agent that
    /// is taken back after a restart is not asked. Has to be called inside a tokio runtime.
    pub fn attach_session(
        &self,
        session_id: &str,
        taking_back: bool,
        apply_usage: ApplyUsage,
    ) -> CursorAttachment {
        let launch = lock(&self.session_launches).get(session_id).cloned();
        let apply_usage = Arc::new(Mutex::new(Some(apply_usage)));
        let attachment = CursorAttachment {
            session_id: session_id.to_owned(),
            session_launches: Arc::clone(&self.session_launches),
            apply_usage: Arc::clone(&apply_usage),
        };
        if taking_back || launch.as_ref().is_some_and(|launch| launch.model_passed) {
            return attachment;
        }
        let (models, detector) = (Arc::clone(&self.models), Arc::clone(&self.detector));
        let detection = Arc::clone(&self.services.detection);
        tokio::spawn(async move {
            let model = model_cursor_uses(&models, &detector, &detection, launch).await;
            // Taken out first, so that the caller may end the attachment from within.
            let apply_usage = lock(&apply_usage).take();
            if let (Some(model), Some(apply_usage)) = (model, apply_usage) {
                apply_usage(SessionUsagePatch {
                    model: Some(model),
                    ..SessionUsagePatch::default()
                });
            }
        });
        attachment
    }

    /// Takes the app out of the project's files once no session of the folder needs it. Without a session, at once.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        let session = filled(session_id);
        let (disk, platform) = (&*self.machine().disk, self.machine().platform);
        let changing = lock(&self.project_files);
        if let Some(folder) = self.hook_holds.release(session, directory) {
            remove_cursor_project_hooks(disk, platform, &self.services.hook, &folder);
        }
        if let Some(folder) = self.mcp_holds.release(session, directory) {
            remove_cursor_project_mcp_config(disk, platform, &folder);
        }
        drop(changing);
        if let Some(session) = session {
            lock(&self.session_launches).remove(session);
        }
    }

    #[must_use]
    pub fn usage_from_output(&self, data: &str) -> Option<SessionUsagePatch> {
        self.create_stream_parser().parse_telemetry(data)?.usage
    }

    /// The model a command names.
    #[must_use]
    pub fn configured_model_from_command(&self, command: &str) -> Option<SessionUsageModel> {
        let id = model_of_command(command)?;
        let display_name = self.models.display_name(&id);
        Some(SessionUsageModel {
            display_name: display_name.unwrap_or_else(|| id.clone()),
            id,
            effort: None,
            reported_by_agent: None,
        })
    }

    #[must_use]
    pub const fn detect_first_output(data: &str) -> bool {
        !data.is_empty()
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place, reportedPath)`
    #[must_use]
    pub fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> Option<String> {
        locate_cursor_transcript_file(self.machine(), agent_session_id, cwd, place, reported_path)
    }

    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> ParsedTranscript {
        let machine = self.machine();
        let path = resolve_cursor_transcript_read_path(
            machine,
            agent_session_id,
            cwd,
            place,
            reported_path,
        );
        let most = self.services.limits.parse_window_bytes;
        parse_cursor_transcript(machine, agent_session_id, &path, most)
    }

    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        cwd: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> TranscriptPageRead {
        let machine = self.machine();
        let path = resolve_cursor_transcript_read_path(
            machine,
            agent_session_id,
            cwd,
            place,
            reported_path,
        );
        read_cursor_transcript_page(machine, agent_session_id, &path, request)
    }

    /// `discoverCapabilities(cliPath, forceRefresh)`. Has to be called inside a tokio runtime.
    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        let detection = &self.services.detection;
        self.models
            .discover(detection, cli_path, force_refresh)
            .await
    }

    /// What to type for settings the user changed.
    #[must_use]
    pub fn injection_sequence(&self, change: SettingsChangeSpec<'_>) -> Vec<String> {
        let model = filled(change.model).filter(|_| change.model_changed);
        let typed = model.map(|model| format!("/model {}", self.models.resolve(model)));
        typed.into_iter().collect()
    }

    /// `summarize(prompt, cliPath, cwd, options)`: a short name for a text.
    ///
    /// # Errors
    /// When the run fails, or gives no name.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
    ) -> Result<String, AnswerError> {
        let mut args = ["--trust", "--output-format", "text"]
            .map(str::to_owned)
            .to_vec();
        args.extend(self.model_arguments(model));
        args.push("-p".to_owned());
        let options = RunCliPrintOptions {
            start: CliStart {
                cli_path: cli_path.to_owned(),
                args,
                cwd: cwd.to_owned(),
                cli_target: self.resolve_target(cli_path).await?,
                ..CliStart::default()
            },
            prompt: build_summarize_prompt(prompt),
            prompt_via: PromptVia::Argument,
            ..RunCliPrintOptions::default()
        };
        Ok(run_cli_print_summarize(&self.services.runs, options).await?)
    }

    fn model_arguments(&self, model: Option<&str>) -> Vec<String> {
        let model = filled(model).map(|model| ["--model".to_owned(), self.models.resolve(model)]);
        model.into_iter().flatten().collect()
    }

    async fn resolve_target(&self, cli_path: &str) -> Result<Option<CliTarget>, WslFactsError> {
        let targets = &self.services.detection.targets;
        targets.resolve_cli_target(Some(cli_path), true).await
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`: one question, asked without a terminal. The run is
    /// always in the app's own folder for answers, whose files say what it may do.
    ///
    /// # Errors
    /// When the run cannot be prepared or started, or gives no answer.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let cli_target = self.resolve_target(cli_path).await?;
        let place = cli_target.as_ref().map(CliTarget::place).cloned();
        let answer_home = answer_home_for_place(cwd, place.as_ref());
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            cwd: answer_home.clone(),
            cli_target,
            ..CliStart::default()
        };
        if options.retrieval.is_none() {
            if place.is_some() {
                let disk = Arc::clone(&self.machine().disk);
                blocking(move || disk.create_directories(&answer_home)).await?;
            }
            return self.run_answer(prompt, start, options).await;
        }
        let run_directory = options.run_directory.clone();
        // A run elsewhere needs a folder of its own for the bridge to the app's server.
        if place.is_some() && filled(run_directory.as_deref()).is_none() {
            let answers = &self.services.answers;
            let run = |directory: String| self.search_and_answer(prompt, start, options, directory);
            return answers.with_answer_run_directory(run).await;
        }
        let directory = run_directory.unwrap_or(answer_home);
        self.search_and_answer(prompt, start, options, directory)
            .await
    }

    /// Runs with the app's search, from a folder of the run.
    async fn search_and_answer(
        &self,
        prompt: &str,
        mut start: CliStart,
        options: AnswerOptions,
        directory: String,
    ) -> Result<String, AnswerError> {
        let Some(retrieval) = options.retrieval.clone() else {
            return self.run_answer(prompt, start, options).await;
        };
        let place = start.cli_target.as_ref().map(CliTarget::place).cloned();
        let (disk, platform) = (Arc::clone(&self.machine().disk), self.machine().platform);
        let start_relay = Arc::clone(&self.services.start_run_relay);
        let answer_home = start.cwd.clone();
        let prepare = move || -> std::io::Result<_> {
            let input = McpServerInput {
                url: &retrieval.url,
                token: &retrieval.token,
                place: place.as_ref(),
                directory: &directory,
            };
            let server = kangentic_mcp_server(&*disk, platform, input)?;
            let entry = CursorMcpEntry::for_server(&server);
            write_cursor_answer_workspace(&*disk, platform, &answer_home, entry)?;
            let mut env = RunVariables::from_iter([
                (KANGENTIC_MCP_URL_ENV.to_owned(), Some(retrieval.url)),
                (KANGENTIC_MCP_TOKEN_ENV.to_owned(), Some(retrieval.token)),
            ]);
            if let (KangenticMcpServer::Stdio { .. }, Some(place)) = (&server, &place) {
                let bridge = mcp_bridge_script_env(&directory, place, platform);
                env.extend(bridge.into_iter().map(|(name, value)| (name, Some(value))));
            }
            let start = |directory: &str, events: &str| start_relay(directory, events);
            Ok((
                env,
                start_run_mcp_relay(&directory, platform, Some(&server), start),
            ))
        };
        // The relay answers the run's bridge for as long as it lives.
        let (env, _relay) = blocking(prepare).await?;
        start.env = env;
        self.run_answer(prompt, start, options).await
    }

    async fn run_answer(
        &self,
        prompt: &str,
        mut start: CliStart,
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let place = start.cli_target.as_ref().map(CliTarget::place).cloned();
        let fixed = ["--trust", "--mode", "ask", "--output-format", "stream-json"];
        let streams = options
            .on_event
            .is_some()
            .then_some("--stream-partial-output");
        let searches = options.retrieval.is_some().then_some("--approve-mcps");
        let flags = fixed.into_iter().chain(streams).chain(searches);
        start.args = flags.map(str::to_owned).collect();
        start
            .args
            .extend(self.model_arguments(options.model.as_deref()));
        start.args.push("-p".to_owned());
        let chat = Arc::default();
        let run = RunCliPrintOptions {
            start,
            prompt: prompt.to_owned(),
            extract_raw: Some(Box::new(|stdout| Ok(extract_cursor_answer(stdout)?))),
            on_chunk: Some(follow_answer(Arc::clone(&chat), options.on_event)),
            output_budget: Some(ANSWER_STREAM_OUTPUT_BUDGET),
            ..RunCliPrintOptions::default()
        };
        let answer = run_cli_print_answer(&self.services.runs, run).await;
        let chat = lock(&chat).take();
        if let Some(chat) = filled(chat.as_deref()).map(str::to_owned) {
            let machine = self.machine().clone();
            blocking(move || remove_cursor_chat(&machine, &chat, place.as_ref())).await;
        }
        Ok(answer?)
    }

    const fn machine(&self) -> &Machine {
        &self.services.machine
    }
}

/// Tells the caller what happens in a run, and notes the chat it is.
fn follow_answer(chat: Arc<Mutex<Option<String>>>, mut on_event: Option<OnAnswerEvent>) -> OnChunk {
    let mut stream = StreamLines::default();
    let mut reducer = CursorAnswerReducer::default();
    Box::new(move |chunk| {
        stream.push(chunk, |line| {
            let mut chat = lock(&chat);
            if chat.is_none() {
                *chat = cursor_init_session_id(line);
            }
            drop(chat);
            if let Some(on_event) = &mut on_event
                && let Some(event) = reducer.read(line)
            {
                on_event(event);
            }
        });
    })
}

/// `fetchAboutUsage(launch)`: the model of `about`. A run that fails tells nothing.
async fn model_cursor_uses(
    models: &CursorModels,
    detector: &AgentDetector,
    detection: &DetectionServices,
    launch: Option<SessionLaunch>,
) -> Option<SessionUsageModel> {
    let launched = launch.filter(|launch| !launch.cli_path.is_empty());
    let (cli_path, target) = if let Some(launch) = launched {
        (launch.cli_path, launch.target)
    } else {
        let info = detector.detect(None, DetectOptions::default()).await;
        (info.path.clone().filter(|_| info.found)?, None)
    };
    let options = ExecOptions {
        timeout: Some(ABOUT_TIMEOUT),
        windows_hide: true,
        ..ExecOptions::default()
    };
    let arguments = ["about", "--format", "json"];
    let run = run_cli(detection, &cli_path, target.as_ref(), &arguments, options);
    let payload = parse_record(&run.await.ok()?.stdout)?;
    filled_text(&payload, "model").map(|name| models.model_shown_as(name))
}

/// `SessionAttachment`. Dropping it is its `dispose()`: what Cursor still answers is then not applied.
#[must_use = "dropping it ends the attachment"]
pub struct CursorAttachment {
    session_id: String,
    session_launches: SessionLaunches,
    apply_usage: Arc<Mutex<Option<ApplyUsage>>>,
}

impl Drop for CursorAttachment {
    fn drop(&mut self) {
        lock(&self.apply_usage).take();
        lock(&self.session_launches).remove(&self.session_id);
    }
}

impl FreshSessionAgent for CursorAdapter {
    type Failure = Infallible;

    fn supports_caller_session_id(&self) -> bool {
        false
    }

    fn can_create_session_id(&self) -> bool {
        true
    }

    /// A run that prints its events says its id first.
    fn reports_launch_session_id(&self, launch: &FreshLaunch) -> bool {
        let non_interactive = launch.non_interactive == Some(true);
        !keeps_session_screen(
            launch.permission_mode,
            non_interactive,
            launch.prompt.as_deref(),
        )
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<Infallible> {
        let detection = Arc::clone(&self.services.detection);
        Box::pin(async move { Ok(create_chat(&detection, request).await) })
    }
}

/// Why there is no chat.
#[derive(Debug, thiserror::Error)]
enum CreateChatError {
    #[error(transparent)]
    Target(#[from] WslFactsError),
    #[error(transparent)]
    Run(#[from] CliRunError),
}

async fn create_chat(
    detection: &DetectionServices,
    request: CreateSessionRequest,
) -> SessionIdCreation {
    static CHAT_ID_LINE: LazyLock<JsRegex> = LazyLock::new(|| {
        let source = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$";
        JsRegex::new(source, "im")
    });
    let printed = match run_create_chat(detection, request).await {
        Ok(printed) => printed,
        Err(error) => {
            tracing::warn!(
                "[cursor] create-chat failed; the session starts without a known id: {error}"
            );
            let was_killed = match error {
                CreateChatError::Run(CliRunError::Exec(ExecError::Failed(failure))) => {
                    failure.killed
                }
                CreateChatError::Run(CliRunError::Host(failure)) => failure.killed,
                _ => false,
            };
            return if was_killed {
                SessionIdCreation::Timeout {
                    agent_session_id: (),
                }
            } else {
                SessionIdCreation::Failed {
                    agent_session_id: (),
                }
            };
        }
    };
    if let Some(id) = CHAT_ID_LINE.group(&printed, 0) {
        return SessionIdCreation::Ok {
            agent_session_id: id.to_lowercase(),
        };
    }
    let start = first_units(js::trim(&printed), 200);
    tracing::warn!("[cursor] create-chat printed no chat id: {start}");
    SessionIdCreation::NoId {
        agent_session_id: (),
    }
}

async fn run_create_chat(
    detection: &DetectionServices,
    request: CreateSessionRequest,
) -> Result<String, CreateChatError> {
    let cli_path = request.cli_path;
    let target = match request.place.filter(CliPlace::is_ssh) {
        Some(place) => {
            let there = place.linux_cli_path().unwrap_or(&cli_path).to_owned();
            Some(CliTarget::new(place, there))
        }
        None => {
            detection
                .targets
                .resolve_cli_target(Some(&cli_path), true)
                .await?
        }
    };
    let options = ExecOptions {
        cwd: Some(request.working_directory),
        timeout: Some(CREATE_CHAT_TIMEOUT),
        windows_hide: true,
        ..ExecOptions::default()
    };
    let output = run_cli(
        detection,
        &cli_path,
        target.as_ref(),
        &["create-chat"],
        options,
    )
    .await?;
    Ok(output.stdout)
}

/// `parseVersion(raw)` of the detector. Other CLIs are called `agent` as well, and their versions start with a name.
#[must_use]
pub fn parse_cursor_version(raw: &str) -> Option<String> {
    static NAME: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^(?:cursor\s+)?agent\s*", "i"));
    let version = NAME.replace(raw, "");
    let version = js::trim(&version);
    version
        .starts_with(|first: char| first.is_ascii_digit())
        .then(|| version.to_owned())
}
