//! Kimi Code, as the app sees any agent.

use std::sync::{Arc, LazyLock, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions,
};
use kangentic_agent_common::agent::cli::cli_print::{CliStart, PromptVia, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, cli_path_for_target, place_from_stored,
};
use kangentic_agent_common::agent::prompt::auto_name::{
    build_summarize_prompt, run_cli_print_summarize,
};
use kangentic_agent_common::files::is_not_found;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::hooks::{FileChangeTool, kangentic_mcp_relay_env};
use kangentic_agent_launch::launch::{RemoteFileDeclaration, standard_unix_fallback_paths};
use kangentic_shared_domain::agent::{BackgroundCommandSource, BackgroundCommandSupport};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentPermissionEntry, ExitSequencePause, ExitSequenceStep, Number, PermissionMode,
    SessionUsageModel, StoredCliTarget, TranscriptPageUnavailableReason, TranscriptToolCounts,
    TranscriptUsage,
};

use super::command_builder::build_kimi_command;
use super::home::{KimiHome, kimi_main_wire_path};
use super::mcp_config::{
    KimiMcpError, kimi_project_mcp_config_problem, remove_kimi_project_mcp_config,
};
use super::session_history::KimiHistoryParser;
use super::session_index::kimi_session_ids_in_folder;
use super::subagents::{
    KIMI_SUBAGENT_TOOL, parse_kimi_subagent_usage, stat_kimi_subagent_transcripts,
};
use super::transcript::{
    parse_kimi_transcript, parse_kimi_transcript_window, read_kimi_transcript_page,
};
use super::transcript_usage::{kimi_transcript_tool_counts, kimi_transcript_usage};
use super::wire::content_parts_text;
use crate::json::{parse_record, text};
use crate::text::{filled, lines};
use crate::{
    ActivityDetection, AgentServices, AnswerError, Machine, ParsedSubagentUsage, ParsedTranscript,
    ParsedTranscriptWindow, RemoteTranscriptIndex, SessionIdSearch, SpawnCommandOptions,
    SubagentTranscriptSignature, TranscriptSource, blocking, lock,
};

/// A folder with nothing in it. Kimi Code looks here for the data of the older Kimi CLI, and offers no move of it.
const MIGRATION_OFF_SOURCE: &str = ".kangentic-no-kimi-cli-data";

const SESSION_ID: &str = "(session_[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|[0-9A-HJKMNP-TV-Z]{26}(?![0-9A-Za-z]))";

pub struct KimiAdapter {
    pub(super) services: AgentServices,
    pub(super) home: Arc<KimiHome>,
    detector: AgentDetector,
    mcp_holds: SharedFolderHolds,
    /// Held while the project's file and its holds change together, which the original does in one turn. Without it,
    /// a session that ends could take out what one that starts has just written.
    project_file: Mutex<()>,
}

impl KimiAdapter {
    pub const NAME: &'static str = "kimi";
    pub const DISPLAY_NAME: &'static str = "Kimi Code";
    pub const REPORTS_COMPACTION: bool = true;
    pub const SESSION_TYPE: &'static str = "kimi_agent";
    pub const PROCESS_NAMES: &'static [&'static str] = &["kimi", "@moonshot-ai/kimi-code"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = false;
    pub const CAPTURES_INTERACTIVE_SESSION_ID: bool = true;
    /// `resumePromptDelivery` and `freshPromptDelivery` are both `typed`.
    pub const TYPES_PROMPTS: bool = true;
    /// `kangenticMcp`. The original answers `shared-folder` when no node runs the relay, which always runs here.
    pub const HAS_MCP_PER_SESSION: bool = true;
    pub const BACKGROUND_COMMANDS: BackgroundCommandSupport = BackgroundCommandSupport {
        source: BackgroundCommandSource::SessionHistory,
        launch_hint: false,
    };
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "kimi";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[],
        project: &[".kimi-code/mcp.json", ".kangentic/kimi-wsl-hook.sh"],
        private: &[],
    };
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::Default;
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    pub const SUBAGENT_SPAWN_TOOL_NAME: &'static str = KIMI_SUBAGENT_TOOL;
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    pub const ACTIVITY: ActivityDetection = ActivityDetection::HooksAndPty;
    /// `runtime.sessionId.conversationStartsAtFirstPrompt`
    pub const CONVERSATION_STARTS_AT_FIRST_PROMPT: bool = true;
    /// `runtime.sessionHistory.isFullRewrite`
    pub const SESSION_HISTORY_IS_FULL_REWRITE: bool = false;

    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        let mut config = AgentDetectorConfig::new("kimi", Arc::new(parse_kimi_version));
        config.fallback_paths = fallback_paths(&services.machine);
        config.supports_wsl_cli = true;
        Self {
            home: Arc::new(KimiHome::new(services.machine.clone())),
            detector: AgentDetector::new(config, Arc::clone(&services.detection)),
            mcp_holds: SharedFolderHolds::new(services.machine.platform),
            project_file: Mutex::default(),
            services,
        }
    }

    /// What the adapter reads in Kimi's own folder.
    #[must_use]
    pub const fn home(&self) -> &Arc<KimiHome> {
        &self.home
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Plan, "Plan (Read-Only)"),
            (PermissionMode::Default, "Always Ask"),
            (PermissionMode::Auto, "Ask When Needed (YOLO)"),
            (PermissionMode::BypassPermissions, "Never Ask (Auto)"),
        ];
        let entries = entries.map(|(mode, label)| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        });
        entries.into()
    }

    #[must_use]
    pub fn file_change_tools() -> Vec<FileChangeTool> {
        let tools = ["Write", "Edit"].map(|tool| FileChangeTool {
            tool: tool.to_owned(),
            path_field: "path".to_owned(),
        });
        tools.into()
    }

    /// The conversation on a host, to be read from there.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh);
        let directory = place.and_then(|place| {
            self.home
                .find_session_directory(agent_session_id, Some(&place))
        });
        let path = directory.map(|directory| kimi_main_wire_path(&directory, self.platform()));
        path.into_iter().collect()
    }

    #[must_use]
    pub fn remote_transcript_index(
        &self,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Option<RemoteTranscriptIndex> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh)?;
        Some(RemoteTranscriptIndex {
            path: self.home.session_index_path(Some(&place)),
            folder: cli_path_for_target(cwd, Some(&place), self.platform()),
            session_ids_in: kimi_session_ids_in_folder,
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

    /// Whether Kimi can reach a model: it is signed in, or its config names one. `None` when that cannot be read.
    pub async fn probe_auth(&self, cli_path: &str) -> Option<bool> {
        let targets = &self.services.detection.targets;
        let target = targets
            .resolve_cli_target(Some(cli_path), true)
            .await
            .ok()?;
        let home = Arc::clone(&self.home);
        blocking(move || home.is_signed_in(target.as_ref().map(CliTarget::place))).await
    }

    /// `buildCommand(options)`. Writes the project's MCP file as well, so it blocks.
    ///
    /// # Errors
    /// When that file cannot be written.
    pub fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, KimiMcpError> {
        let _changing = lock(&self.project_file);
        let command = build_kimi_command(&self.services, options)?;
        if options.mcp_connection().is_some() {
            let session = options.pty_session_id.as_deref();
            self.mcp_holds.retain(session, &options.cwd);
        }
        Ok(command)
    }

    #[must_use]
    pub fn build_env(&self, options: &SpawnCommandOptions) -> IndexMap<String, String> {
        let fixed = [
            ("KIMI_CODE_TRUST_WORKSPACE", "1"),
            ("KIMI_CODE_NO_AUTO_UPDATE", "1"),
            ("KIMI_SHARE_DIR", MIGRATION_OFF_SOURCE),
        ];
        let owned = |(name, value): (&str, &str)| (name.to_owned(), value.to_owned());
        let mut env = IndexMap::from(fixed.map(owned));
        if let Some(server) = options.mcp_connection() {
            env.extend(kangentic_mcp_relay_env(server.url, server.token));
        }
        if let Some(effort) = filled(options.effort.as_deref().map(js::trim)) {
            env.extend([owned(("KIMI_MODEL_THINKING_EFFORT", effort))]);
        }
        env
    }

    #[must_use]
    pub fn kangentic_mcp_blocked_reason(&self, working_directory: &str) -> Option<String> {
        kimi_project_mcp_config_problem(&*self.machine().disk, self.platform(), working_directory)
    }

    /// `runtime.activity.detectIdle(data)`: whether the input line of Kimi is the last thing shown.
    #[must_use]
    pub fn detect_idle(data: &str) -> bool {
        static ESCAPES: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"\x1b\[[0-9;?]*[a-zA-Z]", "g"));
        static PROMPT: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"(?:^|\n)\s*[>❯]\s*$", ""));
        PROMPT.is_match(&ESCAPES.replace_all(data, ""))
    }

    /// `runtime.sessionId.fromOutput(data)`
    #[must_use]
    pub fn session_id_from_output(data: &str) -> Option<String> {
        static BANNER: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(&format!(r"Session:\s+{SESSION_ID}"), ""));
        static RESUME: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(&format!(r"kimi\s+-r\s+{SESSION_ID}"), ""));
        let found = BANNER.group(data, 1).or_else(|| RESUME.group(data, 1));
        found.map(str::to_owned)
    }

    /// `runtime.sessionId.fromFilesystem(options)`
    pub async fn session_id_from_filesystem(&self, search: &SessionIdSearch) -> Option<String> {
        let ceiling_ms = self.services.limits.session_id_capture_ceiling_ms;
        self.home.capture_session_id(search, ceiling_ms).await
    }

    /// `runtime.sessionHistory.createParse(options)`
    #[must_use]
    pub fn session_history_parser(&self, reports_background_commands: bool) -> KimiHistoryParser {
        let detail_cap = self.services.limits.hook_detail_cap;
        KimiHistoryParser::new(
            Arc::clone(&self.home),
            detail_cap,
            reports_background_commands,
        )
    }

    /// Takes the app's server out of the folder once no session of it is left.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        let _changing = lock(&self.project_file);
        if let Some(folder) = self.mcp_holds.release(session_id, directory) {
            remove_kimi_project_mcp_config(&*self.machine().disk, self.platform(), &folder);
        }
    }

    #[must_use]
    pub fn exit_sequence() -> Vec<ExitSequenceStep> {
        vec![
            ExitSequenceStep::Keys("\u{1b}".to_owned()),
            ExitSequenceStep::Pause(ExitSequencePause {
                delay_ms: Number::new(400.0),
            }),
            ExitSequenceStep::Keys("/exit\r".to_owned()),
        ]
    }

    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\u{1b}[?25l")
    }

    /// The model a command names.
    #[must_use]
    pub fn configured_model_from_command(&self, command: &str) -> Option<SessionUsageModel> {
        static MODEL: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(r#"(?:^|\s)--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#, "")
        });
        let found = MODEL.captures(command)?;
        let id = (1..=3).find_map(|group| found.get(group))?;
        let id = filled(Some(js::trim(id.as_str())))?;
        Some(SessionUsageModel {
            id: id.to_owned(),
            display_name: self.model_display_name(id).unwrap_or_else(|| id.to_owned()),
            effort: None,
            reported_by_agent: None,
        })
    }

    #[must_use]
    pub fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.home.model_by_alias(model_id)?.display_name
    }

    #[must_use]
    pub fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        self.home.locate_wire_file(agent_session_id, place)
    }

    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        let source_path = self.home.locate_wire_file(agent_session_id, place);
        let entries = source_path.as_deref().map(|path| {
            let most = self.services.limits.parse_window_bytes;
            parse_kimi_transcript(self.machine(), agent_session_id, path, most)
        });
        ParsedTranscript {
            entries: entries.unwrap_or_default(),
            source_path,
        }
    }

    #[must_use]
    pub fn parse_transcript_window(
        &self,
        agent_session_id: &str,
        start_byte: u64,
        max_bytes: u64,
        place: Option<&CliPlace>,
    ) -> ParsedTranscriptWindow {
        match self.home.locate_wire_file(agent_session_id, place) {
            Some(path) => parse_kimi_transcript_window(
                self.machine(),
                agent_session_id,
                &path,
                start_byte,
                max_bytes,
            ),
            None => ParsedTranscriptWindow::without_source(start_byte),
        }
    }

    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        match self.home.locate_wire_file(agent_session_id, place) {
            Some(path) => {
                read_kimi_transcript_page(self.machine(), agent_session_id, &path, request)
            }
            None => TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing),
        }
    }

    #[must_use]
    pub fn transcript_usage(&self, source: TranscriptSource<'_>) -> Option<TranscriptUsage> {
        kimi_transcript_usage(self.machine(), &self.transcript_path_of(source)?)
    }

    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        source: TranscriptSource<'_>,
        since_ms: Option<i64>,
        until_ms: Option<i64>,
    ) -> Option<TranscriptToolCounts> {
        let path = self.transcript_path_of(source)?;
        kimi_transcript_tool_counts(self.machine(), &path, since_ms, until_ms)
    }

    fn transcript_path_of(&self, source: TranscriptSource<'_>) -> Option<String> {
        filled(source.agent_session_id)
            .and_then(|id| self.home.locate_wire_file(id, source.place))
            .or_else(|| filled(source.transcript_path).map(str::to_owned))
    }

    #[must_use]
    pub fn stat_subagent_transcripts(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<SubagentTranscriptSignature> {
        let directory = self.home.find_session_directory(agent_session_id, place)?;
        stat_kimi_subagent_transcripts(self.machine(), &directory)
    }

    #[must_use]
    pub fn parse_subagent_usage(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> ParsedSubagentUsage {
        match self.home.find_session_directory(agent_session_id, place) {
            Some(directory) => {
                let main_wire = kimi_main_wire_path(&directory, self.platform());
                parse_kimi_subagent_usage(self.machine(), &directory, &main_wire)
            }
            None => ParsedSubagentUsage {
                directory_present: false,
                complete: true,
                source_path: String::new(),
                turns: Vec::new(),
                spawn_links: Vec::new(),
            },
        }
    }

    /// Whether Kimi's list says the user deleted the conversation.
    #[must_use]
    pub fn prove_conversation_gone(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> bool {
        self.home.session_deleted(agent_session_id, place)
    }

    /// `summarize(prompt, cliPath, cwd, options)`: a short name for a text.
    ///
    /// # Errors
    /// When the CLI cannot be started, or gives no name.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
    ) -> Result<String, AnswerError> {
        static LINE_ENDS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s*\r?\n\s*", "g"));
        let targets = &self.services.detection.targets;
        let model = filled(model).map(|model| ["--model", model]);
        let fixed = ["--output-format", "stream-json", "-p"];
        let args = model.iter().flatten().chain(&fixed);
        let options = RunCliPrintOptions {
            start: CliStart {
                cli_path: cli_path.to_owned(),
                args: args.map(|argument| (*argument).to_owned()).collect(),
                cwd: cwd.to_owned(),
                cli_target: targets.resolve_cli_target(Some(cli_path), true).await?,
                ..CliStart::default()
            },
            prompt: LINE_ENDS.replace_all(&build_summarize_prompt(prompt), " "),
            prompt_via: PromptVia::Argument,
            extract_raw: Some(Box::new(|stdout| Ok(last_assistant_text(stdout)))),
            ..RunCliPrintOptions::default()
        };
        Ok(run_cli_print_summarize(&self.services.runs, options).await?)
    }

    const fn machine(&self) -> &Machine {
        &self.services.machine
    }

    const fn platform(&self) -> Platform {
        self.services.machine.platform
    }
}

impl KimiHome {
    /// The part of `probeAuth` that reads the disk.
    #[must_use]
    pub fn is_signed_in(&self, place: Option<&CliPlace>) -> Option<bool> {
        match self
            .machine
            .disk
            .names_in(&self.credentials_directory(place))
        {
            Ok(names) if names.iter().any(|name| name.ends_with(".json")) => return Some(true),
            Err(error) if !is_not_found(&error) => return None,
            _ => {}
        }
        Some(!self.config(place).models.is_empty())
    }
}

/// `lastAssistantText(stdout)`: the last thing the agent said in a run that prints JSON lines.
#[must_use]
pub fn last_assistant_text(stdout: &str) -> String {
    let said = lines(stdout).filter_map(|line| {
        let record = parse_record(line)?;
        if text(&record, "role") != Some("assistant") {
            return None;
        }
        content_parts_text(record.get("content")?)
    });
    said.last().unwrap_or_default()
}

/// `parseKimiVersion(raw)`. `None` for the older Kimi CLI, which is another program.
#[must_use]
pub fn parse_kimi_version(raw: &str) -> Option<String> {
    static OLD_CLI: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^kimi(?:-cli)?,\s*version\b", "i"));
    static VERSION: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^(?:kimi(?:-code)?\s+)?v?(\d+\.\d+\.\d+\S*)", "i"));
    let text = js::trim(raw);
    if OLD_CLI.is_match(text) {
        return None;
    }
    VERSION.group(text, 1).map(str::to_owned)
}

fn fallback_paths(machine: &Machine) -> Vec<String> {
    let platform = machine.platform;
    let own = |program: &str| platform.join(&[&machine.home, ".kimi-code", "bin", program]);
    if platform.is_windows() {
        return vec![own("kimi.exe")];
    }
    let mut paths = vec![own("kimi")];
    paths.extend(standard_unix_fallback_paths(
        &*machine.disk,
        platform,
        &machine.home,
        "kimi",
    ));
    paths
}
