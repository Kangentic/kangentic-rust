//! `kilo-adapter.ts`: how the app starts Kilo, and what it knows of the sessions it started.
//!
//! What the original answers with nothing is not here: Kilo asks for no trust, leaves no hooks to remove, checks no
//! submission and takes no change of settings while it runs. What it says of a terminal that ended is in
//! [`describe_kilo_startup_failure`] and [`kilo_names_missing_conversation`], and what a status file holds in
//! `parse_open_code_status`. The lines of its events are read by [`parse_kilo_event`] and [`parse_kilo_session_start`],
//! and `interpolateTemplate` is `kangentic_agent_launch::prompt::interpolate_template`.
//!
//! [`parse_kilo_event`]: super::parse_kilo_event
//! [`parse_kilo_session_start`]: super::parse_kilo_session_start
//! [`describe_kilo_startup_failure`]: super::describe_kilo_startup_failure
//! [`kilo_names_missing_conversation`]: super::kilo_names_missing_conversation

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{AgentDetector, AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_print::{CliStart, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::prompt::auto_name::{build_summarize_prompt, title_from_answer};
use kangentic_agent_launch::answer::{
    ANSWER_STREAM_OUTPUT_BUDGET, StreamLines, run_cli_print_answer,
};
use kangentic_agent_launch::conversation::{
    MAX_PARSE_SOURCE_BYTES, TranscriptPageRead, TranscriptPageReadRequest, cap_to_newest_entries,
};
use kangentic_agent_launch::hooks::{
    FileChangeTool, KangenticMcpServer, McpServerInput, kangentic_mcp_server, start_run_mcp_relay,
};
use kangentic_agent_launch::launch::FreshLaunch;
use kangentic_agent_opencode::opencode::*;
use kangentic_agent_opencode::spawn::{
    AdapterServices, AgentRunError, AnswerOptions, ParsedTranscript,
};
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, AgentExecutionServer,
    AgentLiveTelemetryUnsupported, AgentPermissionEntry, AgentRemoteExecutionInfo,
    AgentRemoteExecutionInfoAuthKind, AgentRemoteExecutionInfoWorkingDirectoryScope,
    AnswerCapabilities, Number, PermissionMode, RemoteServerStatus, ResolvedExecutionTarget,
    SessionIdCreation, SessionIdHookLoadEvidence, SessionIdStoreEvidence,
    TranscriptPageUnavailableReason, TranscriptToolCounts, TranscriptUsage,
};
use serde_json::{Map, Value, json};
use tokio::task::spawn_blocking;

use super::command::{
    KiloCommandError, KiloEnvironment, build_kilo_command, build_kilo_env, kangentic_tool_allow,
    kilo_environment,
};
use super::detector::kilo_detector;
use super::paths::KiloPaths;
use super::remote::{
    abandon_kilo_server_session, create_kilo_server_session, kilo_server_target, probe_kilo_server,
};
use super::session_id::is_kilo_session_id;
use crate::{ConfiguredModel, ExitStep, SpawnCommandOptions, filled};
use crate::{going_on, held, json_object};

const REMOTE_MODE_CAVEAT: &str = "The server is the authority for providers, models, and MCP tools in remote mode. The Kangentic MCP server and the activity-tracking plugin are not available for remote Kilo CLI sessions, since the server read its config when it started. Leave the username empty to use the server default, kilo.";

/// `kiloAnswerArgs(model)`
#[must_use]
pub fn kilo_answer_args(model: Option<&str>) -> Vec<String> {
    let mut args = vec!["run", "--agent", "plan", "--format", "json", "--pure"];
    if let Some(model) = filled(model.map(js::trim)) {
        args.extend(["--model", model]);
    }
    args.into_iter().map(str::to_owned).collect()
}

/// `kiloAnswerEnv(server)`
#[must_use]
pub fn kilo_answer_env(server: Option<&KangenticMcpServer>) -> IndexMap<String, String> {
    let mut config = Map::new();
    if let Some(server) = server {
        let entry = open_code_kangentic_mcp_entry(server);
        config.insert("mcp".to_owned(), json!({ "kangentic": entry }));
        config.insert("agent".to_owned(), kangentic_tool_allow().into());
    }
    kilo_environment(config)
}

/// `KiloAdapter`. The app has one. Its functions that are not `async` read files and block.
pub struct KiloAdapter {
    services: AdapterServices,
    store: Arc<OpenCodeStore>,
    detector: Arc<AgentDetector>,
    discovery: OpenCodeDiscovery,
    models: OpenCodeModelInventoryCache,
    /// The folders whose session runs on a server, in the order they were started.
    remote_targets: Mutex<IndexMap<String, ResolvedExecutionTarget>>,
    /// Why a folder's server made no session, until its command is built.
    remote_failures: Mutex<HashMap<String, String>>,
}

impl fmt::Debug for KiloAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("KiloAdapter")
            .finish_non_exhaustive()
    }
}

impl KiloAdapter {
    pub const NAME: &'static str = "kilo";
    pub const DISPLAY_NAME: &'static str = "Kilo CLI";
    pub const REPORTS_COMPACTION: bool = true;
    pub const SESSION_TYPE: &'static str = "kilo_agent";
    pub const PROCESS_NAMES: [&'static str; 1] = ["kilo"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = false;
    pub const RESUME_PROMPT_DELIVERY: &'static str = "typed";
    pub const CAPTURES_INTERACTIVE_SESSION_ID: bool = true;
    pub const KANGENTIC_MCP: AgentDetectionInfoKangenticMcp =
        AgentDetectionInfoKangenticMcp::PerSession;
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    pub const RESTORES_PERMISSION_MODE_ON_RESUME: bool = true;
    pub const STATED_PERMISSION_MODE_WINS_ON_RESUME: bool = true;
    pub const SUPPORTS_READ_ONLY_LAUNCH: bool = true;
    pub const PASTED_IMAGE_NATIVE_EXTENSIONS: [&'static str; 4] = ["png", "jpg", "jpeg", "gif"];
    pub const PROVES_CONVERSATION_GONE_WITHOUT_REPORTED_PATH: bool = true;
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    pub const SUBAGENT_SPAWN_TOOL: &'static str = OPENCODE_V1_SUBAGENT_TOOL;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    /// `runtime.activity.kind`
    pub const ACTIVITY: &'static str = "hooks_and_pty";
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = true;
    /// `runtime.sessionId.followsSessionStartMoves`
    pub const FOLLOWS_SESSION_START_MOVES: bool = true;
    /// `runtime.sessionId.conversationStartsAtFirstPrompt`
    pub const CONVERSATION_STARTS_AT_FIRST_PROMPT: bool = true;
    /// `canVerifySlashSubmission()`
    pub const CAN_VERIFY_SLASH_SUBMISSION: bool = false;
    /// `getExitSequence()`
    pub const EXIT_SEQUENCE: [ExitStep; 5] = [
        ExitStep::Keys("\x03"),
        ExitStep::Wait(Duration::from_millis(800)),
        ExitStep::Keys("\x03"),
        ExitStep::Wait(Duration::from_millis(300)),
        ExitStep::Keys("\x03"),
    ];
    pub const ANSWER_CAPABILITIES: AnswerCapabilities = AnswerCapabilities {
        streaming: true,
        search: true,
        model: true,
        effort: false,
        default_effort: None,
    };

    /// It looks for the folders of nvm, so it blocks.
    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        let detector = kilo_detector(Arc::clone(&services.detection), &services.home);
        Self {
            store: Arc::new(OpenCodeStore::new(
                services.store.clone(),
                services.platform,
            )),
            detector: Arc::new(detector),
            discovery: OpenCodeDiscovery::new(services.clone()),
            models: OpenCodeModelInventoryCache::default(),
            remote_targets: Mutex::default(),
            remote_failures: Mutex::default(),
            services,
        }
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entry = |(mode, label): (PermissionMode, &str)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        };
        let entries = [
            (PermissionMode::Plan, "Plan"),
            (PermissionMode::Default, "Default Agent"),
            (PermissionMode::AcceptEdits, "Code"),
            (PermissionMode::BypassPermissions, "Code (Auto-approve)"),
        ];
        entries.map(entry).into()
    }

    /// `fileChangeTools`
    #[must_use]
    pub fn file_change_tools() -> Vec<FileChangeTool> {
        OpenCodeAdapter::file_change_tools()
    }

    /// `liveTelemetryUnsupported`, in the language of the app.
    #[must_use]
    pub fn live_telemetry_unsupported() -> AgentLiveTelemetryUnsupported {
        AgentLiveTelemetryUnsupported {
            unavailable_label: t!("Telemetry: TUI only"),
            unavailable_title: t!(
                "A local Kilo CLI session reports telemetry once its first turn starts. A remote one never does.\nThe TUI shows the model, context and cost."
            ),
        }
    }

    /// `remoteExecution.info`
    #[must_use]
    pub fn remote_execution_info() -> AgentRemoteExecutionInfo {
        AgentRemoteExecutionInfo {
            url_placeholder: "http://10.0.0.5:4096".to_owned(),
            auth_kind: AgentRemoteExecutionInfoAuthKind::Basic,
            working_directory_scope: AgentRemoteExecutionInfoWorkingDirectoryScope::PerInvocation,
            remote_mode_caveat: Some(REMOTE_MODE_CAVEAT.to_owned()),
        }
    }

    /// `runtime.sessionId.fromHook(hookContext)`
    #[must_use]
    pub fn session_id_from_hook(hook_context: &str) -> Option<String> {
        let context = json_object(hook_context)?;
        let named = ["sessionID", "session_id"]
            .into_iter()
            .find_map(|name| context.get(name).filter(|id| !id.is_null()))?;
        let session_id = named.as_str().filter(|id| is_kilo_session_id(id));
        session_id.map(str::to_owned)
    }

    /// `detectFirstOutput(data)`
    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\x1b[?25l")
    }

    fn paths(&self) -> KiloPaths {
        let environment = (self.services.environment)();
        KiloPaths::new(&environment, self.services.platform, &self.services.home)
    }

    fn database(&self) -> String {
        self.paths().database
    }

    fn is_remote(&self, cwd: &str) -> bool {
        held(&self.remote_targets).contains_key(cwd)
    }

    /// `remoteExecution.probeServer(server)`
    pub async fn probe_server(&self, server: &AgentExecutionServer) -> RemoteServerStatus {
        probe_kilo_server(&*self.services.http, server).await
    }

    /// `remoteExecution.knownTargets()`
    #[must_use]
    pub fn known_targets(&self) -> Vec<(String, ResolvedExecutionTarget)> {
        let targets = held(&self.remote_targets);
        targets
            .iter()
            .map(|(cwd, target)| (cwd.clone(), target.clone()))
            .collect()
    }

    /// `remoteExecution.adoptTargets(targets)`
    pub fn adopt_targets(
        &self,
        targets: impl IntoIterator<Item = (String, ResolvedExecutionTarget)>,
    ) {
        *held(&self.remote_targets) = targets.into_iter().collect();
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
        self.models.mark_stale();
    }

    /// `createSessionId(...)`: only a server is asked for one, before its session is opened.
    pub async fn create_session_id(
        &self,
        working_directory: &str,
        execution_target: Option<&ResolvedExecutionTarget>,
        launch: Option<&FreshLaunch>,
    ) -> SessionIdCreation {
        let Some(target) = execution_target else {
            return SessionIdCreation::NotAsked {
                agent_session_id: (),
            };
        };
        let created = create_kilo_server_session(&*self.services.http, target, launch).await;
        let mut failures = held(&self.remote_failures);
        match created {
            Ok(agent_session_id) => {
                failures.remove(working_directory);
                SessionIdCreation::Ok { agent_session_id }
            }
            Err(failure) => {
                failures.insert(working_directory.to_owned(), failure);
                SessionIdCreation::Failed {
                    agent_session_id: (),
                }
            }
        }
    }

    /// `abandonFreshSession(sessionId, executionTarget)`. It does not wait for the server. Has to be called inside a
    /// tokio runtime.
    pub fn abandon_fresh_session(
        &self,
        session_id: &str,
        execution_target: &ResolvedExecutionTarget,
    ) {
        let http = Arc::clone(&self.services.http);
        let (target, session_id) = (execution_target.clone(), session_id.to_owned());
        tokio::spawn(
            async move { abandon_kilo_server_session(&*http, &target, &session_id).await },
        );
    }

    /// `probeAuth(cliPath)`: `true` with a login. Without one it is not known, because Kilo's own gateway needs none.
    #[must_use]
    pub fn probe_auth(&self) -> Option<bool> {
        let logins = self.services.disk.read_text(&self.paths().logins).ok()?;
        let logins: Map<String, Value> = serde_json::from_str(&logins).ok()?;
        (!logins.is_empty()).then_some(true)
    }

    /// `buildCommand(options)`. It also notes where the session runs.
    ///
    /// # Errors
    /// When the session is on a server that made none for it.
    pub fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, KiloCommandError> {
        let version = self.detector.cached_version(Some(&options.agent_path));
        let failure = held(&self.remote_failures).get(&options.cwd).cloned();
        let failure = failure.as_deref();
        // A refusal leaves what is known of the folder as it was.
        let command =
            build_kilo_command(options, version.as_deref(), failure, self.services.platform)?;
        held(&self.remote_failures).remove(&options.cwd);
        let mut targets = held(&self.remote_targets);
        match &options.execution_target {
            Some(target) => targets.insert(options.cwd.clone(), target.clone()),
            None => targets.shift_remove(&options.cwd),
        };
        Ok(command)
    }

    /// `buildEnv(options)`
    #[must_use]
    pub fn build_env(&self, options: &SpawnCommandOptions) -> Option<IndexMap<String, String>> {
        let place = KiloEnvironment {
            disk: &*self.services.disk,
            platform: self.services.platform,
            plugins: &self.services.plugins,
        };
        build_kilo_env(options, place)
    }

    /// `runtime.sessionId.fromFilesystem(options)`: waits for the session Kilo makes for itself. `should_continue` is
    /// asked after each wait whether the id is still wanted.
    pub async fn session_id_from_filesystem(
        &self,
        spawned_at_ms: i64,
        cwd: &str,
        should_continue: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Option<String> {
        if self.is_remote(cwd) {
            return None;
        }
        let detector = Arc::clone(&self.detector);
        let capture = SessionIdCapture {
            spawned_at_ms,
            cwd: cwd.to_owned(),
            store: OpenCodeSessionStore {
                db_path: self.database(),
                log_tag: "kilo",
                verified_against: "Kilo CLI 7.8.40",
            },
            max_attempts: None,
            agent_version: Arc::new(move || detector.cached_version(None)),
            should_continue,
        };
        Arc::clone(&self.store).capture_session_id(capture).await
    }

    /// `runtime.sessionId.storeEvidence(options)`
    #[must_use]
    pub fn session_id_store_evidence(
        &self,
        cwd: &str,
        spawned_at_ms: Option<i64>,
        claimed_session_ids: &HashSet<String>,
    ) -> SessionIdStoreEvidence {
        if self.is_remote(cwd) {
            return SessionIdStoreEvidence::Unknown;
        }
        self.store
            .store_evidence(&self.database(), cwd, spawned_at_ms, claimed_session_ids)
    }

    /// `runtime.sessionId.hookLoadEvidence(options)`
    #[must_use]
    pub fn session_id_hook_load_evidence(
        &self,
        cwd: &str,
        spawned_at_ms: Option<i64>,
        events_output_path: Option<&str>,
    ) -> SessionIdHookLoadEvidence {
        let Some(events_output_path) = filled(events_output_path).filter(|_| !self.is_remote(cwd))
        else {
            return SessionIdHookLoadEvidence::Unknown;
        };
        read_plugin_load_evidence(
            &*self.services.disk,
            self.services.platform,
            events_output_path,
            spawned_at_ms,
            LOAD_MARKER_CLOCK_SLACK_MS,
        )
    }

    /// `proveConversationGone(params)`: only when the database was read and has no row for it.
    #[must_use]
    pub fn prove_conversation_gone(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> bool {
        if place.is_some() || self.is_remote(cwd) {
            return false;
        }
        let presence = self
            .store
            .session_row_presence(&self.database(), agent_session_id);
        presence == Some(SessionRowPresence::Absent)
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd)`
    #[must_use]
    pub fn locate_session_history_file(&self, agent_session_id: &str, cwd: &str) -> Option<String> {
        if self.is_remote(cwd) {
            return None;
        }
        self.store.locate(&self.database(), agent_session_id)
    }

    /// `parseTranscript(agentSessionId, cwd)`
    pub async fn parse_transcript(&self, agent_session_id: &str, cwd: &str) -> ParsedTranscript {
        let target = held(&self.remote_targets).get(cwd).cloned();
        if let Some(target) = target {
            let server = kilo_server_target(&target);
            let http = &*self.services.http;
            let messages = fetch_open_code_session_messages(http, &server, agent_session_id).await;
            let now = Number::new(self.services.detection.clock.now_ms() as f64);
            let entries = map_open_code_remote_entries(&messages, now);
            return ParsedTranscript {
                entries: cap_to_newest_entries(entries, MAX_PARSE_SOURCE_BYTES),
                source_path: Some(format!("{}/session/{agent_session_id}/message", target.url)),
                total_position: None,
            };
        }
        let (store, database) = (Arc::clone(&self.store), self.database());
        let agent_session_id = agent_session_id.to_owned();
        let read = spawn_blocking(move || {
            let tail = store.tail(&database, &agent_session_id, MAX_PARSE_SOURCE_BYTES);
            ParsedTranscript {
                entries: tail.entries,
                source_path: Some(database),
                total_position: Some(Number::new(tail.total_position as f64)),
            }
        });
        read.await.unwrap_or_default()
    }

    /// `localSessionId(input)`: only for a session of this computer.
    fn local_session_id<'a>(&self, input: &OpenCodeTranscriptInput<'a>) -> Option<&'a str> {
        let agent_session_id = filled(input.agent_session_id).filter(|_| input.place.is_none())?;
        let is_remote = filled(input.cwd).is_some_and(|cwd| self.is_remote(cwd));
        (!is_remote).then_some(agent_session_id)
    }

    fn local_session_of<'a>(&self, agent_session_id: &'a str, cwd: &str) -> Option<&'a str> {
        let is_remote = !cwd.is_empty() && self.is_remote(cwd);
        filled(Some(agent_session_id)).filter(|_| !is_remote)
    }

    /// `transcriptUsage(input)`
    #[must_use]
    pub fn transcript_usage(&self, input: &OpenCodeTranscriptInput<'_>) -> Option<TranscriptUsage> {
        let agent_session_id = self.local_session_id(input)?;
        self.store
            .transcript_usage(&self.database(), agent_session_id)
    }

    /// `transcriptToolCounts(input)`
    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        input: &OpenCodeTranscriptInput<'_>,
    ) -> Option<TranscriptToolCounts> {
        let agent_session_id = self.local_session_id(input)?;
        self.store
            .tool_counts(&self.database(), agent_session_id, input.window)
    }

    /// `transcriptToolResultTokens(input)`
    #[must_use]
    pub fn transcript_tool_result_tokens(
        &self,
        input: &OpenCodeTranscriptInput<'_>,
    ) -> Option<IndexMap<String, Number>> {
        let agent_session_id = self.local_session_id(input)?;
        self.store
            .tool_result_tokens(&self.database(), agent_session_id, input.window)
    }

    /// `statSubagentTranscripts(agentSessionId, cwd)`
    #[must_use]
    pub fn subagent_signature(
        &self,
        agent_session_id: &str,
        cwd: &str,
    ) -> Option<SubagentTranscriptSignature> {
        let agent_session_id = self.local_session_of(agent_session_id, cwd)?;
        self.store
            .subagent_signature(&self.database(), agent_session_id)
    }

    /// `parseSubagentUsage(agentSessionId, cwd)`: whole and empty for a session on a server.
    #[must_use]
    pub fn subagent_usage(&self, agent_session_id: &str, cwd: &str) -> ParsedSubagentUsage {
        let source_path = self.database();
        match self.local_session_of(agent_session_id, cwd) {
            Some(agent_session_id) => self.store.subagent_usage(&source_path, agent_session_id),
            None => ParsedSubagentUsage {
                directory_present: false,
                complete: true,
                source_path,
                turns: Vec::new(),
                spawn_links: Vec::new(),
            },
        }
    }

    /// `parseTranscriptWindow(agentSessionId, cwd, startByte, maxBytes)`
    #[must_use]
    pub fn parse_transcript_window(
        &self,
        agent_session_id: &str,
        cwd: &str,
        start_byte: u64,
        max_bytes: u64,
    ) -> OpenCodeParsedWindow {
        let Some(agent_session_id) = self.local_session_of(agent_session_id, cwd) else {
            let window = OpenCodeTranscriptWindow {
                entries: Vec::new(),
                next_byte_offset: start_byte,
                total_bytes: 0,
                first_byte_offset: start_byte,
                end_byte: start_byte,
            };
            return OpenCodeParsedWindow {
                window,
                source_path: None,
            };
        };
        let database = self.database();
        OpenCodeParsedWindow {
            window: self
                .store
                .window(&database, agent_session_id, start_byte, max_bytes),
            source_path: Some(database),
        }
    }

    /// `readTranscriptPage(agentSessionId, cwd, request)`
    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        cwd: &str,
        request: &TranscriptPageReadRequest,
    ) -> TranscriptPageRead {
        if self.is_remote(cwd) {
            return TranscriptPageRead::Unavailable(
                TranscriptPageUnavailableReason::UnsupportedAgent,
            );
        }
        self.store.page(&self.database(), agent_session_id, request)
    }

    /// `discoverCapabilities(cliPath, forceRefresh)`: waits for the models only when it is forced to.
    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        let capabilities = self.discovery.capabilities(cli_path, None).await;
        if capabilities.supports_model_override != Some(true) {
            return capabilities;
        }
        let read_models = || {
            let (discovery, cli_path) = (self.discovery.clone(), cli_path.to_owned());
            async move { discovery.models(&cli_path, None).await }
        };
        let inventory = self
            .models
            .inventory_for(cli_path, force_refresh, read_models);
        match inventory.await {
            Some(inventory) => AgentCapabilities {
                models: Some(inventory.models.clone()),
                model_display_names: Some(inventory.display_names.clone()),
                ..capabilities
            },
            None => capabilities,
        }
    }

    /// `onCapabilitiesChanged(listener)`. There is one at a time.
    pub fn on_capabilities_changed(&self, listener: Arc<dyn Fn() + Send + Sync>) {
        self.models.on_changed(listener);
    }

    /// `configuredModelFromCommand(command)`
    #[must_use]
    pub fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        let id = open_code_model_from_command(command)?;
        let display_name = self.model_display_name(&id).unwrap_or_else(|| id.clone());
        Some(ConfiguredModel { id, display_name })
    }

    /// `modelDisplayName(modelId)`
    #[must_use]
    pub fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.models.display_name(model_id)
    }

    /// `summarize(prompt, cliPath, cwd, options)`: a title for a task. Of the options it reads the run's folder.
    ///
    /// # Errors
    /// When the run gave no title.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        run_directory: Option<&str>,
    ) -> Result<String, AgentRunError> {
        let options = AnswerOptions {
            run_directory,
            ..AnswerOptions::default()
        };
        let prompt = build_summarize_prompt(prompt);
        let answer = self.answer_from_context(prompt, cli_path, cwd, model, options);
        Ok(title_from_answer(&answer.await?)?)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`: one run, whose session is deleted afterwards. A Kilo
    /// takes no effort.
    ///
    /// # Errors
    /// When the run gave no answer.
    pub async fn answer_from_context(
        &self,
        prompt: String,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        options: AnswerOptions<'_>,
    ) -> Result<String, AgentRunError> {
        let platform = self.services.platform;
        // As in the original, an empty folder stands: only a missing one is the run's own.
        let directory = options.run_directory.unwrap_or(cwd);
        let server = match options.retrieval {
            Some(retrieval) => {
                let input = McpServerInput {
                    url: retrieval.url,
                    token: retrieval.token,
                    place: None,
                    directory,
                };
                Some(kangentic_mcp_server(&*self.services.disk, platform, input)?)
            }
            None => None,
        };
        let relay = start_run_mcp_relay(
            directory,
            platform,
            server.as_ref(),
            |directory, events_path| (self.services.start_hook_inbox)(directory, events_path),
        );
        let variables = |environment: IndexMap<String, String>| {
            let given = environment.into_iter();
            given.map(|(name, value)| (name, Some(value))).collect()
        };
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            args: kilo_answer_args(model),
            cwd: cwd.to_owned(),
            env: variables(kilo_answer_env(server.as_ref())),
            cli_target: None,
        };
        let session_id: Arc<Mutex<Option<String>>> = Arc::default();
        let seen = Arc::clone(&session_id);
        let mut on_event = options.on_event;
        let mut lines = StreamLines::default();
        let on_chunk = move |chunk: &str| {
            lines.push(chunk, |line| {
                let mut seen = held(&seen);
                if seen.is_none() {
                    *seen = open_code_session_id(line);
                }
                drop(seen);
                if let (Some(on_event), Some(event)) =
                    (&mut on_event, open_code_answer_events(line))
                {
                    on_event(event);
                }
            });
        };
        let run = RunCliPrintOptions {
            start: start.clone(),
            prompt,
            extract_raw: Some(Box::new(|stdout| Ok(extract_open_code_answer(stdout)?))),
            output_budget: Some(ANSWER_STREAM_OUTPUT_BUDGET),
            on_chunk: Some(Box::new(on_chunk)),
            ..RunCliPrintOptions::default()
        };
        let runs = Arc::clone(&self.services.runs);
        // Kilo goes on when the caller stops waiting, and what follows it does too.
        let answer = going_on(async move {
            let answer = run_cli_print_answer(&runs, run).await;
            drop(relay);
            let session_id = held(&session_id).take().filter(|id| is_kilo_session_id(id));
            if let Some(session_id) = session_id {
                let delete = CliStart {
                    args: vec!["session".to_owned(), "delete".to_owned(), session_id],
                    env: variables(kilo_environment(Map::new())),
                    ..start
                };
                // The answer counts, also when its session stays.
                let _ = runs.start_cli_cleanup(&delete);
            }
            answer
        });
        Ok(answer.await?)
    }

    /// `onProjectRelocated(oldPath, newPath)`
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        let (access, platform) = (&self.services.store, self.services.platform);
        migrate_open_code_project_data(access, platform, old_path, new_path, &self.database());
    }
}
