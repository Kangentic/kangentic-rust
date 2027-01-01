//! `gemini-adapter.ts`, `detector.ts` and `status-parser.ts`: Gemini, as the app sees any agent.

use std::sync::{Arc, LazyLock, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions,
};
use kangentic_agent_common::agent::cli::cli_print::{CliStart, OnChunk, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, is_plain_id_name, place_from_stored, to_stored_cli_target,
};
use kangentic_agent_common::agent::hooks::hook_utils::parse_bridge_event_line;
use kangentic_agent_common::agent::prompt::auto_name::{build_summarize_prompt, title_from_answer};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::answer::{
    ANSWER_STREAM_OUTPUT_BUDGET, StreamLines, run_cli_print_answer,
};
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::git_exclude::SettingsTrackingLedger;
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_agent_launch::launch::{RemoteFileDeclaration, standard_unix_fallback_paths};
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_domain::agent::{BackgroundCommandSource, BackgroundCommandSupport};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCapabilities, AgentPermissionEntry, AnswerCapabilities, Number, PermissionMode,
    RemoteTranscriptSearch, SessionEvent, SessionUsageModel, StoredCliTarget, TranscriptToolCounts,
    TranscriptUsage,
};
use serde_json::Value;

use super::answer_stream::{extract_gemini_answer, gemini_answer_events, remove_gemini_chat};
use super::capabilities::discover_gemini_capabilities;
use super::command::{GeminiCommandError, Launch, gemini_environment};
use super::conversation_gone::prove_gemini_conversation_gone;
use super::hooks::remove_gemini_hooks;
use super::model_name::{gemini_model_display_name, model_from_gemini_command};
use super::session_history::{ChatFileSearch, GeminiSessions, gemini_host_chat_search};
use super::startup::identify_gemini_user_setup_failure;
use super::subagents::{parse_gemini_subagent_usage, stat_gemini_subagent_transcripts};
use super::transcript::{
    locate_gemini_transcript_file, parse_gemini_transcript, parse_gemini_transcript_window,
    read_gemini_transcript_page, resolve_gemini_transcript_file,
};
use super::transcript_usage::GeminiUsageCursors;
use super::trust::GeminiTrust;
use crate::adapter::window_without_source;
use crate::json::{members_of, parse};
use crate::text::filled;
use crate::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, Machine, OnAnswerEvent,
    ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow, SessionIdSearch,
    SettingsChangeSpec, SpawnCommandOptions, SubagentTranscriptSignature, TranscriptSource,
    blocking, lock,
};

/// How often a new session's chat file is looked for. Gemini writes it with the first message.
const SPAWN_LOCATE_ATTEMPTS: u32 = 60;

/// The app has one. Its functions that are not `async` read files and block.
pub struct GeminiAdapter {
    services: AgentServices,
    detector: AgentDetector,
    trust: Arc<GeminiTrust>,
    tracking: SettingsTrackingLedger,
    hook_holds: SharedFolderHolds,
    /// Taken to start and to end a session. The original does either in one go, so the end of one never takes out the
    /// hooks another is about to hold.
    folder_files: Mutex<()>,
    sessions: GeminiSessions,
    usage: GeminiUsageCursors,
}

impl GeminiAdapter {
    pub const NAME: &'static str = "gemini";
    pub const DISPLAY_NAME: &'static str = "Gemini CLI";
    pub const REPORTS_COMPACTION: bool = true;
    pub const SESSION_TYPE: &'static str = "gemini_agent";
    pub const PROCESS_NAMES: &'static [&'static str] = &["gemini", "@google/gemini-cli"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = true;
    /// `resumePromptDelivery` is `command-line`.
    pub const TYPES_RESUME_PROMPT: bool = false;
    /// `kangenticMcp`
    pub const HAS_MCP_PER_SESSION: bool = true;
    pub const BACKGROUND_COMMANDS: BackgroundCommandSupport = BackgroundCommandSupport {
        source: BackgroundCommandSource::Hooks,
        launch_hint: true,
    };
    /// `hooksRunNode`. The original's hooks start its scripts with `node`, and the app looks for one because of it.
    /// The hooks here start the app's own program.
    pub const HOOKS_RUN_NODE: bool = false;
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "gemini";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[".gemini/trustedFolders.json"],
        project: &[".gemini/settings.json", ".kangentic/gemini-wsl-hook.sh"],
        private: &[],
    };
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    pub const PASTED_IMAGE_NATIVE_EXTENSIONS: &'static [&'static str] =
        &["png", "jpg", "jpeg", "gif"];
    pub const SUPPORTS_READABLE_DIRECTORIES: bool = true;
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = false;
    /// `runtime.sessionHistory.isFullRewrite`
    pub const SESSION_HISTORY_IS_FULL_REWRITE: bool = true;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    pub const ACTIVITY: ActivityDetection = ActivityDetection::HooksAndPty;
    pub const EXIT_SEQUENCE: &'static [&'static str] = &["\u{3}", "/quit\r"];

    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        let machine = &services.machine;
        let parse_version = |raw: &str| filled(Some(js::trim(raw))).map(str::to_owned);
        let mut config = AgentDetectorConfig::new("gemini", Arc::new(parse_version));
        config.fallback_paths =
            standard_unix_fallback_paths(&*machine.disk, machine.platform, &machine.home, "gemini");
        config.supports_wsl_cli = true;
        let detection = &services.detection;
        Self {
            detector: AgentDetector::new(config, Arc::clone(detection)),
            trust: Arc::new(GeminiTrust::new(machine.clone())),
            tracking: SettingsTrackingLedger::new(
                Arc::clone(&detection.off_main),
                Arc::clone(&machine.disk),
                machine.platform,
                ".gemini",
            ),
            hook_holds: SharedFolderHolds::new(machine.platform),
            folder_files: Mutex::default(),
            sessions: GeminiSessions::new(machine.clone()),
            usage: GeminiUsageCursors::new(),
            services,
        }
    }

    const fn machine(&self) -> &Machine {
        &self.services.machine
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Plan, "Plan (Read-Only Research)"),
            (PermissionMode::Default, "Default (Confirm Actions)"),
            (
                PermissionMode::AcceptEdits,
                "Auto Edit (Auto-Approve Edits)",
            ),
            (PermissionMode::BypassPermissions, "YOLO (Auto-Approve All)"),
        ];
        let entry = |(mode, label): (PermissionMode, &str)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        };
        entries.map(entry).into()
    }

    /// `fileChangeTools`
    #[must_use]
    pub fn file_change_tools() -> Vec<FileChangeTool> {
        let tool = |tool: &str| FileChangeTool {
            tool: tool.to_owned(),
            path_field: "file_path".to_owned(),
        };
        ["write_file", "replace"].map(tool).into()
    }

    #[must_use]
    pub const fn answer_capabilities() -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: true,
            search: false,
            model: true,
            effort: false,
            default_effort: None,
        }
    }

    #[must_use]
    pub fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        identify_gemini_user_setup_failure(self.machine(), final_output)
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

    pub async fn discover_capabilities(&self, cli_path: &str) -> AgentCapabilities {
        discover_gemini_capabilities(self.machine(), &self.services.detection, cli_path).await
    }

    /// `remoteTranscriptFiles(options)`: the conversation on a host, to be read from there.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<RemoteTranscriptSearch> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh);
        let place = place.filter(|_| is_plain_id_name(agent_session_id));
        let search = place
            .map(|place| gemini_host_chat_search(self.machine(), agent_session_id, cwd, &place));
        search.into_iter().collect()
    }

    /// `ensureTrust(workingDirectory, place)`: readies a folder for a launch.
    pub async fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) {
        let (trust, folder, owned_place) = (
            Arc::clone(&self.trust),
            working_directory.to_owned(),
            place.cloned(),
        );
        blocking(move || trust.ensure(&folder, owned_place.as_ref())).await;
        if !place.is_some_and(CliPlace::is_ssh) {
            self.tracking.refresh(working_directory).await;
        }
    }

    /// `onWorktreeRemoved(worktreePath, place)`
    pub fn on_worktree_removed(&self, worktree: &str, place: Option<&CliPlace>) {
        self.trust.remove(worktree, place);
    }

    /// `onProjectRelocated(oldPath, newPath)`
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        self.trust.migrate_project(old_path, new_path);
    }

    /// `buildCommand(options)`. It also writes the folder's settings.
    ///
    /// # Errors
    /// When they cannot be written, or the user's own hold a hook that is not in Gemini's shape.
    pub fn build_command(
        &self,
        options: &SpawnCommandOptions,
    ) -> Result<String, GeminiCommandError> {
        let _folder_files = lock(&self.folder_files);
        let launch = Launch {
            services: &self.services,
            tracking: &self.tracking,
            options,
        };
        let command = launch.build()?;
        if options.writes_folder_files() {
            self.hook_holds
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
        gemini_environment(&self.services, options)
    }

    /// `removeHooks(directory, sessionId)`: takes the hooks out once no session of the folder needs them.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        let _folder_files = lock(&self.folder_files);
        let folder = self.hook_holds.release(session_id, directory);
        if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
            let machine = self.machine();
            remove_gemini_hooks(
                &*machine.disk,
                machine.platform,
                &self.services.hook,
                &folder,
            );
        }
    }

    /// `runtime.statusFile.parseEvent(line)`. `parseStatus` never answers, because Gemini tells no usage there.
    #[must_use]
    pub fn parse_event(line: &str) -> Option<SessionEvent> {
        parse_bridge_event_line(line)
    }

    /// `runtime.activity.detectIdle(data)`: whether the screen shows the box of an empty prompt.
    #[must_use]
    pub fn detect_idle(data: &str) -> bool {
        static CONTROL: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"\x1b\[[0-9;?]*[a-zA-Z]", "g"));
        static TITLE: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"\x1b\][^\x07\x1b]*[\x07\x1b]", "g"));
        static BOX_END: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new("\u{2570}[\u{2500}]+\u{256f}", ""));
        let shown = TITLE.replace_all(&CONTROL.replace_all(data, ""), "");
        BOX_END.is_match(&shown) || shown.contains("I'm ready.")
    }

    /// `runtime.sessionId.fromHook(hookContext)`
    #[must_use]
    pub fn session_id_from_hook(hook_context: &str) -> Option<String> {
        let context = parse(hook_context).filter(|context| !context.is_null());
        let Some(context) = context else {
            tracing::warn!("[gemini] Failed to parse SessionStart hookContext");
            return None;
        };
        let given = |key| context.get(key).filter(|id: &&Value| !id.is_null());
        let session_id = given("session_id").or_else(|| given("sessionId"));
        let session_id = filled(session_id.and_then(Value::as_str));
        if let Some(session_id) = session_id {
            let start = js::first_units(session_id, 16);
            tracing::info!("[gemini] Captured session ID from hook: {start}...");
        } else {
            let keys: Vec<String> = members_of(&context)
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            let keys = keys.join(", ");
            tracing::warn!("[gemini] SessionStart hookContext missing session_id. Keys: {keys}");
        }
        session_id.map(str::to_owned)
    }

    /// `runtime.sessionId.fromOutput(data)`
    #[must_use]
    pub fn session_id_from_output(data: &str) -> Option<String> {
        const ID: &str = "([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})";
        static RESUME: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(&format!(r"gemini\s+--resume\s+'?{ID}'?"), ""));
        static HEADER: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(&format!(r"Session ID:\s+{ID}"), ""));
        let found = RESUME.group(data, 1).or_else(|| HEADER.group(data, 1));
        found.map(str::to_owned)
    }

    /// `runtime.sessionId.fromFilesystem(options)`
    pub async fn session_id_from_filesystem(&self, search: &SessionIdSearch) -> Option<String> {
        self.sessions.capture_session_id(search).await
    }

    /// `runtime.sessionHistory.locate(options)`
    pub async fn locate_new_session_history(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: Option<StoredCliTarget>,
    ) -> Option<String> {
        let search = ChatFileSearch {
            agent_session_id: agent_session_id.to_owned(),
            cwd: cwd.to_owned(),
            cli_target,
            max_attempts: Some(SPAWN_LOCATE_ATTEMPTS),
        };
        self.sessions.locate(&search).await
    }

    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\u{1b}[?25l")
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place, reportedPath)`: waits up to five seconds for the file,
    /// but not for one on a host.
    pub async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> Option<String> {
        if let Some(place) = place.filter(|place| place.is_ssh()) {
            let (machine, place) = (self.machine().clone(), place.clone());
            let (id, cwd) = (agent_session_id.to_owned(), cwd.to_owned());
            let reported = reported_path.map(str::to_owned);
            let resolve = move || {
                resolve_gemini_transcript_file(
                    &machine,
                    &id,
                    &cwd,
                    Some(&place),
                    reported.as_deref(),
                )
            };
            return blocking(resolve).await;
        }
        let search = ChatFileSearch {
            agent_session_id: agent_session_id.to_owned(),
            cwd: cwd.to_owned(),
            cli_target: place.map(to_stored_cli_target),
            max_attempts: None,
        };
        self.sessions.locate(&search).await
    }

    fn resolve(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> Option<String> {
        resolve_gemini_transcript_file(self.machine(), agent_session_id, cwd, place, reported_path)
    }

    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> ParsedTranscript {
        let source_path = self.resolve(agent_session_id, cwd, place, reported_path);
        let entries = source_path.as_deref().map(|path| {
            let most = self.services.limits.parse_window_bytes;
            parse_gemini_transcript(self.machine(), agent_session_id, path, most)
        });
        ParsedTranscript {
            entries: entries.unwrap_or_default(),
            source_path,
        }
    }

    /// `parseTranscriptWindow(agentSessionId, cwd, startByte, maxBytes, attributedMessageIds, place, reportedPath)`
    #[must_use]
    pub fn parse_transcript_window(
        &self,
        agent_session_id: &str,
        cwd: &str,
        start_byte: u64,
        max_bytes: u64,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> ParsedTranscriptWindow {
        match self.resolve(agent_session_id, cwd, place, reported_path) {
            Some(path) => parse_gemini_transcript_window(
                self.machine(),
                agent_session_id,
                &path,
                start_byte,
                max_bytes,
                self.services.limits.parse_window_bytes,
            ),
            None => window_without_source(start_byte),
        }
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
        let path = self.resolve(agent_session_id, cwd, place, reported_path);
        read_gemini_transcript_page(self.machine(), agent_session_id, path.as_deref(), request)
    }

    /// `proveConversationGone(params)`
    #[must_use]
    pub fn prove_conversation_gone(
        &self,
        agent_session_id: &str,
        reported_paths: &[String],
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> bool {
        prove_gemini_conversation_gone(self.machine(), agent_session_id, reported_paths, cwd, place)
    }

    #[must_use]
    pub fn stat_subagent_transcripts(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> Option<SubagentTranscriptSignature> {
        stat_gemini_subagent_transcripts(
            self.machine(),
            agent_session_id,
            cwd,
            place,
            reported_path,
        )
    }

    #[must_use]
    pub fn parse_subagent_usage(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> ParsedSubagentUsage {
        parse_gemini_subagent_usage(self.machine(), agent_session_id, cwd, place, reported_path)
    }

    /// `geminiRunTranscriptPath(input)`. A reported path is taken as it is, but on a host it is looked at.
    fn transcript_path_of(&self, source: TranscriptSource<'_>) -> Option<String> {
        let place = source.place;
        let session = filled(source.agent_session_id).zip(filled(source.cwd));
        if let Some((id, cwd)) = session.filter(|_| place.is_some_and(CliPlace::is_ssh)) {
            return self.resolve(id, cwd, place, source.transcript_path);
        }
        if let Some(path) = filled(source.transcript_path) {
            return Some(path.to_owned());
        }
        let (id, cwd) = session?;
        locate_gemini_transcript_file(self.machine(), id, cwd, place)
    }

    #[must_use]
    pub fn transcript_usage(&self, source: TranscriptSource<'_>) -> Option<TranscriptUsage> {
        let path = self.transcript_path_of(source)?;
        self.usage.usage(self.machine(), &path)
    }

    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        source: TranscriptSource<'_>,
        window: CallWindow,
    ) -> Option<TranscriptToolCounts> {
        let path = self.transcript_path_of(source)?;
        self.usage.tool_counts(self.machine(), &path, window)
    }

    #[must_use]
    pub fn transcript_tool_result_tokens(
        &self,
        source: TranscriptSource<'_>,
        window: CallWindow,
    ) -> Option<IndexMap<String, Number>> {
        let path = self.transcript_path_of(source)?;
        self.usage.tool_result_tokens(self.machine(), &path, window)
    }

    /// The model a command names.
    #[must_use]
    pub fn configured_model_from_command(command: &str) -> Option<SessionUsageModel> {
        let id = model_from_gemini_command(command)?;
        Some(SessionUsageModel {
            display_name: gemini_model_display_name(&id).unwrap_or_else(|| id.clone()),
            id,
            effort: None,
            reported_by_agent: None,
        })
    }

    #[must_use]
    pub fn model_display_name(model_id: &str) -> Option<String> {
        gemini_model_display_name(model_id)
    }

    /// What to type for settings the user changed. Gemini has no effort.
    #[must_use]
    pub fn injection_sequence(change: SettingsChangeSpec<'_>) -> Vec<String> {
        let model = filled(change.model).filter(|_| change.model_changed);
        model
            .map(|model| format!("/model set {model}"))
            .into_iter()
            .collect()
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
        let options = AnswerOptions {
            on_event: None,
            ..options
        };
        let prompt = build_summarize_prompt(prompt);
        let answer = self
            .answer_from_context(&prompt, cli_path, cwd, options)
            .await?;
        Ok(title_from_answer(&answer)?)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`: one question, asked without a terminal.
    ///
    /// Kept from the original: a folder for the run is not used, and what the run cost is not told.
    ///
    /// # Errors
    /// When the run cannot be started, or gives no answer.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let session_id = uuid::Uuid::new_v4().to_string();
        let targets = &self.services.detection.targets;
        let cli_target = targets.resolve_cli_target(Some(cli_path), true).await?;
        let place = cli_target.as_ref().map(CliTarget::place).cloned();
        let mut args = [
            "--skip-trust",
            "--output-format",
            "stream-json",
            "--approval-mode",
            "plan",
            "--session-id",
            &session_id,
        ]
        .map(str::to_owned)
        .to_vec();
        if let Some(model) = filled(options.model.as_deref()) {
            args.extend(["--model".to_owned(), model.to_owned()]);
        }
        let run = RunCliPrintOptions {
            start: CliStart {
                cli_path: cli_path.to_owned(),
                args,
                cwd: cwd.to_owned(),
                cli_target,
                ..CliStart::default()
            },
            prompt: prompt.to_owned(),
            extract_raw: Some(Box::new(|stdout| Ok(extract_gemini_answer(stdout)?))),
            on_chunk: options.on_event.map(forward_events),
            output_budget: Some(ANSWER_STREAM_OUTPUT_BUDGET),
            ..RunCliPrintOptions::default()
        };
        let answer = run_cli_print_answer(&self.services.runs, run).await;
        let (machine, cwd) = (self.machine().clone(), cwd.to_owned());
        blocking(move || remove_gemini_chat(&machine, &cwd, &session_id, place.as_ref())).await;
        Ok(answer?)
    }
}

/// Tells the caller what happens in the run, from the text as it is printed.
fn forward_events(mut on_event: OnAnswerEvent) -> OnChunk {
    let mut stream = StreamLines::default();
    Box::new(move |chunk| {
        stream.push(chunk, |line| {
            gemini_answer_events(line)
                .into_iter()
                .for_each(&mut on_event)
        });
    })
}
