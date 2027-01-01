//! `grok-adapter.ts`, `detector.ts` and `status-parser.ts`: Grok, as the app sees any agent.

use std::sync::{Arc, LazyLock, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions,
};
use kangentic_agent_common::agent::cli::cli_print::{
    CliStart, OnChunk, PromptVia, RunCliPrintOptions,
};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, RunVariables, place_from_stored,
};
use kangentic_agent_common::agent::hooks::hook_utils::parse_bridge_event_line;
use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_agent_common::agent::prompt::answer_run_directory::answer_home_for_place;
use kangentic_agent_common::agent::prompt::auto_name::{
    build_summarize_prompt, run_cli_print_summarize,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::answer::{
    ANSWER_STREAM_OUTPUT_BUDGET, AnswerStreamReducer, StreamLines, extract_last_turn_answer,
    run_cli_print_answer,
};
use kangentic_agent_launch::conversation::{
    TranscriptPageRead, TranscriptPageReadRequest, TranscriptTailCache,
};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, kangentic_mcp_server, mcp_bridge_script_env,
    start_run_mcp_relay,
};
use kangentic_agent_launch::launch::{RemoteFileDeclaration, standard_unix_fallback_paths};
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::{BackgroundCommandSource, BackgroundCommandSupport};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCapabilities, AgentPermissionEntry, AnswerCapabilities, PermissionMode, SessionEvent,
    SessionUsageModel, SessionUsagePatch, StoredCliTarget, SubmissionContext, TranscriptToolCounts,
    TranscriptUsage,
};

use super::capabilities::GrokCapabilities;
use super::command::{GrokCommandError, build_grok_command, grok_environment};
use super::hooks::remove_grok_hooks_file;
use super::mcp_config::{GrokMcpBlock, remove_grok_mcp_config, write_grok_mcp_config};
use super::session_history::{GrokModels, GrokSessionReading};
use super::session_paths::{
    grok_agent_host_transcript_path, grok_chat_history_path, grok_session_directory,
    grok_transcript_read_path, grok_updates_path, locate_grok_transcript_file,
    locate_grok_updates_file,
};
use super::startup::identify_grok_user_setup_failure;
use super::stream::GrokTuiParser;
use super::submission::is_grok_command_submitted;
use super::transcript::{
    grok_transcript_tool_counts, grok_transcript_usage, parse_grok_transcript,
    parse_grok_transcript_window, read_grok_transcript_page,
};
use super::trust::GrokTrust;
use crate::cli::cli_output;
use crate::disk::remove_tree_when_free;
use crate::json::{parse_record, text};
use crate::text::filled;
use crate::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, Machine, OnAnswerEvent,
    ParsedTranscript, ParsedTranscriptWindow, Retrieval, SettingsChangeSpec, SpawnCommandOptions,
    TranscriptSource, blocking, lock,
};

/// What every run without a terminal is told not to do.
const READ_ONLY_FLAGS: [&str; 9] = [
    "--deny",
    "Write",
    "--deny",
    "Edit",
    "--deny",
    "Bash",
    "--no-subagents",
    "--disable-web-search",
    "--no-memory",
];

/// `parseGrokVersion(raw)`
#[must_use]
pub fn parse_grok_version(raw: &str) -> Option<String> {
    static VERSION: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^grok\s+(\d[\w.+-]*)", "i"));
    VERSION.group(js::trim(raw), 1).map(str::to_owned)
}

/// `grokInitSessionId(line)`: the session a run without a terminal is, by the line it starts with.
#[must_use]
pub fn grok_init_session_id(line: &str) -> Option<String> {
    let record = parse_record(line).filter(|_| line.contains("\"init\""))?;
    let is_init =
        text(&record, "type") == Some("system") && text(&record, "subtype") == Some("init");
    text(&record, "session_id")
        .filter(|_| is_init)
        .map(str::to_owned)
}

/// `removeGrokSession(cwd, sessionId, place)`: what a run without a terminal left behind.
fn remove_grok_session(machine: &Machine, cwd: &str, session_id: &str, place: Option<&CliPlace>) {
    static PLAIN_ID: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\w-]+$", ""));
    if PLAIN_ID.is_match(session_id) {
        let session = grok_session_directory(machine, cwd, session_id, place);
        remove_tree_when_free(&*machine.disk, &session);
    }
}

/// The app has one. Its functions that are not `async` read files and block.
pub struct GrokAdapter {
    services: AgentServices,
    detector: AgentDetector,
    trust: Arc<GrokTrust>,
    wiring_holds: SharedFolderHolds,
    /// Taken to start and to end a session, and to write the config of an answer. The original does each in one go, so
    /// the end of one session never takes out the files another is about to hold.
    folder_files: Arc<Mutex<()>>,
    models: Arc<GrokModels>,
    capabilities: GrokCapabilities,
    tails: TranscriptTailCache,
}

impl GrokAdapter {
    pub const NAME: &'static str = "grok";
    pub const DISPLAY_NAME: &'static str = "Grok Build";
    pub const REPORTS_COMPACTION: bool = true;
    pub const SESSION_TYPE: &'static str = "grok_agent";
    pub const PROCESS_NAMES: &'static [&'static str] = &["grok"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = true;
    /// `resumePromptDelivery` is `typed`.
    pub const TYPES_RESUME_PROMPT: bool = true;
    /// `kangenticMcp`
    pub const HAS_MCP_PER_SESSION: bool = true;
    pub const BACKGROUND_COMMANDS: BackgroundCommandSupport = BackgroundCommandSupport {
        source: BackgroundCommandSource::Hooks,
        launch_hint: false,
    };
    /// `hooksRunNode`. The original's hooks start its scripts with `node`, and the app looks for one because of it.
    /// The hooks here start the app's own program.
    pub const HOOKS_RUN_NODE: bool = false;
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "grok";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[".grok/trusted_folders.toml"],
        project: &[
            ".grok/config.toml",
            ".grok/hooks/kangentic.json",
            ".kangentic/grok-wsl-hook.sh",
        ],
        private: &[],
    };
    pub const TRANSCRIPT_HAS_TIMESTAMPS: bool = false;
    pub const SUBAGENT_SPAWN_TOOL_NAME: &'static str = "spawn_subagent";
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = false;
    /// `runtime.sessionHistory.isFullRewrite`
    pub const SESSION_HISTORY_IS_FULL_REWRITE: bool = false;
    /// `runtime.streamOutput.suppressesPtyFallback`
    pub const SUPPRESSES_PTY_FALLBACK: bool = false;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    /// It has no `detectIdle`.
    pub const ACTIVITY: ActivityDetection = ActivityDetection::HooksAndPty;
    /// `canVerifySlashSubmission()`
    pub const CAN_VERIFY_SLASH_SUBMISSION: bool = false;
    /// `canEscalateOnVerificationFailure()`
    pub const CAN_ESCALATE_ON_VERIFICATION_FAILURE: bool = false;
    pub const EXIT_SEQUENCE: &'static [&'static str] = &["\u{3}", "/quit\r"];

    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        let machine = &services.machine;
        let (disk, platform, home) = (&*machine.disk, machine.platform, &machine.home);
        let mut config = AgentDetectorConfig::new("grok", Arc::new(parse_grok_version));
        config.fallback_paths = standard_unix_fallback_paths(disk, platform, home, "grok");
        let program = if platform.is_windows() {
            "grok.exe"
        } else {
            "grok"
        };
        config
            .fallback_paths
            .push(platform.join(&[home, ".grok", "bin", program]));
        config.supports_wsl_cli = true;
        Self {
            detector: AgentDetector::new(config, Arc::clone(&services.detection)),
            trust: Arc::new(GrokTrust::new(machine.clone())),
            wiring_holds: SharedFolderHolds::new(platform),
            folder_files: Arc::default(),
            models: Arc::new(GrokModels::new(machine.clone())),
            capabilities: GrokCapabilities::default(),
            tails: TranscriptTailCache::default(),
            services,
        }
    }

    const fn machine(&self) -> &Machine {
        &self.services.machine
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Plan, "Plan Mode (read-only)"),
            (PermissionMode::Default, "Default (ask for approval)"),
            (PermissionMode::AcceptEdits, "Accept Edits"),
            (PermissionMode::Auto, "Auto (model decides when to ask)"),
            (PermissionMode::DontAsk, "Never Ask (auto-deny)"),
            (PermissionMode::BypassPermissions, "Dangerous Full Access"),
        ];
        let entry = |(mode, label): (PermissionMode, &str)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        };
        entries.map(entry).into()
    }

    #[must_use]
    pub fn answer_capabilities() -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: true,
            search: true,
            model: true,
            effort: true,
            default_effort: Some("low".to_owned()),
        }
    }

    #[must_use]
    pub fn identify_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
        identify_grok_user_setup_failure(final_output)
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

    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        let detection = &self.services.detection;
        self.capabilities
            .discover(self.machine(), detection, cli_path, force_refresh)
            .await
    }

    /// `probeAuth(cliPath)`: whether somebody is signed in. `None` when Grok does not say.
    pub async fn probe_auth(&self, cli_path: &str) -> Option<bool> {
        static SIGNED_OUT: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new("not authenticated", "i"));
        let target = self.resolve_target(cli_path).await.ok()?;
        let detection = &self.services.detection;
        let output = cli_output(detection, cli_path, target.as_ref(), &["models"], None).await;
        Some(!SIGNED_OUT.is_match(&output.ok()?))
    }

    /// `remoteTranscriptFiles(options)`: the files of a conversation on a host, to be read from there.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        let Some(place) = place_from_stored(cli_target).filter(CliPlace::is_ssh) else {
            return Vec::new();
        };
        [
            grok_agent_host_transcript_path,
            grok_chat_history_path,
            grok_updates_path,
        ]
        .map(|path_of| path_of(self.machine(), cwd, agent_session_id, Some(&place)))
        .into()
    }

    /// `ensureTrust(workingDirectory, place)`
    pub async fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) {
        let (trust, place) = (Arc::clone(&self.trust), place.cloned());
        let folder = working_directory.to_owned();
        blocking(move || trust.ensure_worktree(&folder, place.as_ref())).await;
    }

    /// `onWorktreeRemoved(worktreePath, place)`
    pub fn on_worktree_removed(&self, worktree: &str, place: Option<&CliPlace>) {
        self.trust.remove(worktree, place);
    }

    /// `onProjectRelocated(oldPath, newPath)`
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        self.trust.migrate_project(old_path, new_path);
    }

    /// `kangenticMcpBlockedReason(workingDirectory, place)`: why Grok would not load the app's tools in a folder.
    /// A host is not asked.
    #[must_use]
    pub fn kangentic_mcp_blocked_reason(
        &self,
        working_directory: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        if place.is_some_and(CliPlace::is_ssh) || self.trust.is_trusted(working_directory, place) {
            return None;
        }
        Some(t!(
            "{agentName} loads Kangentic's tools only in a folder you trusted in it. Trust {folderPath} in grok, then close Settings to retry.",
            agentName = Self::DISPLAY_NAME,
            folderPath = self.machine().platform.resolve(&[working_directory])
        ))
    }

    /// `buildCommand(options)`. It also writes the files Grok reads from the folder.
    ///
    /// # Errors
    /// When the script a Grok elsewhere reaches the app through cannot be written.
    pub fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, GrokCommandError> {
        let _folder_files = lock(&self.folder_files);
        let command = build_grok_command(&self.services, options)?;
        if options.writes_folder_files() {
            self.wiring_holds
                .retain(options.pty_session_id.as_deref(), &options.cwd);
        }
        Ok(command)
    }

    /// `interpolateTemplate(template, variables)`
    #[must_use]
    pub fn interpolate_template(template: &str, variables: &TemplateVars) -> String {
        interpolate_template(template, variables)
    }

    /// `buildEnv(options)`
    #[must_use]
    pub fn build_env(&self, options: &SpawnCommandOptions) -> Option<IndexMap<String, String>> {
        grok_environment(&self.services, options)
    }

    /// `removeHooks(directory, sessionId)`: takes the app's files out once no session of the folder needs them.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        let _folder_files = lock(&self.folder_files);
        let folder = self.wiring_holds.release(session_id, directory);
        if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
            let (disk, platform) = (&*self.machine().disk, self.machine().platform);
            remove_grok_hooks_file(disk, platform, &folder);
            remove_grok_mcp_config(disk, platform, &folder);
        }
    }

    /// `runtime.statusFile.parseEvent(line)`. `parseStatus` never answers, because Grok tells no usage there.
    #[must_use]
    pub fn parse_event(line: &str) -> Option<SessionEvent> {
        parse_bridge_event_line(line)
    }

    /// `runtime.sessionHistory.locate(options)`: waits up to a minute for the session's file.
    pub async fn locate_new_session_history(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: Option<&StoredCliTarget>,
    ) -> Option<String> {
        locate_grok_updates_file(self.machine(), agent_session_id, cwd, cli_target, None).await
    }

    /// `runtime.sessionHistory.parse(content, mode)`: what the lines added to that file say.
    #[must_use]
    pub fn parse_session_history(&self, content: &str) -> GrokSessionReading {
        self.models.parse_session_history(content)
    }

    /// `runtime.streamOutput.createParser()`
    #[must_use]
    pub fn create_stream_parser(&self) -> GrokTuiParser {
        GrokTuiParser::new(Arc::clone(&self.models))
    }

    /// `usageFromOutput(data)`
    #[must_use]
    pub fn usage_from_output(&self, data: &str) -> Option<SessionUsagePatch> {
        self.create_stream_parser().parse_telemetry(data)
    }

    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\u{1b}[?25l")
    }

    #[must_use]
    pub fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        locate_grok_transcript_file(self.machine(), cwd, agent_session_id, place)
    }

    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        let most = self.services.limits.parse_window_bytes;
        parse_grok_transcript(self.machine(), agent_session_id, cwd, place, most)
    }

    /// `parseTranscriptWindow(agentSessionId, cwd, startByte, maxBytes, attributedMessageIds, place)`
    #[must_use]
    pub fn parse_transcript_window(
        &self,
        agent_session_id: &str,
        cwd: &str,
        start_byte: u64,
        max_bytes: u64,
        place: Option<&CliPlace>,
    ) -> ParsedTranscriptWindow {
        let path = grok_transcript_read_path(self.machine(), cwd, agent_session_id, place);
        parse_grok_transcript_window(
            self.machine(),
            agent_session_id,
            &path,
            start_byte,
            max_bytes,
        )
    }

    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        cwd: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        let path = grok_transcript_read_path(self.machine(), cwd, agent_session_id, place);
        read_grok_transcript_page(self.machine(), agent_session_id, &path, request)
    }

    /// `transcriptUsage(input)`. A reported path is not used.
    #[must_use]
    pub fn transcript_usage(&self, source: TranscriptSource<'_>) -> Option<TranscriptUsage> {
        let (id, cwd) = filled(source.agent_session_id).zip(filled(source.cwd))?;
        grok_transcript_usage(self.machine(), id, cwd, source.place)
    }

    /// `transcriptToolCounts(input)`. A reported path is not used.
    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        source: TranscriptSource<'_>,
    ) -> Option<TranscriptToolCounts> {
        let (id, cwd) = filled(source.agent_session_id).zip(filled(source.cwd))?;
        grok_transcript_tool_counts(self.machine(), id, cwd, source.place)
    }

    /// `getSubmissionVerifier('command-injection')`: whether a typed text became a message. There is none for a
    /// paste.
    #[must_use]
    pub fn is_command_submitted(&self, context: &SubmissionContext) -> bool {
        is_grok_command_submitted(self.machine(), &self.tails, context)
    }

    /// What to type for settings the user changed. A value that is more than one plain word is not typed.
    #[must_use]
    pub fn injection_sequence(change: SettingsChangeSpec<'_>) -> Vec<String> {
        static ARGUMENT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\w.:/@+-]+$", ""));
        [
            ("/model", change.model, change.model_changed),
            ("/effort", change.effort, change.effort_changed),
        ]
        .into_iter()
        .filter_map(|(command, value, has_changed)| {
            let value = value.filter(|value| has_changed && ARGUMENT.is_match(value))?;
            Some(format!("{command} {value}"))
        })
        .collect()
    }

    #[must_use]
    pub fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.models.cached_display_name(model_id)
    }

    /// The model a command names, before the `--` that ends its options.
    #[must_use]
    pub fn configured_model_from_command(&self, command: &str) -> Option<SessionUsageModel> {
        static END_OF_OPTIONS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s--\s", ""));
        static MODEL: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r#"--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#, ""));
        let end = END_OF_OPTIONS.captures(command).and_then(|end| end.get(0));
        let options = end.map_or(command, |end| &command[..end.start()]);
        let named = MODEL.captures(options)?;
        let id = (1..=3).find_map(|group| named.get(group))?;
        let id = filled(Some(js::trim(id.as_str())))?;
        Some(SessionUsageModel {
            id: id.to_owned(),
            display_name: self.models.display_name(id),
            effort: None,
            reported_by_agent: None,
        })
    }

    async fn resolve_target(&self, cli_path: &str) -> Result<Option<CliTarget>, AnswerError> {
        let targets = &self.services.detection.targets;
        Ok(targets.resolve_cli_target(Some(cli_path), true).await?)
    }

    /// Removes the session of a run without a terminal.
    async fn forget_session(&self, cwd: String, session_id: String, place: Option<CliPlace>) {
        let machine = self.machine().clone();
        blocking(move || remove_grok_session(&machine, &cwd, &session_id, place.as_ref())).await;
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
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let cli_target = self.resolve_target(cli_path).await?;
        let place = cli_target.as_ref().map(CliTarget::place).cloned();
        let session_id = uuid::Uuid::new_v4().to_string();
        let mut args = ["--output-format", "plain"].map(str::to_owned).to_vec();
        args.extend(READ_ONLY_FLAGS.map(str::to_owned));
        args.extend(model_arguments(&options));
        args.extend(["-s", session_id.as_str(), "-p"].map(str::to_owned));
        let run = RunCliPrintOptions {
            start: CliStart {
                cli_path: cli_path.to_owned(),
                args,
                cwd: cwd.to_owned(),
                cli_target,
                ..CliStart::default()
            },
            prompt: build_summarize_prompt(prompt),
            prompt_via: PromptVia::Argument,
            ..RunCliPrintOptions::default()
        };
        let name = run_cli_print_summarize(&self.services.runs, run).await;
        self.forget_session(cwd.to_owned(), session_id, place).await;
        Ok(name?)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`: one question, asked without a terminal. The run is
    /// always in the app's own folder for answers, or in the copy of it where the CLI is.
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
        let Some(retrieval) = options.retrieval.clone() else {
            if place.is_some() {
                let disk = Arc::clone(&self.machine().disk);
                blocking(move || disk.create_directories(&answer_home)).await?;
            }
            return self.run_answer(prompt, start, options).await;
        };
        let run_directory = options.run_directory.clone();
        // A run elsewhere needs a folder of its own for the bridge to the app's server.
        // Kept from the original: an empty folder gets one too, but the prompt still goes to the empty one.
        if place.is_some() && filled(run_directory.as_deref()).is_none() {
            let answers = &self.services.answers;
            let run = |directory: String| {
                self.search_and_answer(prompt, start, options, retrieval, directory)
            };
            return answers.with_answer_run_directory(run).await;
        }
        let directory = run_directory.unwrap_or(answer_home);
        self.search_and_answer(prompt, start, options, retrieval, directory)
            .await
    }

    /// Runs with the app's search, from a folder of the run.
    async fn search_and_answer(
        &self,
        prompt: &str,
        mut start: CliStart,
        options: AnswerOptions,
        retrieval: Retrieval,
        directory: String,
    ) -> Result<String, AnswerError> {
        let place = start.cli_target.as_ref().map(CliTarget::place).cloned();
        let (disk, platform) = (Arc::clone(&self.machine().disk), self.machine().platform);
        let (trust, start_relay) = (
            Arc::clone(&self.trust),
            Arc::clone(&self.services.start_run_relay),
        );
        let folder_files = Arc::clone(&self.folder_files);
        let answer_home = start.cwd.clone();
        let prepare = move || -> std::io::Result<_> {
            let input = McpServerInput {
                url: &retrieval.url,
                token: &retrieval.token,
                place: place.as_ref(),
                directory: &directory,
            };
            let server = kangentic_mcp_server(&*disk, platform, input)?;
            // Grok loads the servers of a folder only where it is trusted.
            trust.ensure_folder(&answer_home, place.as_ref());
            let writing = lock(&folder_files);
            write_grok_mcp_config(
                &*disk,
                platform,
                &answer_home,
                GrokMcpBlock::for_server(&server),
            );
            drop(writing);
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
        let cwd = start.cwd.clone();
        let streams = options
            .on_event
            .is_some()
            .then_some("--include-partial-messages");
        let flags = ["--output-format", "streaming-messages-json"];
        let flags = flags.into_iter().chain(streams).chain(READ_ONLY_FLAGS);
        start.args = flags.map(str::to_owned).collect();
        start.args.extend(model_arguments(&options));
        let session = Arc::default();
        let run = RunCliPrintOptions {
            start,
            prompt: prompt.to_owned(),
            prompt_via: PromptVia::File {
                flag: "--prompt-file".to_owned(),
                directory: Some(options.run_directory.unwrap_or_else(|| cwd.clone())),
            },
            extract_raw: Some(Box::new(|stdout| Ok(extract_last_turn_answer(stdout)?))),
            on_chunk: Some(follow_answer(Arc::clone(&session), options.on_event)),
            output_budget: Some(ANSWER_STREAM_OUTPUT_BUDGET),
            ..RunCliPrintOptions::default()
        };
        let answer = run_cli_print_answer(&self.services.runs, run).await;
        let session = lock(&session).take();
        if let Some(session) = session {
            self.forget_session(cwd, session, place).await;
        }
        Ok(answer?)
    }
}

fn model_arguments(options: &AnswerOptions) -> Vec<String> {
    let model = filled(options.model.as_deref()).map(|model| ["--model", model]);
    let effort = filled(options.effort.as_deref()).map(|effort| ["--reasoning-effort", effort]);
    let words = model.into_iter().chain(effort).flatten();
    words.map(str::to_owned).collect()
}

/// Tells the caller what happens in a run, and notes the session it is.
fn follow_answer(
    session: Arc<Mutex<Option<String>>>,
    mut on_event: Option<OnAnswerEvent>,
) -> OnChunk {
    let mut stream = StreamLines::default();
    let mut reducer = AnswerStreamReducer::default();
    Box::new(move |chunk| {
        stream.push(chunk, |line| {
            let mut session = lock(&session);
            if session.is_none() {
                *session = grok_init_session_id(line);
            }
            drop(session);
            if let Some(on_event) = &mut on_event {
                reducer.read(line).into_iter().for_each(on_event);
            }
        });
    })
}
