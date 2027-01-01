//! `qwen-adapter.ts` and `detector.ts`: how the app starts Qwen, and reads what it did.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions,
};
use kangentic_agent_common::agent::cli::cli_print::{CliStart, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, RunVariables, place_from_stored};
use kangentic_agent_common::agent::prompt::auto_name::{
    build_summarize_prompt, run_cli_print_summarize,
};
use kangentic_agent_launch::answer::run_cli_print_answer;
use kangentic_agent_launch::conversation::{
    CallWindow, MAX_PARSE_SOURCE_BYTES, RunTranscriptInput, TranscriptPageRead,
    TranscriptPageReadRequest, resolve_run_transcript_path,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::git_exclude::SettingsTrackingLedger;
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_agent_launch::launch::{RemoteFileDeclaration, standard_unix_fallback_paths};
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_domain::agent::{BackgroundCommandSource, BackgroundCommandSupport};
use kangentic_shared_types::{
    AgentCapabilities, AgentPermissionEntry, AnswerCapabilities, Number, PermissionMode,
    StoredCliTarget, SubmissionContext, TranscriptToolCounts, TranscriptUsage,
};
use tokio::task::spawn_blocking;

use super::capabilities::QwenCapabilities;
use super::command::{CommandError, Launch};
use super::home::QwenHome;
use super::hooks::{SUBAGENT_TOOL, remove_hooks};
use super::metrics::{ToolCalls, transcript_usage};
use super::session_text::identify_user_setup_failure;
use super::subagents::{subagent_signature, subagent_usage};
use super::submission::{QwenSubmissions, is_conversation_gone};
use super::transcript::{parse_transcript, parse_transcript_window, read_transcript_page};
use super::trust::QwenTrust;
use crate::cli::CliQuestions;
use crate::js;
use crate::spawn::{
    AdapterServices, AgentRunError, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    SpawnOptions, SubagentTranscriptSignature, full,
};

/// Qwen makes the file of a conversation at its first message.
const TRANSCRIPT_LOOKS: usize = 10;
const TRANSCRIPT_LOOK_EVERY: Duration = Duration::from_millis(500);

/// `QwenDetector`
fn detector(services: &AdapterServices) -> AgentDetector {
    let parse_version = Arc::new(|raw: &str| {
        let version = js::trim(raw);
        (!version.is_empty()).then(|| version.to_owned())
    });
    let config = AgentDetectorConfig {
        fallback_paths: standard_unix_fallback_paths(
            &*services.disk,
            services.platform,
            &services.home,
            "qwen",
        ),
        supports_wsl_cli: true,
        ..AgentDetectorConfig::new("qwen", parse_version)
    };
    AgentDetector::new(config, Arc::clone(&services.detection))
}

/// `QwenAdapter`. The app has one. Its functions that are not `async` read files and block.
pub struct QwenAdapter {
    services: AdapterServices,
    home: QwenHome,
    capabilities: QwenCapabilities,
    detector: AgentDetector,
    trust: Arc<QwenTrust>,
    tracking: SettingsTrackingLedger,
    hook_holds: SharedFolderHolds,
    submissions: QwenSubmissions,
    tool_calls: Arc<ToolCalls>,
}

impl QwenAdapter {
    pub const NAME: &'static str = "qwen";
    pub const DISPLAY_NAME: &'static str = "Qwen Code";
    pub const SESSION_TYPE: &'static str = "qwen_agent";
    /// `true` in the original, whose hooks are scripts for the user's node. Here they start this app's own program.
    pub const HOOKS_RUN_NODE: bool = false;
    pub const PROCESS_NAMES: &'static [&'static str] = &["qwen", "@qwen-code/qwen-code"];
    pub const REPORTS_COMPACTION: bool = true;
    pub const SUPPORTS_CALLER_SESSION_ID: bool = true;
    pub const RESUME_PROMPT_DELIVERY: &'static str = "command-line";
    pub const KANGENTIC_MCP: &'static str = "per-session";
    pub const BACKGROUND_COMMANDS: BackgroundCommandSupport = BackgroundCommandSupport {
        source: BackgroundCommandSource::Hooks,
        launch_hint: true,
    };
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "qwen";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[".qwen/settings.json", ".qwen/trustedFolders.json"],
        project: &[".qwen/settings.json", ".kangentic/qwen-wsl-hook.sh"],
        private: &[],
    };
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    /// `runtime.activity.kind`
    pub const ACTIVITY: &'static str = "hooks_and_pty";
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = false;
    /// `runtime.sessionHistory.isFullRewrite`
    pub const SESSION_HISTORY_IS_FULL_REWRITE: bool = false;
    /// `runtime.sessionId.followsSessionStartMoves`
    pub const FOLLOWS_SESSION_START_MOVES: bool = true;
    pub const EXIT_SEQUENCE: [&'static str; 2] = ["\x03", "/quit\r"];
    pub const CAN_ESCALATE_ON_VERIFICATION_FAILURE: bool = false;
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    pub const SUBAGENT_SPAWN_TOOL_NAME: &'static str = SUBAGENT_TOOL;

    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        let platform = services.platform;
        let (disk, off_main) = (&services.disk, &services.detection.off_main);
        let home = QwenHome::new(
            Arc::clone(disk),
            platform,
            Arc::clone(&services.environment),
            services.home.clone(),
        );
        let trust = QwenTrust::new(Arc::clone(disk), platform, home.clone());
        Self {
            capabilities: QwenCapabilities {
                cli: CliQuestions {
                    off_main: Arc::clone(off_main),
                    targets: Arc::clone(&services.targets),
                    platform,
                },
                disk: Arc::clone(disk),
                home: home.clone(),
            },
            detector: detector(&services),
            trust: Arc::new(trust),
            tracking: SettingsTrackingLedger::new(
                Arc::clone(off_main),
                Arc::clone(disk),
                platform,
                ".qwen",
            ),
            hook_holds: SharedFolderHolds::new(platform),
            submissions: QwenSubmissions::default(),
            tool_calls: Arc::default(),
            home,
            services,
        }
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
            (
                PermissionMode::Auto,
                "Auto (Classifier Approves Safe Actions)",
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
        let tool = |(tool, path_field): (&str, &str)| FileChangeTool {
            tool: tool.to_owned(),
            path_field: path_field.to_owned(),
        };
        [
            ("edit", "file_path"),
            ("replace", "file_path"),
            ("write_file", "file_path"),
            ("notebook_edit", "notebook_path"),
        ]
        .map(tool)
        .into()
    }

    /// `answerCapabilities`
    #[must_use]
    pub const fn answer_capabilities() -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: false,
            search: false,
            model: true,
            effort: false,
            default_effort: None,
        }
    }

    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\x1b[?25l")
    }

    #[must_use]
    pub fn interpolate_template(template: &str, variables: &TemplateVars) -> String {
        interpolate_template(template, variables)
    }

    /// Where Qwen keeps what it saves.
    #[must_use]
    pub const fn home(&self) -> &QwenHome {
        &self.home
    }

    /// `remoteTranscriptFiles(options)`: the files of a conversation to fetch from its host.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh);
        let transcript =
            place.map(|place| self.home.transcript(agent_session_id, cwd, Some(&place)));
        transcript.into_iter().collect()
    }

    /// `identifyUserSetupFailure(finalOutput)`
    #[must_use]
    pub fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        let settings = self.home.settings(None);
        identify_user_setup_failure(
            final_output,
            &settings,
            &self.services.identify_rejected_home_settings,
        )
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
        self.capabilities.discover(cli_path).await
    }

    /// `ensureTrust(workingDirectory, place)`: readies a folder for a launch.
    ///
    /// # Errors
    /// When the file of trusted folders cannot be written.
    pub async fn ensure_trust(
        &self,
        working_directory: &str,
        place: Option<&CliPlace>,
    ) -> io::Result<()> {
        let (trust, folder, owned_place) = (
            Arc::clone(&self.trust),
            working_directory.to_owned(),
            place.cloned(),
        );
        spawn_blocking(move || trust.ensure(&folder, owned_place.as_ref()))
            .await
            .map_err(io::Error::other)??;
        if !place.is_some_and(CliPlace::is_ssh) {
            self.tracking.refresh(working_directory).await;
        }
        Ok(())
    }

    /// `onWorktreeRemoved(worktreePath, place)`
    pub fn on_worktree_removed(&self, worktree: &str, place: Option<&CliPlace>) {
        self.trust.remove(worktree, place);
    }

    /// `onProjectRelocated(oldPath, newPath)`
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        self.trust.migrate_project(old_path, new_path);
    }

    /// `buildCommand(options)`. It also writes the folder's settings and the session's file of servers.
    ///
    /// # Errors
    /// When one of those files cannot be written, or the user's own settings hold a hook that is not in Qwen's
    /// shape. The original throws at both.
    pub fn build_command(&self, options: &SpawnOptions<'_>) -> Result<String, CommandError> {
        let _folder_files = self.home.hold_folder_files();
        let launch = Launch {
            services: &self.services,
            tracking: &self.tracking,
            options,
            cli_version: self.detector.cached_version(Some(options.agent_path)),
        };
        let command = launch.build()?;
        if launch.writes_settings() {
            self.hook_holds.retain(options.pty_session_id, options.cwd);
        }
        Ok(command)
    }

    /// `removeHooks(directory, sessionId)`: takes the hooks out once no session of the folder needs them.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        let _folder_files = self.home.hold_folder_files();
        let folder = self.hook_holds.release(session_id, directory);
        if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
            let services = &self.services;
            remove_hooks(&*services.disk, services.platform, &services.hook, &folder);
        }
    }

    /// `getSubmissionVerifier('command-injection')`: whether Qwen took a text that was typed for the user.
    #[must_use]
    pub fn was_submitted(&self, context: &SubmissionContext) -> bool {
        self.submissions
            .is_submitted(&*self.services.disk, &self.home, context, self.now_ms())
    }

    fn now_ms(&self) -> i64 {
        self.services.detection.clock.now_ms()
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place)`: waits up to five seconds for the file, but not for
    /// one on a host.
    pub async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let path = self
            .transcript_off_thread(agent_session_id, cwd, place)
            .await?;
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

    /// `runtime.sessionHistory.locate(options)`: the file whose growth is read while a session runs. Never one on a
    /// host, whose copy here is only as new as its last fetch.
    pub async fn locate_live_session_history(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: Option<&StoredCliTarget>,
    ) -> Option<String> {
        if matches!(cli_target, Some(StoredCliTarget::StoredSshCliTarget(_))) {
            return None;
        }
        let place = cli_target.and_then(place_from_stored);
        self.locate_session_history_file(agent_session_id, cwd, place.as_ref())
            .await
    }

    /// Finding the file reads Qwen's settings.
    fn transcript_off_thread(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> impl Future<Output = Option<String>> + Send + use<> {
        let (home, place) = (self.home.clone(), place.cloned());
        let (id, cwd) = (agent_session_id.to_owned(), cwd.to_owned());
        async move {
            let transcript = spawn_blocking(move || home.transcript(&id, &cwd, place.as_ref()));
            transcript.await.ok()
        }
    }

    /// `parseTranscript(agentSessionId, cwd, place)`
    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        let path = self.home.transcript(agent_session_id, cwd, place);
        let entries = parse_transcript(
            &*self.services.disk,
            &|| self.now_ms(),
            agent_session_id,
            &path,
            MAX_PARSE_SOURCE_BYTES,
        );
        ParsedTranscript {
            entries,
            source_path: Some(path),
        }
    }

    /// `readTranscriptPage(agentSessionId, cwd, request, place)`
    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        cwd: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        let path = self.home.transcript(agent_session_id, cwd, place);
        let now_ms = || self.now_ms();
        read_transcript_page(
            &*self.services.disk,
            &now_ms,
            agent_session_id,
            &path,
            request,
        )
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
        let path = self.home.transcript(agent_session_id, cwd, place);
        let (disk, now_ms) = (&*self.services.disk, || self.now_ms());
        parse_transcript_window(
            disk,
            &now_ms,
            agent_session_id,
            &path,
            start_byte,
            max_bytes,
        )
    }

    /// Reads the conversation of a run off the calling thread.
    async fn of_run<Read: Send + 'static>(
        &self,
        input: RunTranscriptInput<'_>,
        read: impl FnOnce(&dyn Disk, &str) -> Option<Read> + Send + 'static,
    ) -> Option<Read> {
        let (disk, platform) = (&self.services.disk, self.services.platform);
        let locate = |id: &str, cwd: &str, place: Option<&CliPlace>| {
            self.transcript_off_thread(id, cwd, place)
        };
        let path = resolve_run_transcript_path(disk, platform, input, locate).await?;
        let disk = Arc::clone(disk);
        spawn_blocking(move || read(&*disk, &path)).await.ok()?
    }

    /// `transcriptUsage(input)`
    pub async fn transcript_usage(&self, input: RunTranscriptInput<'_>) -> Option<TranscriptUsage> {
        self.of_run(input, transcript_usage).await
    }

    /// `transcriptToolCounts(input)`
    pub async fn transcript_tool_counts(
        &self,
        input: RunTranscriptInput<'_>,
        window: CallWindow,
    ) -> Option<TranscriptToolCounts> {
        let calls = Arc::clone(&self.tool_calls);
        self.of_run(input, move |disk, path| calls.counts(disk, path, window))
            .await
    }

    /// `transcriptToolResultTokens(input)`
    pub async fn transcript_tool_result_tokens(
        &self,
        input: RunTranscriptInput<'_>,
        window: CallWindow,
    ) -> Option<IndexMap<String, Number>> {
        let calls = Arc::clone(&self.tool_calls);
        self.of_run(input, move |disk, path| {
            calls.result_tokens(disk, path, window)
        })
        .await
    }

    /// `proveConversationGone(params)`
    #[must_use]
    pub fn is_conversation_gone(
        &self,
        agent_session_id: &str,
        reported_paths: &[&str],
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> bool {
        is_conversation_gone(
            &*self.services.disk,
            self.services.platform,
            &self.home,
            agent_session_id,
            reported_paths,
            cwd,
            place,
        )
    }

    /// `statSubagentTranscripts(agentSessionId, cwd, place)`
    #[must_use]
    pub fn stat_subagent_transcripts(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<SubagentTranscriptSignature> {
        let directory = self.home.subagent_dir(agent_session_id, cwd, place);
        subagent_signature(&*self.services.disk, self.services.platform, &directory)
    }

    /// `parseSubagentUsage(agentSessionId, cwd, place)`
    #[must_use]
    pub fn parse_subagent_usage(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> ParsedSubagentUsage {
        let directory = self.home.subagent_dir(agent_session_id, cwd, place);
        subagent_usage(&*self.services.disk, self.services.platform, &directory)
    }

    /// A run that ends after its prompt, and leaves no conversation behind.
    async fn headless(
        &self,
        cli_path: &str,
        cwd: &str,
        flags: &[&str],
        model: Option<&str>,
        prompt: String,
    ) -> Result<RunCliPrintOptions, AgentRunError> {
        let mut args = vec!["--output-format", "text"];
        args.extend(flags);
        args.push("--chat-recording=false");
        if let Some(model) = full(model) {
            args.extend(["--model", model]);
        }
        let targets = &self.services.targets;
        Ok(RunCliPrintOptions {
            start: CliStart {
                cli_path: cli_path.to_owned(),
                args: args.into_iter().map(str::to_owned).collect(),
                cwd: cwd.to_owned(),
                env: RunVariables::new(),
                cli_target: targets.resolve_cli_target(Some(cli_path), true).await?,
            },
            prompt,
            ..RunCliPrintOptions::default()
        })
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
        let run = self.headless(cli_path, cwd, &[], model, prompt).await?;
        Ok(run_cli_print_summarize(&self.services.runs, run).await?)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model)`
    ///
    /// # Errors
    /// When the run gave no answer.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
    ) -> Result<String, AgentRunError> {
        let read_only = ["--approval-mode", "plan"];
        let run = self
            .headless(cli_path, cwd, &read_only, model, prompt.to_owned())
            .await?;
        Ok(run_cli_print_answer(&self.services.runs, run).await?)
    }
}
