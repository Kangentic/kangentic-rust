//! `claude-adapter.ts`: how the app starts Claude, and what it knows of the sessions it started.
//!
//! What only hands a call on is not here again. The caller finds it in the module that does the work.
//!
//! In this crate:
//! - `runtime.sessionHistory`: [`super::session_history_parser`]
//! - `runtime.permissionPrompts`: [`super::permission_rejection_transcript`], with [`ClaudeAdapter::locator`]
//! - `runtime.historyView`: [`super::history_view`]
//! - `proveConversationGone`, `proveConversationGoneOnHost`, `runningHomeMayHoldConversation`:
//!   [`super::conversation_gone`]
//! - `describeResumeTranscript`: [`super::resume_transcript`]
//! - `describeStartupFailure`, `identifyUserSetupFailure`, `namesMissingConversation`, `namesStartupScreen`,
//!   `promptHoldingKeys`: [`super::startup_failure`]
//! - `declineExternalInstructionImports`, `sweepRemovedFolderTrust`: [`ClaudeAdapter::trust`]
//! - `summarize`, `answerFromContext`, `openAnswerSession`: [`ClaudeAdapter::answers`]
//!
//! In `kangentic_agent_claude::claude`:
//! - `runtime.statusFile`: `status_parser`, and `background_sessions` for `confirmsBackgroundMove`
//! - `locateSessionHistoryFile`, `locateResumeHistoryFile`: `find` and `find_resume` of [`ClaudeAdapter::locator`]
//! - `resolveResumableSessionId`, `backgroundSessionOf`: `background_sessions`
//! - `configuredModelFromCommand`, `modelDisplayName`: `model_display_name`
//! - `mayApprovePlanTool`: `plan_tool_approval`
//! - `fileChangeTools`: `file_change_tools`
//!
//! `interpolateTemplate` is `kangentic_agent_launch::prompt::interpolate_template`.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::accounts::ClaudeAccounts;
use kangentic_agent_claude::claude::artifact_publishing::ClaudeArtifactPublishing;
use kangentic_agent_claude::claude::background::background_sessions::*;
use kangentic_agent_claude::claude::background::background_shell_transcript::ClaudeShellNotifications;
use kangentic_agent_claude::claude::background::background_task_output::resolve_background_task_output_file;
use kangentic_agent_claude::claude::launch::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::launch::claude_json_lock::{
    ClaudeJsonLock, ClaudeJsonLockError,
};
use kangentic_agent_claude::claude::launch::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::launch::hook_manager::remove_hooks;
use kangentic_agent_claude::claude::launch::safe_mode::ClaudeCliVersions;
use kangentic_agent_claude::claude::model_display_name::to_claude_model_argument;
use kangentic_agent_claude::claude::transcript::subagent_usage_parser::*;
use kangentic_agent_claude::claude::transcript::transcript_locator::{
    ClaudeTranscriptLocator, ClaudeTranscriptQuery,
};
use kangentic_agent_claude::claude::transcript::transcript_parser::{
    ClaudeTranscripts, locate_claude_transcript_file,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::utility_process::off_main_pty::OffMainPtySpawner;
use kangentic_agent_launch::accounts::FolderAccountSupport;
use kangentic_agent_launch::conversation::{
    CallWindow, RunTranscriptInput, TranscriptPageRead, TranscriptPageReadRequest,
    TranscriptTailCache, resolve_run_transcript_path,
};
use kangentic_pty_lifecycle::terminal_submit::InjectionVerifyMode;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, AgentPermissionEntry, AnswerCapabilities,
    Number, PermissionMode, RendererChoiceSource, StoredCliTarget, TranscriptEntry,
    TranscriptToolCounts, TranscriptUsage,
};
use serde::Serialize;

use super::answers::{ClaudeAnswers, StartRunRelay};
use super::capability_discovery::ClaudeCapabilities;
use super::command_builder::*;
use super::detector::claude_detector;
use super::model_picker_probe::{ClaudeModels, LateListListener, ProbeParts, ProbeTimings};
use super::project_relocation::migrate_claude_project_data;
use super::queued_user_messages::{QueuedUserMessage, read_claude_queued_user_messages};
use super::remote_trust::{RemoteTrustError, ensure_remote_claude_spawn_config};
use super::slash_command_verifier::SlashCommandVerifier;
use super::tool_results_written::read_tool_results_written;
use super::trust_manager::{ClaudeTrust, ClaudeTrustError, WriteWithMode};
use crate::adapter::{ExitStep, SettingsChangeSpec, SpawnCommandOptions, filled};
use crate::{blocking, held};

/// `ParsedTranscript`: a conversation, and the file it is from.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedTranscript {
    pub entries: Arc<Vec<TranscriptEntry>>,
    pub source_path: String,
}

/// `ParsedTranscriptWindow`: one part of a conversation, and where the next one starts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTranscriptWindow {
    pub entries: Vec<TranscriptEntry>,
    pub next_byte_offset: u64,
    pub total_bytes: u64,
    pub first_byte_offset: u64,
    pub end_byte: u64,
    pub source_path: String,
}

/// Why a folder could not be made ready for Claude.
#[derive(Debug, thiserror::Error)]
pub enum EnsureTrustError {
    #[error(transparent)]
    Here(#[from] ClaudeTrustError),
    #[error(transparent)]
    OnHost(#[from] RemoteTrustError),
}

/// `SubmissionContext` of a command the app typed.
#[derive(Debug, Clone, Default)]
pub struct CommandInjection {
    pub text: String,
    pub agent_session_id: Option<String>,
    pub cwd: Option<String>,
    pub cli_target: Option<StoredCliTarget>,
    pub transcript_path: Option<String>,
    /// When the first Enter was pressed. Without it, now.
    pub sent_at_ms: Option<i64>,
    /// Without it, a command the app wrote.
    pub mode: Option<InjectionVerifyMode>,
}

/// What the adapter works with. The parts of `kangentic_agent_claude` in it are the ones the rest of the app uses.
#[derive(Clone)]
pub struct ClaudeServices {
    pub machine: Machine,
    pub detection: Arc<DetectionServices>,
    pub runs: Arc<CliRuns>,
    pub cli: Arc<ClaudeCli>,
    pub versions: Arc<ClaudeCliVersions>,
    pub lock: ClaudeJsonLock,
    pub accounts: Arc<ClaudeAccounts>,
    pub browser_servers: Arc<ClaudeBrowserServers>,
    pub locator: ClaudeTranscriptLocator,
    /// The ends of conversations, which all agents share.
    pub tails: Arc<TranscriptTailCache>,
    pub private_files: Arc<dyn WriteWithMode>,
    pub hook: AgentHook,
    /// The app's settings (`PATHS.configFile`).
    pub config_path: String,
    /// [`super::model_picker_probe::LAST_SCAN_FILE_NAME`] beside them.
    pub last_scan_path: Option<String>,
    pub names_task_session: fn(&str) -> bool,
    pub start_run_relay: StartRunRelay,
    /// Opens the terminal the model picker is read in, when no other process does.
    pub open_pty_here: OffMainPtySpawner,
    pub probe_timings: ProbeTimings,
}

/// What the help of one CLI said.
type KnownHelp = Arc<Mutex<Option<(String, AgentCapabilities)>>>;

/// `ClaudeAdapter`. The app has one. Its functions that are not `async` read files and block, unless they say otherwise.
pub struct ClaudeAdapter {
    machine: Machine,
    hook: AgentHook,
    detector: AgentDetector,
    commands: ClaudeCommandLines,
    cli: Arc<ClaudeCli>,
    versions: Arc<ClaudeCliVersions>,
    lock: ClaudeJsonLock,
    trust: ClaudeTrust,
    accounts: Arc<ClaudeAccounts>,
    models: Arc<ClaudeModels>,
    capabilities: ClaudeCapabilities,
    known_help: KnownHelp,
    locator: ClaudeTranscriptLocator,
    transcripts: ClaudeTranscripts,
    shells: ClaudeShellNotifications,
    verifier: Arc<SlashCommandVerifier>,
    answers: ClaudeAnswers,
}

impl fmt::Debug for ClaudeAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeAdapter")
            .finish_non_exhaustive()
    }
}

impl ClaudeAdapter {
    pub const NAME: &'static str = "claude";
    pub const DISPLAY_NAME: &'static str = "Claude Code";
    /// `hooksRunNode`: here its hooks run the app's own program, which has to be there in the same way.
    pub const HOOKS_RUN_NODE: bool = true;
    pub const REPORTS_COMPACTION: bool = true;
    pub const RUNS_CALLS_IN_ORDER: bool = true;
    pub const SESSION_TYPE: &'static str = "claude_agent";
    pub const PROCESS_NAMES: [&'static str; 2] = ["claude", "@anthropic-ai/claude-code"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = true;
    pub const RESUME_PROMPT_DELIVERY: &'static str = "command-line";
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "claude";
    pub const KANGENTIC_MCP: AgentDetectionInfoKangenticMcp =
        AgentDetectionInfoKangenticMcp::PerSession;
    pub const SUPPORTS_READ_ONLY_LAUNCH: bool = true;
    pub const SUPPORTS_PLAN_AUTO_APPROVAL: bool = true;
    pub const DELIVERS_SESSION_START_CONTEXT: bool = true;
    pub const RESTORES_PERMISSION_MODE_ON_RESUME: bool = true;
    pub const STATED_PERMISSION_MODE_WINS_ON_RESUME: bool = true;
    /// `backgroundCommands.source`
    pub const BACKGROUND_COMMANDS_SOURCE: &'static str = "hooks";
    /// `backgroundCommands.launchHint`
    pub const BACKGROUND_COMMANDS_LAUNCH_HINT: bool = true;
    pub const SUPPORTS_READABLE_DIRECTORIES: bool = true;
    pub const TAKES_SYSTEM_PROMPT: bool = true;
    pub const DESIGN_MODEL: &'static str = "opus";
    pub const DESIGN_EFFORT: &'static str = "high";
    pub const REPORTS_RATE_LIMITS: bool = true;
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    pub const PASTED_IMAGE_NATIVE_EXTENSIONS: [&'static str; 5] =
        ["png", "jpg", "jpeg", "gif", "webp"];
    pub const PASTED_IMAGE_REFERENCE_TEMPLATE: &'static str = "Read this image: {path} ";
    pub const PERMISSIONS: [(PermissionMode, &'static str); 6] = [
        (PermissionMode::Plan, "Plan (Read-Only)"),
        (PermissionMode::DontAsk, "Don't Ask (Deny Unless Allowed)"),
        (PermissionMode::Default, "Default (Allowlist)"),
        (PermissionMode::AcceptEdits, "Accept Edits"),
        (PermissionMode::Auto, "Auto (Classifier)"),
        (PermissionMode::BypassPermissions, "Bypass (Unsafe)"),
    ];
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    /// `promptEndKeys`: moves the cursor behind the text that is typed.
    pub const PROMPT_END_KEYS: &'static str = "\x05";
    pub const REPORTS_AGENT_START: bool = true;
    /// `hungTurn.quietLimitMs`
    pub const HUNG_TURN_QUIET_LIMIT: Duration = Duration::from_secs(20 * 60);
    /// `hungTurn.interruptKeys`
    pub const HUNG_TURN_INTERRUPT_KEYS: &'static str = "\x1b";
    pub const SUBAGENT_SPAWN_TOOL: &'static str = CLAUDE_SUBAGENT_SPAWN_TOOL;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    /// `runtime.pasteQueuesMidTurn`
    pub const PASTE_QUEUES_MID_TURN: bool = true;
    /// `runtime.activity.kind`
    pub const ACTIVITY: &'static str = "hooks";
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = true;
    /// `runtime.sessionHistory.isFullRewrite`
    pub const SESSION_HISTORY_IS_FULL_REWRITE: bool = false;
    /// `getExitSequence()`. The Esc closes what is open, and the wait keeps it from being read as one key with what
    /// follows.
    pub const EXIT_SEQUENCE: [ExitStep; 4] = [
        ExitStep::Keys("\x1b"),
        ExitStep::Wait(Duration::from_millis(400)),
        ExitStep::Keys("\x03"),
        ExitStep::Keys("/exit\r"),
    ];

    /// It looks for the folders of nvm, so it blocks.
    #[must_use]
    pub fn new(services: ClaudeServices) -> Self {
        let ClaudeServices {
            machine,
            detection,
            runs,
            cli,
            versions,
            lock,
            locator,
            ..
        } = services;
        let targets = Arc::clone(&detection.targets);
        let trust = ClaudeTrust::new(machine.clone(), lock.clone(), services.private_files);
        let parts = ProbeParts {
            off_main: Arc::clone(&detection.off_main),
            open_pty_here: services.open_pty_here,
            targets: Arc::clone(&targets),
            runs: Arc::clone(&runs),
            versions: Arc::clone(&versions),
            trust: trust.clone(),
            last_scan_path: services.last_scan_path,
            timings: services.probe_timings,
        };
        let models = Arc::new(ClaudeModels::new(machine.clone(), parts));
        let known_models = Arc::clone(&models);
        let commands = ClaudeCommandParts {
            hook: services.hook.clone(),
            config_path: services.config_path,
            browser_servers: services.browser_servers,
            known_aliases: Arc::new(move |cli_path| known_models.peek_alias_ids(Some(cli_path))),
            names_task_session: services.names_task_session,
        };
        let detector = claude_detector(detection, &machine.home);
        let known_help = KnownHelp::default();
        let help = Arc::clone(&known_help);
        detector.on_cli_replaced(Some(Arc::new(move |cli_path| {
            held(&help).take_if(|(known, _)| known == cli_path);
        })));
        Self {
            hook: services.hook,
            detector,
            commands: ClaudeCommandLines::new(machine.clone(), commands),
            capabilities: ClaudeCapabilities::new(
                machine.clone(),
                Arc::clone(&cli),
                Arc::clone(&targets),
                Arc::clone(&models),
            ),
            transcripts: ClaudeTranscripts::new(machine.clone()),
            shells: ClaudeShellNotifications::new(locator.clone()),
            verifier: Arc::new(SlashCommandVerifier::new(machine.clone(), services.tails)),
            answers: ClaudeAnswers::new(machine.clone(), targets, runs, services.start_run_relay),
            accounts: services.accounts,
            cli,
            versions,
            lock,
            trust,
            models,
            known_help,
            locator,
            machine,
        }
    }

    /// The runs without a terminal: titles, answers and chats.
    #[must_use]
    pub const fn answers(&self) -> &ClaudeAnswers {
        &self.answers
    }

    /// What Claude's trust questions are answered through.
    #[must_use]
    pub const fn trust(&self) -> &ClaudeTrust {
        &self.trust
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
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entry = |(mode, label): (PermissionMode, &str)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        };
        Self::PERMISSIONS.map(entry).into()
    }

    #[must_use]
    pub fn accounts(&self) -> FolderAccountSupport {
        self.accounts.support()
    }

    #[must_use]
    pub fn artifact_publishing(&self) -> ClaudeArtifactPublishing {
        ClaudeArtifactPublishing::new(Arc::clone(&self.machine.clock))
    }

    /// `consoleCloseIsGraceful(platform)`: whether a Claude whose console closes ends as it should. It was measured on
    /// Windows and Linux. On macOS it is not.
    #[must_use]
    pub const fn console_close_is_graceful(&self) -> bool {
        matches!(self.machine.platform, Platform::Windows | Platform::Linux)
    }

    /// `detectFirstOutput(data)`: Claude hides the cursor when it takes the terminal over.
    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\x1b[?25l")
    }

    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        let info = self.detector.detect(override_path, options).await;
        if let Some(path) = filled(info.path.as_deref()).filter(|_| info.found && !info.remembered)
        {
            self.versions.note(path, info.version.as_deref());
        }
        info
    }

    pub fn invalidate_detection_cache(&self) {
        self.detector.invalidate_cache();
        *held(&self.known_help) = None;
    }

    /// `discoverCapabilities(cliPath, forceRefresh)`: what the help says is kept until the CLI is another one.
    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        let known = held(&self.known_help)
            .clone()
            .filter(|(known, _)| known == cli_path);
        let known = match known {
            Some((_, capabilities)) => capabilities,
            None => {
                let capabilities = self.capabilities.discover_static(cli_path).await;
                *held(&self.known_help) = Some((cli_path.to_owned(), capabilities.clone()));
                capabilities
            }
        };
        self.capabilities
            .with_models(known, cli_path, force_refresh)
            .await
    }

    /// `onCapabilitiesChanged(listener)`. There is one at a time.
    pub fn on_capabilities_changed(&self, listener: LateListListener) {
        self.models.set_late_listener(listener);
    }

    /// `ensureTrust(workingDirectory, place)`
    ///
    /// # Errors
    /// When Claude's file cannot be changed.
    pub async fn ensure_trust(
        &self,
        working_directory: &str,
        place: Option<&CliPlace>,
    ) -> Result<(), EnsureTrustError> {
        if let Some(CliPlace::Ssh(host)) = place {
            return Ok(
                ensure_remote_claude_spawn_config(&self.machine, working_directory, host).await?,
            );
        }
        Ok(self
            .trust
            .ensure_spawn_config(working_directory, place)
            .await?)
    }

    /// `buildCommand(options)`. It writes the files of the session.
    ///
    /// # Errors
    /// When one of them cannot be written.
    pub fn build_command(
        &self,
        options: &SpawnCommandOptions,
    ) -> Result<String, ClaudeCommandError> {
        self.commands.build(options)
    }

    /// `buildEnv(options)`
    #[must_use]
    pub fn build_env(&self, options: &SpawnCommandOptions) -> SpawnVariables {
        let environment = (self.machine.environment)();
        let mut variables = self
            .commands
            .renderer_environment(options, &environment)
            .unwrap_or_default();
        variables.extend(
            self.commands
                .hyperlink_environment(options, &environment)
                .unwrap_or_default(),
        );
        variables.extend(
            self.commands
                .account_dialog_environment(options, &environment),
        );
        variables
    }

    /// `firstPromptMayBeTyped(options)`: only the renderer that keeps the input box in its place can be typed into while
    /// Claude starts.
    #[must_use]
    pub fn first_prompt_may_be_typed(&self, options: &SpawnCommandOptions) -> bool {
        self.renderer_decision(options).is_fullscreen
    }

    /// `rendererChoiceSource(options)`: where that renderer was chosen.
    #[must_use]
    pub fn renderer_choice_source(&self, options: &SpawnCommandOptions) -> RendererChoiceSource {
        self.renderer_decision(options).source
    }

    fn renderer_decision(&self, options: &SpawnCommandOptions) -> RendererDecision {
        let environment = (self.machine.environment)();
        self.commands.renderer_decision(options, &environment)
    }

    /// `removeHooks(directory)`
    pub fn remove_hooks(&self, directory: &str) {
        remove_hooks(&self.machine, &self.hook, directory);
    }

    /// `getInjectionSequence(spec)`: what is typed into a running session to change its model and its effort.
    #[must_use]
    pub fn injection_sequence(&self, spec: &SettingsChangeSpec) -> Vec<String> {
        let model = spec.new_model().map(|model| {
            let aliases: HashSet<String> = self.models.peek_alias_ids(None);
            format!("/model {}", to_claude_model_argument(model, &aliases))
        });
        let effort = spec.new_effort().map(|effort| format!("/effort {effort}"));
        model.into_iter().chain(effort).collect()
    }

    /// `remoteTranscriptFiles(options)`: the conversation of a Claude on a host, to copy here.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh);
        let file = place.map(|place| {
            let (home, platform) = (&self.machine.home, self.machine.platform);
            locate_claude_transcript_file(agent_session_id, cwd, Some(&place), home, platform)
        });
        file.into_iter().collect()
    }

    /// The conversations of the app's sessions, for what looks for one itself: where it is, whether it is gone, and what
    /// a resume finds.
    #[must_use]
    pub const fn locator(&self) -> &ClaudeTranscriptLocator {
        &self.locator
    }

    /// `runtime.backgroundShells.resolveOutputFile(options)`
    #[must_use]
    pub fn background_output_file(
        &self,
        cwd: &str,
        shell_id: &str,
        cli_target: Option<&StoredCliTarget>,
        reported_path: Option<&str>,
    ) -> Option<String> {
        resolve_background_task_output_file(&self.machine, cwd, shell_id, cli_target, reported_path)
    }

    /// `runtime.backgroundShells.reportTerminatedShells(options)`
    #[must_use]
    pub fn report_terminated_shells(
        &self,
        query: &ClaudeTranscriptQuery,
        shell_ids: &[String],
    ) -> Vec<String> {
        self.shells.report_terminated(query, shell_ids)
    }

    /// `stopBackgroundSession(options)`
    pub async fn stop_background_session(&self, session: StopBackgroundSession<'_>) -> bool {
        session.stop(&self.cli).await
    }

    /// `parseTranscript(agentSessionId, cwd, place, reportedPath)`
    #[must_use]
    pub fn parse_transcript(&self, query: &ClaudeTranscriptQuery) -> ParsedTranscript {
        let source_path = self.locator.resolve(query);
        ParsedTranscript {
            entries: self.transcripts.parse(&source_path),
            source_path,
        }
    }

    /// `parseTranscriptWindow(...)`. `attributed_message_ids` goes from one part to the next, so the tokens of a message
    /// that stands in two of them count once.
    #[must_use]
    pub fn parse_transcript_window(
        &self,
        query: &ClaudeTranscriptQuery,
        start_byte: u64,
        max_bytes: u64,
        attributed_message_ids: &mut IndexSet<String>,
    ) -> ParsedTranscriptWindow {
        let source_path = self.locator.resolve(query);
        let window = self.transcripts.parse_window(
            &source_path,
            start_byte,
            max_bytes,
            attributed_message_ids,
        );
        ParsedTranscriptWindow {
            entries: window.entries,
            next_byte_offset: window.next_byte_offset,
            total_bytes: window.total_bytes,
            first_byte_offset: window.first_byte_offset,
            end_byte: window.end_byte,
            source_path,
        }
    }

    /// `readQueuedUserMessages(...)`
    #[must_use]
    pub fn read_queued_user_messages(
        &self,
        query: &ClaudeTranscriptQuery,
        start_byte: u64,
    ) -> Option<Vec<QueuedUserMessage>> {
        let path = self.locator.resolve(query);
        read_claude_queued_user_messages(
            &*self.machine.disk,
            Some(&path),
            start_byte,
            &self.machine.zone,
        )
    }

    /// `readTranscriptPage(...)`
    #[must_use]
    pub fn read_transcript_page(
        &self,
        query: &ClaudeTranscriptQuery,
        request: &TranscriptPageReadRequest,
    ) -> TranscriptPageRead {
        self.transcripts
            .read_page(&self.locator.resolve(query), request)
    }

    /// `statSubagentTranscripts(...)`
    #[must_use]
    pub fn subagent_signature(
        &self,
        query: &ClaudeTranscriptQuery,
    ) -> Option<SubagentTranscriptSignature> {
        stat_claude_subagent_dir(
            &self.machine,
            &locate_claude_subagent_dir(&self.locator, query),
        )
    }

    /// `parseSubagentUsage(...)`
    #[must_use]
    pub fn subagent_usage(&self, query: &ClaudeTranscriptQuery) -> ParsedSubagentUsage {
        parse_claude_subagent_usage(&self.locator, query)
    }

    /// `claudeRunTranscriptPath(input)`: the file a run reported, or the one its conversation is in.
    async fn run_transcript_path(&self, input: RunTranscriptInput<'_>) -> Option<String> {
        let (disk, platform) = (&self.machine.disk, self.machine.platform);
        let locate = |agent_session_id: &str, cwd: &str, place: Option<&CliPlace>| {
            let query = ClaudeTranscriptQuery::new(agent_session_id, cwd).in_place(place.cloned());
            let locator = self.locator.clone();
            blocking(move || Some(locator.resolve(&query)))
        };
        let path = resolve_run_transcript_path(disk, platform, input, locate).await;
        path.filter(|path| !path.is_empty())
    }

    /// `transcriptUsage(input)`
    pub async fn transcript_usage(
        self: &Arc<Self>,
        input: RunTranscriptInput<'_>,
    ) -> Option<TranscriptUsage> {
        self.read_run(input, |adapter, path| adapter.transcripts.parse_usage(path))
            .await
    }

    /// `transcriptToolCounts(input)`
    pub async fn transcript_tool_counts(
        self: &Arc<Self>,
        input: RunTranscriptInput<'_>,
        window: CallWindow,
    ) -> Option<TranscriptToolCounts> {
        self.read_run(input, move |adapter, path| {
            adapter.transcripts.parse_tool_counts(path, window)
        })
        .await
    }

    /// `transcriptToolResultTokens(input)`
    pub async fn transcript_tool_result_tokens(
        self: &Arc<Self>,
        input: RunTranscriptInput<'_>,
        window: CallWindow,
    ) -> Option<IndexMap<String, Number>> {
        self.read_run(input, move |adapter, path| {
            adapter.transcripts.parse_tool_result_tokens(path, window)
        })
        .await
    }

    /// `transcriptToolResultsWritten(input)`
    pub async fn transcript_tool_results_written(
        self: &Arc<Self>,
        input: RunTranscriptInput<'_>,
        tool_use_id: &str,
    ) -> Option<bool> {
        let tool_use_id = tool_use_id.to_owned();
        self.read_run(input, move |adapter, path| {
            read_tool_results_written(&*adapter.machine.disk, path, &tool_use_id)
        })
        .await
    }

    async fn read_run<Answer: Send + 'static>(
        self: &Arc<Self>,
        input: RunTranscriptInput<'_>,
        read: impl FnOnce(&Self, &str) -> Option<Answer> + Send + 'static,
    ) -> Option<Answer> {
        let path = self.run_transcript_path(input).await?;
        let adapter = Arc::clone(self);
        blocking(move || read(&adapter, &path)).await
    }

    /// `getSubmissionVerifier('command-injection')`: whether Claude took a command. For a paste it cannot be told.
    #[must_use]
    pub fn verify_command(&self, injection: &CommandInjection) -> bool {
        let agent_session_id = filled(injection.agent_session_id.as_deref());
        let (Some(agent_session_id), Some(cwd)) =
            (agent_session_id, filled(injection.cwd.as_deref()))
        else {
            return false;
        };
        let place = injection.cli_target.as_ref().and_then(place_from_stored);
        let query = ClaudeTranscriptQuery::new(agent_session_id, cwd)
            .in_place(place)
            .reported(injection.transcript_path.clone());
        let path = self.locator.resolve(&query);
        let sent_at_ms = injection
            .sent_at_ms
            .unwrap_or_else(|| self.machine.clock.now_ms());
        !path.is_empty()
            && self.verifier.verify(
                &path,
                &injection.text,
                sent_at_ms,
                injection.mode.unwrap_or(InjectionVerifyMode::CommandMatch),
            )
    }

    /// `onProjectRelocated(oldPath, newPath)`
    ///
    /// # Errors
    /// When another Claude holds the lock of its file.
    pub async fn on_project_relocated(
        &self,
        old_path: &str,
        new_path: &str,
    ) -> Result<(), ClaudeJsonLockError> {
        migrate_claude_project_data(&self.machine, &self.lock, old_path, new_path).await
    }

    /// `onWorktreeRemoved(worktreePath, place)`
    ///
    /// # Errors
    /// When Claude's file cannot be changed.
    pub async fn on_worktree_removed(
        &self,
        worktree_path: &str,
        place: Option<&CliPlace>,
    ) -> Result<(), ClaudeTrustError> {
        self.trust.remove_worktree_entry(worktree_path, place).await
    }
}
