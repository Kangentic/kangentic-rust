//! `antigravity-adapter.ts` and `detector.ts`: how the app starts agy, and reads what it did.

use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions,
};
use kangentic_agent_common::agent::cli::cli_print::{CliStart, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliRunError, CliTarget, RunVariables, parse_wsl_cli_path, place_from_stored,
};
use kangentic_agent_common::agent::prompt::answer_session::AnswerSession;
use kangentic_agent_common::agent::prompt::answer_session::stdin_json_session::{
    StdinJsonSessionOptions, open_stdin_json_session,
};
use kangentic_agent_common::agent::prompt::auto_name::{
    build_summarize_prompt, clean_summarize_output,
};
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_launch::answer::{
    ANSWER_STREAM_OUTPUT_BUDGET, ANSWER_TIMEOUT_MS, StreamLines, run_cli_print_answer,
};
use kangentic_agent_launch::conversation::{
    MAX_PARSE_SOURCE_BYTES, TranscriptPageRead, TranscriptPageReadRequest, TranscriptTailCache,
};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_agent_launch::launch::{
    DiscoveryWarmup, RemoteFileDeclaration, SPAWN_DISCOVERY_SETTLE, standard_unix_fallback_paths,
};
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_i18n::t;
use kangentic_shared_types::{
    AgentCapabilities, AgentLiveTelemetryUnsupported, AgentPermissionEntry, AnswerCapabilities,
    PermissionMode, SessionIdHookLoadEvidence, SessionIdLoginEvidence, SessionIdStoreEvidence,
    StoredCliTarget, TranscriptToolCounts,
};
use tokio::task::spawn_blocking;

use super::answer::{
    answer_args, answer_events, is_result_line, remove_conversation, stream_conversation_id,
    stream_response, stream_usage, user_message,
};
use super::capabilities::AntigravityCapabilities;
use super::command::{AGY_SESSION_SETTINGS_FILE, CommandError, CommandLines, Launch, build_env};
use super::data_paths::AntigravityData;
use super::hooks::{HookLoadQuestion, hook_load_evidence, remove_hooks};
use super::print::run_print;
use super::store::{StoreQuestion, StoreReader};
use super::transcript::{parse_transcript_file, read_transcript_page, tool_counts, was_submitted};
use super::trust::AntigravityTrust;
use crate::js;
use crate::spawn::{
    AdapterServices, AgentRunError, AnswerOptions, ParsedTranscript, SpawnOptions, full,
};

const MCP_CONFIG: &str = ".agents/plugins/kangentic/mcp_config.json";
/// agy makes the file of a conversation a while after it names the conversation.
const TRANSCRIPT_LOOKS: usize = 10;
const TRANSCRIPT_LOOK_EVERY: Duration = Duration::from_millis(500);

/// Why no answer session opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenAnswerError {
    #[error("The WSL distro facts for {0} are not read yet")]
    DistroNotRead(String),
    #[error(transparent)]
    Run(#[from] CliRunError),
}

/// `AntigravityDetector`
fn detector(services: &AdapterServices) -> AgentDetector {
    let parse_version = Arc::new(|raw: &str| {
        let version = js::trim(raw);
        version
            .starts_with(|first: char| first.is_ascii_digit())
            .then(|| version.to_owned())
    });
    let platform = services.platform;
    let fallback_paths = if platform.is_windows() {
        let environment = (services.environment)();
        let local_app_data = full(variable(&environment, "LOCALAPPDATA", platform));
        let program = |folder| platform.join(&[folder, "agy", "bin", "agy.exe"]);
        local_app_data.map(program).into_iter().collect()
    } else {
        standard_unix_fallback_paths(&*services.disk, platform, &services.home, "agy")
    };
    let config = AgentDetectorConfig {
        fallback_paths,
        supports_wsl_cli: true,
        ..AgentDetectorConfig::new("agy", parse_version)
    };
    AgentDetector::new(config, Arc::clone(&services.detection))
}

/// The conversation a run of the app's own made, once agy names it.
#[derive(Clone, Default)]
struct NamedConversation(Arc<Mutex<Option<String>>>);

impl NamedConversation {
    fn read_line(&self, line: &str) {
        let mut named = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if named.is_none() {
            *named = stream_conversation_id(line);
        }
    }

    fn id(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// `AntigravityAdapter`. The app has one. Its functions that are not `async` read files and block.
pub struct AntigravityAdapter {
    services: AdapterServices,
    capabilities: AntigravityCapabilities,
    detector: AgentDetector,
    discovery_warmup: DiscoveryWarmup,
    trust: Arc<AntigravityTrust>,
    commands: CommandLines,
    hook_holds: SharedFolderHolds,
    /// Held while a folder's shared files change. The original does each change in one go, and two sessions of a
    /// folder can start and end at once.
    folder_files: Mutex<()>,
    submitted: TranscriptTailCache,
}

impl AntigravityAdapter {
    pub const NAME: &'static str = "antigravity";
    pub const DISPLAY_NAME: &'static str = "Antigravity CLI";
    pub const SESSION_TYPE: &'static str = "antigravity_agent";
    /// `true` in the original, whose hooks are scripts for the user's node. Here they start this app's own program.
    pub const HOOKS_RUN_NODE: bool = false;
    pub const PROCESS_NAMES: &'static [&'static str] = &["agy"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = false;
    pub const RESUME_PROMPT_DELIVERY: &'static str = "command-line";
    pub const CAPTURES_INTERACTIVE_SESSION_ID: bool = true;
    pub const KANGENTIC_MCP: &'static str = "per-session";
    pub const KANGENTIC_MCP_MISSES_FIRST_TURN: bool = true;
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "agy";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[".gemini/antigravity-cli/settings.json"],
        project: &[
            ".agents/hooks.json",
            ".kangentic/agy-wsl-hook.sh",
            ".agents/plugins/kangentic/plugin.json",
            MCP_CONFIG,
        ],
        private: &[MCP_CONFIG],
    };
    /// `remoteSessionFiles()`
    pub const REMOTE_SESSION_FILES: &'static [&'static str] = &[AGY_SESSION_SETTINGS_FILE];
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    pub const REPORTS_RATE_LIMITS: bool = true;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    /// `runtime.idlePromptEndsOpenTurn`
    pub const IDLE_PROMPT_ENDS_OPEN_TURN: bool = true;
    /// `runtime.activity.kind`
    pub const ACTIVITY: &'static str = "hooks_and_pty";
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = true;
    /// `runtime.sessionId.conversationStartsAtFirstPrompt`
    pub const CONVERSATION_STARTS_AT_FIRST_PROMPT: bool = true;
    pub const EXIT_SEQUENCE: [&'static str; 2] = ["\x03", "\x03"];
    pub const CAN_VERIFY_SLASH_SUBMISSION: bool = false;
    pub const CAN_ESCALATE_ON_VERIFICATION_FAILURE: bool = false;

    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        let off_main = Arc::clone(&services.detection.off_main);
        let trust = AntigravityTrust::new(
            Arc::clone(&services.disk),
            services.platform,
            services.home.clone(),
        );
        Self {
            capabilities: AntigravityCapabilities::new(
                off_main,
                Arc::clone(&services.targets),
                services.platform,
            ),
            detector: detector(&services),
            discovery_warmup: DiscoveryWarmup::new(),
            trust: Arc::new(trust),
            commands: CommandLines::new(),
            hook_holds: SharedFolderHolds::new(services.platform),
            folder_files: Mutex::default(),
            submitted: TranscriptTailCache::default(),
            services,
        }
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Plan, "Plan (Read-Only Research)"),
            (PermissionMode::Default, "Default (Saved Agent Mode)"),
            (
                PermissionMode::AcceptEdits,
                "Accept Edits (Auto-Approve Edits)",
            ),
            (PermissionMode::Auto, "Auto (Sandbox + Review)"),
            (
                PermissionMode::BypassPermissions,
                "Skip Permissions (Auto-Approve All)",
            ),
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
            path_field: "TargetFile".to_owned(),
        };
        [
            "write_to_file",
            "replace_file_content",
            "multi_replace_file_content",
        ]
        .map(tool)
        .into()
    }

    /// `answerCapabilities`
    #[must_use]
    pub fn answer_capabilities() -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: true,
            search: false,
            model: true,
            effort: true,
            default_effort: Some("low".to_owned()),
        }
    }

    /// `liveTelemetryUnsupported`, in the app's language.
    #[must_use]
    pub fn live_telemetry_unsupported() -> AgentLiveTelemetryUnsupported {
        AgentLiveTelemetryUnsupported {
            unavailable_label: t!("Telemetry: TUI only"),
            unavailable_title: t!(
                "This Antigravity session has not reported live telemetry to Kangentic.\nOlder agy versions cannot; the agy TUI footer shows the active\nmodel and effort."
            ),
        }
    }

    #[must_use]
    pub const fn detect_first_output(data: &str) -> bool {
        !data.is_empty()
    }

    #[must_use]
    pub fn interpolate_template(template: &str, variables: &TemplateVars) -> String {
        interpolate_template(template, variables)
    }

    fn data(&self, place: Option<&CliPlace>) -> AntigravityData {
        AntigravityData::new(self.services.platform, &self.services.home, place)
    }

    /// `remoteTranscriptFiles(options)`: the files of a conversation to fetch from its host.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh);
        let transcript = place.map(|place| self.data(Some(&place)).transcript(agent_session_id));
        transcript.into_iter().collect()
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

    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        self.capabilities.discover(cli_path, force_refresh).await
    }

    /// What agy was asked about itself.
    #[must_use]
    pub const fn capabilities(&self) -> &AntigravityCapabilities {
        &self.capabilities
    }

    /// `ensureTrust(workingDirectory, place)`: readies a folder for a launch, and waits a while for what an agy
    /// says about itself, because the command depends on it.
    pub async fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) {
        let (trust, folder, place) = (
            Arc::clone(&self.trust),
            working_directory.to_owned(),
            place.cloned(),
        );
        if let Err(error) = spawn_blocking(move || trust.ensure(&folder, place.as_ref())).await {
            tracing::error!("[antigravity] Failed to pre-approve workspace trust: {error}");
        }
        let discover = |cli_path: &str| {
            let (capabilities, cli_path) = (self.capabilities.clone(), cli_path.to_owned());
            async move { Ok::<_, Infallible>(capabilities.discover(&cli_path, false).await) }
        };
        let paths = self.detector.live_found_paths();
        self.discovery_warmup
            .settle(&paths, discover, SPAWN_DISCOVERY_SETTLE)
            .await;
    }

    /// `onWorktreeRemoved(worktreePath, place)`
    pub fn on_worktree_removed(&self, worktree: &str, place: Option<&CliPlace>) {
        self.trust.remove(worktree, place);
    }

    /// `onProjectRelocated(oldPath, newPath)`
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        self.trust.migrate_project(old_path, new_path);
    }

    /// `buildCommand(options)`. It also writes the folder's hooks, its plugin and the session's settings.
    ///
    /// # Errors
    /// When the session's folder for an agy elsewhere cannot be made, or the user's own hooks file has an entry
    /// that is not in agy's shape. The original throws at both.
    pub fn build_command(&self, options: &SpawnOptions<'_>) -> Result<String, CommandError> {
        let _folder_files = self
            .folder_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let launch = Launch {
            services: &self.services,
            capabilities: &self.capabilities,
            trust: &self.trust,
            options,
        };
        let command = self.commands.build(&launch)?;
        if full(options.events_output_path).is_some() || options.mcp_server().is_some() {
            self.hook_holds.retain(options.pty_session_id, options.cwd);
        }
        Ok(command)
    }

    /// `buildEnv(options)`
    #[must_use]
    pub fn build_env(options: &SpawnOptions<'_>) -> Option<IndexMap<String, String>> {
        build_env(options)
    }

    /// `removeHooks(directory, sessionId)`: takes the hooks out once no session of the folder needs them.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        let _folder_files = self
            .folder_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let folder = self.hook_holds.release(session_id, directory);
        if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
            let services = &self.services;
            remove_hooks(&*services.disk, services.platform, &services.hook, &folder);
        }
    }

    fn existing_transcript(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let path = self.data(place).transcript(agent_session_id);
        self.services.disk.exists(&path).then_some(path)
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place)`: waits up to five seconds for the file, but not for
    /// one on a host.
    pub async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let path = self.data(place).transcript(agent_session_id);
        let exists = || {
            let (disk, path) = (Arc::clone(&self.services.disk), path.clone());
            async move {
                spawn_blocking(move || disk.exists(&path))
                    .await
                    .unwrap_or_default()
            }
        };
        if place.is_some_and(CliPlace::is_ssh) {
            return exists().await.then_some(path);
        }
        for _ in 0..TRANSCRIPT_LOOKS {
            if exists().await {
                return Some(path);
            }
            tokio::time::sleep(TRANSCRIPT_LOOK_EVERY).await;
        }
        None
    }

    /// `parseTranscript(agentSessionId, cwd, place)`
    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        let path = self.existing_transcript(agent_session_id, place);
        path.map_or_else(ParsedTranscript::default, |path| {
            parse_transcript_file(
                &*self.services.disk,
                &path,
                Some(agent_session_id),
                MAX_PARSE_SOURCE_BYTES,
            )
        })
    }

    /// `readTranscriptPage(agentSessionId, cwd, request, place)`
    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        let path = self.data(place).transcript(agent_session_id);
        let now_ms = || self.services.detection.clock.now_ms();
        read_transcript_page(
            &*self.services.disk,
            &now_ms,
            agent_session_id,
            &path,
            request,
        )
    }

    /// `transcriptToolCounts(input)`
    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        transcript_path: Option<&str>,
        agent_session_id: Option<&str>,
        place: Option<&CliPlace>,
    ) -> Option<TranscriptToolCounts> {
        let named = |id| self.data(place).transcript(id);
        let path = transcript_path
            .map(str::to_owned)
            .or_else(|| full(agent_session_id).map(named))?;
        if path.is_empty() || !self.services.disk.exists(&path) {
            return None;
        }
        let parsed =
            parse_transcript_file(&*self.services.disk, &path, None, MAX_PARSE_SOURCE_BYTES);
        tool_counts(&parsed.entries)
    }

    /// `getSubmissionVerifier('command-injection')`: whether agy took a text that was typed for the user.
    #[must_use]
    pub fn was_submitted(
        &self,
        agent_session_id: Option<&str>,
        cli_target: Option<&StoredCliTarget>,
        text: &str,
        sent_at_ms: f64,
    ) -> bool {
        let Some(agent_session_id) = full(agent_session_id) else {
            return false;
        };
        let place = cli_target.and_then(place_from_stored);
        let path = self.data(place.as_ref()).transcript(agent_session_id);
        was_submitted(
            &self.submitted,
            &*self.services.disk,
            &path,
            text,
            sent_at_ms,
        )
    }

    /// `runtime.sessionId.storeEvidence(options)`
    #[must_use]
    pub fn store_evidence(&self, question: &StoreQuestion<'_>) -> SessionIdStoreEvidence {
        let reader = StoreReader {
            files: &*self.services.disk,
            birth_time: &self.services.birth_time,
            platform: self.services.platform,
            home: &self.services.home,
        };
        reader.evidence(question)
    }

    /// `runtime.sessionId.loginEvidence(options)`
    pub async fn login_evidence(
        &self,
        cli_path: Option<&str>,
        cli_target: Option<&StoredCliTarget>,
    ) -> SessionIdLoginEvidence {
        self.capabilities.login_evidence(cli_path, cli_target).await
    }

    /// `runtime.sessionId.hookLoadEvidence(options)`
    #[must_use]
    pub fn hook_load_evidence(&self, question: &HookLoadQuestion<'_>) -> SessionIdHookLoadEvidence {
        hook_load_evidence(&*self.services.disk, self.services.platform, question)
    }

    /// `summarize(prompt, cliPath, cwd, options)`: a title for a task.
    ///
    /// # Errors
    /// When the run gave no title.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        options: AnswerOptions<'_>,
    ) -> Result<String, AgentRunError> {
        let flags = [("--model", options.model), ("--effort", options.effort)];
        let flags = flags
            .into_iter()
            .filter_map(|(flag, value)| Some([flag, full(value)?]));
        let flags = flags.flatten().map(str::to_owned).collect();
        let prompt = build_summarize_prompt(prompt);
        let answer = run_print(
            &self.services,
            &self.trust,
            cli_path,
            &prompt,
            flags,
            options.on_usage,
        );
        let title = clean_summarize_output(&answer.await?);
        if title.is_empty() {
            return Err(AgentRunError::EmptyTitle);
        }
        Ok(title)
    }

    fn answer_start(
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        effort: Option<&str>,
        cli_target: Option<CliTarget>,
    ) -> CliStart {
        CliStart {
            cli_path: cli_path.to_owned(),
            args: answer_args(model, effort),
            cwd: cwd.to_owned(),
            env: RunVariables::new(),
            cli_target,
        }
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`. The conversation it made is removed again.
    ///
    /// # Errors
    /// When the run gave no answer.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        options: AnswerOptions<'_>,
    ) -> Result<String, AgentRunError> {
        let cli_target = self
            .services
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await?;
        let data = self.data(cli_target.as_ref().map(CliTarget::place));
        let conversation = NamedConversation::default();
        let AnswerOptions {
            model,
            effort,
            mut on_event,
            on_usage,
        } = options;
        let on_line = {
            let conversation = conversation.clone();
            move |line: &str| {
                conversation.read_line(line);
                if let Some(on_event) = &mut on_event {
                    answer_events(line).into_iter().for_each(on_event);
                }
            }
        };
        let (mut lines, mut on_line) = (StreamLines::default(), on_line);
        let run = RunCliPrintOptions {
            start: Self::answer_start(cli_path, cwd, model, effort, cli_target),
            prompt: user_message(prompt),
            extract_raw: Some(Box::new(move |stdout| {
                if let Some((usage, on_usage)) = stream_usage(stdout).zip(on_usage) {
                    on_usage(usage);
                }
                Ok(stream_response(stdout))
            })),
            on_chunk: Some(Box::new(move |chunk| lines.push(chunk, &mut on_line))),
            output_budget: Some(ANSWER_STREAM_OUTPUT_BUDGET),
            ..RunCliPrintOptions::default()
        };
        let answer = run_cli_print_answer(&self.services.runs, run).await;
        if let Some(id) = conversation.id() {
            let disk = Arc::clone(&self.services.disk);
            // It drops the errors of the disk itself, and a chat that stays only costs its space.
            let _ = spawn_blocking(move || remove_conversation(&*disk, &data, &id)).await;
        }
        Ok(answer?)
    }

    /// `openAnswerSession(input)`. The conversation it made is removed when it ends. Has to be called inside a tokio
    /// runtime.
    ///
    /// # Errors
    /// When the CLI does not start this way, or its distro was not read yet.
    pub fn open_answer_session(
        &self,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<Arc<dyn AnswerSession>, OpenAnswerError> {
        let services = &self.services;
        let cli_target = services.targets.peek_cli_target(Some(cli_path), true);
        if cli_target.is_none() && parse_wsl_cli_path(Some(cli_path), services.platform).is_some() {
            return Err(OpenAnswerError::DistroNotRead(cli_path.to_owned()));
        }
        let data = self.data(cli_target.as_ref().map(CliTarget::place));
        let conversation = NamedConversation::default();
        let named = conversation.clone();
        let options = StdinJsonSessionOptions {
            start: Self::answer_start(cli_path, cwd, model, effort, cli_target),
            format_turn: Box::new(|prompt| user_message(prompt).trim_end().to_owned()),
            create_reducer: Box::new(|| Box::new(answer_events)),
            is_turn_end: Box::new(is_result_line),
            extract_answer: Box::new(|stdout| Ok(stream_response(stdout))),
            on_line: Some(Box::new(move |line| named.read_line(line))),
            turn_timeout: Duration::from_millis(ANSWER_TIMEOUT_MS),
            turn_output_budget: ANSWER_STREAM_OUTPUT_BUDGET,
        };
        let session = open_stdin_json_session(&services.runs, options)?;
        let (exited, disk) = (session.exited(), Arc::clone(&services.disk));
        tokio::spawn(async move {
            exited.await;
            if let Some(id) = conversation.id() {
                // A conversation that stays is only one more in agy's list.
                let _ = spawn_blocking(move || remove_conversation(&*disk, &data, &id)).await;
            }
        });
        Ok(session)
    }
}
