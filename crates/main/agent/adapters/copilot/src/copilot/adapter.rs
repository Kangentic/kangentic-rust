//! Copilot, as the app sees any agent.

use std::sync::{Arc, LazyLock, Mutex};

use indexmap::IndexMap;
use kangentic_agent_adapters_shared::claude_kilo_ollama::going_on;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions,
};
use kangentic_agent_common::agent::cli::cli_print::{CliStart, OnChunk, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, cli_path_for_target, place_from_stored,
};
use kangentic_agent_common::agent::prompt::auto_name::{build_summarize_prompt, title_from_answer};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::answer::{
    ANSWER_STREAM_OUTPUT_BUDGET, StreamLines, run_cli_print_answer,
};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agent_launch::folders::shared_folder_key;
use kangentic_agent_launch::hooks::{McpServerInput, kangentic_mcp_server, start_run_mcp_relay};
use kangentic_agent_launch::launch::{RemoteFileDeclaration, standard_unix_fallback_paths};
use kangentic_agent_launch::terminal::identify_login_failure;
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_domain::agent::{BackgroundCommandSource, BackgroundCommandSupport};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentPermissionEntry, AnswerCapabilities, PermissionMode, RemoteResumeSeed, SessionEvent,
    SessionUsageModel, StoredCliTarget, SubmissionContext, SubmissionContextType,
    TranscriptPageUnavailableReason, TranscriptToolCounts, TranscriptUsage,
};

use super::answer_stream::{CopilotAnswerReducer, extract_copilot_answer};
use super::command_builder::{
    CopilotCommandError, MCP_SERVER, build_copilot_command, copilot_model_flag_value, mcp_config,
};
use super::home::copilot_home_directory;
use super::hooks::remove_copilot_session_config;
use super::project_relocation::migrate_copilot_project_data;
use super::session_state::{
    SESSION_CONFIG_DIR_NAME, is_session_folder_name, kangentic_session_folders,
    locate_copilot_events_file, session_events_file, session_state_dir,
};
use super::stream::{model_of, prettify_model_id};
use super::submission::{
    COPILOT_HISTORY_FILE_NAME, copilot_history_confirms, copilot_history_path,
};
use super::transcript::{
    copilot_transcript_tool_counts, copilot_transcript_usage, parse_copilot_transcript,
    read_copilot_transcript_page,
};
use crate::json::parse;
use crate::text::filled;
use crate::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, Machine, OnAnswerEvent,
    ParsedTranscript, Retrieval, RunRelay, SettingsChangeSpec, SpawnCommandOptions,
    TranscriptSource, blocking, lock,
};

/// `COPILOT_REMOTE_SESSION_FILES`: what a session on a host needs of its session folder.
pub const COPILOT_REMOTE_SESSION_FILES: &[&str] = &[
    "copilot-config/hooks/kangentic.json",
    "copilot-config/settings.json",
    "copilot-config/config.json",
    "copilot-config/mcp-config.json",
    "copilot-mcp.json",
];

/// The config folder a running session was started with.
struct SessionConfig {
    /// Where the session works.
    folder: String,
    config_directory: String,
}

pub struct CopilotAdapter {
    pub(super) services: AgentServices,
    detector: AgentDetector,
    /// By the id of the terminal's session.
    session_configs: Mutex<IndexMap<String, SessionConfig>>,
}

impl CopilotAdapter {
    pub const NAME: &'static str = "copilot";
    pub const DISPLAY_NAME: &'static str = "GitHub Copilot CLI";
    pub const REPORTS_COMPACTION: bool = true;
    pub const SESSION_TYPE: &'static str = "copilot_agent";
    pub const PROCESS_NAMES: &'static [&'static str] = &["copilot", "@github/copilot"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = true;
    /// `resumePromptDelivery` is `typed`. A new session takes its prompt from the command.
    pub const TYPES_RESUME_PROMPT: bool = true;
    /// `kangenticMcp`
    pub const HAS_MCP_PER_SESSION: bool = true;
    pub const BACKGROUND_COMMANDS: BackgroundCommandSupport = BackgroundCommandSupport {
        source: BackgroundCommandSource::Hooks,
        launch_hint: true,
    };
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "copilot";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[
            ".copilot/config.json",
            ".copilot/settings.json",
            ".copilot/mcp-config.json",
        ],
        project: &[],
        private: &[],
    };
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = true;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    pub const ACTIVITY: ActivityDetection = ActivityDetection::HooksAndPty;
    /// `requiresAgentSessionIdForVerification()`
    pub const NEEDS_AGENT_SESSION_ID_TO_VERIFY: bool = false;
    /// `canEscalateOnVerificationFailure()`
    pub const ESCALATES_FAILED_VERIFICATION: bool = false;
    pub const EXIT_SEQUENCE: &'static [&'static str] = &["\u{3}", "/exit\r"];

    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        let machine = &services.machine;
        let mut config = AgentDetectorConfig::new("copilot", Arc::new(parse_copilot_version));
        config.fallback_paths = standard_unix_fallback_paths(
            &*machine.disk,
            machine.platform,
            &machine.home,
            "copilot",
        );
        config.supports_wsl_cli = true;
        Self {
            detector: AgentDetector::new(config, Arc::clone(&services.detection)),
            session_configs: Mutex::default(),
            services,
        }
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Plan, "Plan (Read-Only)"),
            (PermissionMode::DontAsk, "Plan Non-Interactive (CI)"),
            (PermissionMode::Default, "Default (Confirm Actions)"),
            (PermissionMode::AcceptEdits, "Allow File Edits"),
            (PermissionMode::Auto, "Assisted Approvals"),
            (PermissionMode::BypassPermissions, "YOLO (Full Access)"),
        ];
        let entries = entries.map(|(mode, label)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        });
        entries.into()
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

    /// The conversation on a host, to be read from there.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
        session_directory: &str,
    ) -> Vec<String> {
        let platform = self.machine().platform;
        let home = self.config_home_on_host(agent_session_id, cli_target, session_directory);
        let file = home.map(|home| session_events_file(&home, agent_session_id, platform));
        file.into_iter().collect()
    }

    /// The folder of an earlier launch that a resumed session on a host goes on with.
    #[must_use]
    pub fn remote_resume_seed(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
        session_directory: &str,
    ) -> Option<RemoteResumeSeed> {
        let (disk, platform) = (&*self.machine().disk, self.machine().platform);
        let home = self.config_home_on_host(agent_session_id, cli_target, session_directory)?;
        let sessions = platform.dirname(session_directory);
        let folders =
            kangentic_session_folders(disk, platform, &sessions, agent_session_id, Some(&home));
        Some(RemoteResumeSeed {
            source: folders.into_iter().next()?,
            target: session_state_dir(&home, agent_session_id, platform),
        })
    }

    fn config_home_on_host(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
        session_directory: &str,
    ) -> Option<String> {
        let platform = self.machine().platform;
        let is_host = place_from_stored(cli_target).is_some_and(|place| place.is_ssh());
        (is_host && is_session_folder_name(agent_session_id, platform))
            .then(|| platform.join(&[session_directory, SESSION_CONFIG_DIR_NAME]))
    }

    /// `identifyCopilotUserSetupFailure(finalOutput)`
    #[must_use]
    pub fn identify_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
        identify_login_failure(final_output, |line| {
            line == "Error: No authentication information found."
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
    }

    /// `buildCommand(options)`. Writes the session's config folder as well, so it blocks.
    ///
    /// # Errors
    /// When one of its files cannot be written, or a shell cannot carry a path.
    pub fn build_command(
        &self,
        options: &SpawnCommandOptions,
    ) -> Result<String, CopilotCommandError> {
        let command = build_copilot_command(&self.services, options)?;
        if let Some(events_path) = filled(options.events_output_path.as_deref())
            && let Some(session) = filled(options.pty_session_id.as_deref())
        {
            let platform = self.machine().platform;
            let config = SessionConfig {
                folder: options.cwd.clone(),
                config_directory: platform
                    .resolve(&[&platform.dirname(events_path), SESSION_CONFIG_DIR_NAME]),
            };
            lock(&self.session_configs).insert(session.to_owned(), config);
        }
        Ok(command)
    }

    /// `runtime.statusFile.parseEvent(line)`. `parseStatus` never answers, because Copilot tells no usage there.
    #[must_use]
    pub fn parse_event(line: &str) -> Option<SessionEvent> {
        serde_json::from_value(parse(line)?).ok()
    }

    /// Removes the config folder of a session, or of every session in a folder.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        let platform = self.machine().platform;
        let removed: Vec<SessionConfig> = {
            let mut configs = lock(&self.session_configs);
            if let Some(session) = filled(session_id) {
                configs.shift_remove(session).into_iter().collect()
            } else {
                let key = shared_folder_key(directory, platform);
                let of_folder = |_: &String, config: &mut SessionConfig| {
                    shared_folder_key(&config.folder, platform) == key
                };
                configs
                    .extract_if(.., of_folder)
                    .map(|(_, config)| config)
                    .collect()
            }
        };
        for config in removed {
            remove_copilot_session_config(self.machine(), &config.config_directory);
        }
    }

    /// `getSubmissionVerifier(contextType) !== null`
    #[must_use]
    pub const fn verifies_submission(context_type: SubmissionContextType) -> bool {
        matches!(context_type, SubmissionContextType::CommandInjection)
    }

    /// Whether Copilot's list of commands holds the one that was typed. It is in the config folder of the session,
    /// or in the user's own.
    #[must_use]
    pub fn confirm_submission(&self, context: &SubmissionContext) -> bool {
        let SubmissionContext::CommandInjection {
            text,
            cwd,
            cli_target,
            sent_at,
            ..
        } = context
        else {
            return false;
        };
        let expected = js::trim(text);
        if expected.is_empty() {
            return false;
        }
        let machine = self.machine();
        let platform = machine.platform;
        let sent_at =
            sent_at.map_or_else(|| machine.clock.now_ms() as f64, |sent_at| sent_at.get());
        let key = filled(cwd.as_deref()).map(|cwd| shared_folder_key(cwd, platform));
        let mut paths: Vec<String> = {
            let configs = lock(&self.session_configs);
            let of_folder = configs.values().filter(|config| {
                let own_key = || shared_folder_key(&config.folder, platform);
                key.as_ref().is_none_or(|key| *key == own_key())
            });
            of_folder
                .map(|config| platform.join(&[&config.config_directory, COPILOT_HISTORY_FILE_NAME]))
                .collect()
        };
        let place = cli_target
            .as_ref()
            .and_then(Option::as_ref)
            .and_then(place_from_stored);
        paths.push(copilot_history_path(machine, place.as_ref()));
        let mut paths = paths.iter();
        paths.any(|path| copilot_history_confirms(&*machine.disk, path, expected, sent_at))
    }

    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\u{1b}[?25l")
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place, reportedPath)`. `locateResumeHistoryFile` never answers.
    #[must_use]
    pub fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> Option<String> {
        locate_copilot_events_file(self.machine(), agent_session_id, cwd, place, reported_path)
    }

    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        reported_path: Option<&str>,
    ) -> ParsedTranscript {
        let source_path =
            self.locate_session_history_file(agent_session_id, cwd, place, reported_path);
        let entries = source_path.as_deref().map(|path| {
            let most = self.services.limits.parse_window_bytes;
            parse_copilot_transcript(self.machine(), agent_session_id, path, most)
        });
        ParsedTranscript {
            entries: entries.unwrap_or_default(),
            source_path,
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
        match self.locate_session_history_file(agent_session_id, cwd, place, reported_path) {
            Some(path) => {
                read_copilot_transcript_page(self.machine(), agent_session_id, &path, request)
            }
            None => TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing),
        }
    }

    #[must_use]
    pub fn transcript_usage(&self, source: TranscriptSource<'_>) -> Option<TranscriptUsage> {
        copilot_transcript_usage(self.machine(), &self.transcript_path_of(source)?)
    }

    /// `transcriptToolCounts(input)`: of the whole conversation, whatever time the caller asks for.
    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        source: TranscriptSource<'_>,
    ) -> Option<TranscriptToolCounts> {
        copilot_transcript_tool_counts(self.machine(), &self.transcript_path_of(source)?)
    }

    fn transcript_path_of(&self, source: TranscriptSource<'_>) -> Option<String> {
        if let Some(path) = filled(source.transcript_path) {
            return Some(path.to_owned());
        }
        let (id, cwd) = (filled(source.agent_session_id)?, filled(source.cwd)?);
        self.locate_session_history_file(id, cwd, source.place, None)
    }

    /// The model a command names.
    #[must_use]
    pub fn configured_model_from_command(command: &str) -> Option<SessionUsageModel> {
        copilot_model_flag_value(command).map(|id| model_of(&id))
    }

    #[must_use]
    pub fn model_display_name(model_id: &str) -> Option<String> {
        filled(Some(js::trim(model_id))).map(prettify_model_id)
    }

    /// What to type for settings the user changed.
    #[must_use]
    pub fn injection_sequence(change: SettingsChangeSpec<'_>) -> Vec<String> {
        let typed = |command: &str, value: Option<&str>, has_changed: bool| {
            let value = filled(value).filter(|_| has_changed)?;
            Some(format!("{command} {value}"))
        };
        let model = typed("/model", change.model, change.model_changed);
        let effort = typed("/reasoning-effort", change.effort, change.effort_changed);
        model.into_iter().chain(effort).collect()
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
            retrieval: None,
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
    /// # Errors
    /// When the run cannot be prepared or started, or gives no answer.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            cwd: cwd.to_owned(),
            ..CliStart::default()
        };
        let run = AnswerRun(self.services.clone());
        // Copilot goes on when the caller stops waiting, and it still needs its files then.
        going_on(run.finish(prompt.to_owned(), start, options)).await
    }

    /// `onProjectRelocated(oldPath, newPath)`
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        migrate_copilot_project_data(self.machine(), old_path, new_path);
    }

    const fn machine(&self) -> &Machine {
        &self.services.machine
    }
}

/// One question to a Copilot without a terminal, and what is removed after it.
struct AnswerRun(AgentServices);

impl AnswerRun {
    async fn finish(
        self,
        prompt: String,
        mut start: CliStart,
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let targets = &self.0.detection.targets;
        let target = targets.resolve_cli_target(Some(&start.cli_path), true);
        start.cli_target = target.await?;
        // A run elsewhere needs a folder of its own for the bridge to the app's server.
        let has_directory = filled(options.run_directory.as_deref()).is_some();
        let needs_directory = !has_directory && start.cli_target.is_some();
        if options.retrieval.is_some() && needs_directory {
            let run = |directory: String| {
                let options = AnswerOptions {
                    run_directory: Some(directory),
                    ..options
                };
                self.ask(prompt, start, options)
            };
            return self.0.answers.with_answer_run_directory(run).await;
        }
        self.ask(prompt, start, options).await
    }

    async fn ask(
        &self,
        prompt: String,
        mut start: CliStart,
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let machine = self.0.machine.clone();
        let place = start.cli_target.as_ref().map(CliTarget::place).cloned();
        let session_id = uuid::Uuid::new_v4().to_string();
        let search = match options.retrieval {
            Some(retrieval) => {
                let directory = options.run_directory.unwrap_or_else(|| start.cwd.clone());
                let start_relay = Arc::clone(&self.0.start_run_relay);
                let (machine, place) = (machine.clone(), place.clone());
                let prepare = move || {
                    prepare_search(
                        &machine,
                        place.as_ref(),
                        &directory,
                        &retrieval,
                        |directory, events| start_relay(directory, events),
                    )
                };
                Some(blocking(prepare).await?)
            }
            None => None,
        };
        let stream = if options.on_event.is_some() {
            "on"
        } else {
            "off"
        };
        let fixed = [
            "--silent",
            "--output-format",
            "json",
            "--stream",
            stream,
            "--session-id",
            &session_id,
            "--no-ask-user",
        ];
        start.args = fixed.map(str::to_owned).to_vec();
        if let Some(search) = &search {
            let path = cli_path_for_target(&search.config.path, place.as_ref(), machine.platform);
            start
                .args
                .extend(["--additional-mcp-config".to_owned(), format!("@{path}")]);
            let flags = [
                "--allow-tool",
                MCP_SERVER,
                "--available-tools",
                MCP_SERVER,
                "--disable-builtin-mcps",
            ];
            start.args.extend(flags.map(str::to_owned));
        }
        for (flag, value) in [
            ("--model", &options.model),
            ("--reasoning-effort", &options.effort),
        ] {
            if let Some(value) = filled(value.as_deref()) {
                start.args.extend([flag.to_owned(), value.to_owned()]);
            }
        }
        let run = RunCliPrintOptions {
            start,
            prompt,
            extract_raw: Some(Box::new(|stdout| Ok(extract_copilot_answer(stdout)?))),
            on_chunk: options.on_event.map(forward_events),
            output_budget: Some(ANSWER_STREAM_OUTPUT_BUDGET),
            ..RunCliPrintOptions::default()
        };
        let answer = run_cli_print_answer(&self.0.runs, run).await;
        blocking(move || {
            let home = copilot_home_directory(&machine, place.as_ref());
            // What stays is only clutter: the run is over.
            let _ =
                machine
                    .disk
                    .remove_tree(&session_state_dir(&home, &session_id, machine.platform));
            drop(search);
        })
        .await;
        Ok(answer?)
    }
}

/// The file that names the app's server and holds its token. It is there for as long as this lives.
struct SearchConfig {
    machine: Machine,
    path: String,
}

impl Drop for SearchConfig {
    fn drop(&mut self) {
        // Where it could not be written there is none.
        let _ = self.machine.disk.remove_file(&self.path);
    }
}

/// What a run needs to search with the app's own tools.
struct Search {
    config: SearchConfig,
    /// Answers the run's bridge for as long as this lives.
    _relay: Option<RunRelay>,
}

fn prepare_search(
    machine: &Machine,
    place: Option<&CliPlace>,
    directory: &str,
    retrieval: &Retrieval,
    start_relay: impl FnOnce(&str, &str) -> RunRelay,
) -> std::io::Result<Search> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let input = McpServerInput {
        url: &retrieval.url,
        token: &retrieval.token,
        place,
        directory,
    };
    let server = kangentic_mcp_server(disk, platform, input)?;
    // Before the write, which can fail halfway.
    let config = SearchConfig {
        machine: machine.clone(),
        path: platform.join(&[directory, "copilot-answer-mcp.json"]),
    };
    disk.write(&config.path, js::stringify(&mcp_config(&server)).as_bytes())?;
    Ok(Search {
        config,
        _relay: start_run_mcp_relay(directory, platform, Some(&server), start_relay),
    })
}

/// Tells the caller what happens in the run, from the text as it is printed.
fn forward_events(mut on_event: OnAnswerEvent) -> OnChunk {
    let mut stream = StreamLines::default();
    let mut reducer = CopilotAnswerReducer::default();
    Box::new(move |chunk| {
        stream.push(chunk, |line| {
            if let Some(event) = reducer.read(line) {
                on_event(event);
            }
        });
    })
}

/// `parseVersion(raw)` of `CopilotDetector`
#[must_use]
pub fn parse_copilot_version(raw: &str) -> Option<String> {
    static NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^GitHub Copilot CLI\s+", "i"));
    static FULL_STOP: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.\s*$", ""));
    let first_line = raw.split('\n').next().unwrap_or_default();
    let version = FULL_STOP.replace(&NAME.replace(first_line, ""), "");
    filled(Some(js::trim(&version))).map(str::to_owned)
}
