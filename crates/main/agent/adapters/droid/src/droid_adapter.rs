//! `droid-adapter.ts`: Factory's Droid.
//!
//! What the original answers with nothing is not here: it checks no submission, types no change of settings, and has no
//! folder to trust. Its wait for `node` and the branch without it are gone, because the app's hooks are its own
//! program.

use std::fmt;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_print::{
    CliRuns, CliStart, PromptVia, RunCliPrintOptions,
};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTargets, is_plain_id_name, place_from_stored,
};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::prompt::auto_name::{
    build_summarize_prompt, run_cli_print_summarize,
};
use kangentic_agent_launch::accounts::KeyFileAccountSupport;
use kangentic_agent_launch::answer::run_cli_print_answer;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::launch::RemoteFileDeclaration;
use kangentic_i18n::t;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, AgentLiveTelemetryUnsupported,
    AnswerCapabilities, PermissionMode, StoredCliTarget,
};

use super::capability_discovery::{DroidCapabilities, droid_help_reader};
use super::command_builder::{DROID_HOOK_SETTINGS_FILE, DroidCommandLines, droid_mcp_wiring};
use super::detector::droid_detector;
use super::project_relocation::migrate_droid_project_data;
use super::session_id_capture::{capture_session_id_from_filesystem, locate_session_file};
use super::transcript_parser::*;
use crate::Machine;
use crate::adapter::*;

pub const DROID: AgentDeclaration = AgentDeclaration {
    name: "droid",
    display_name: "Droid",
    session_type: "droid_agent",
    process_names: &["droid"],
    remote_cli_name: "droid",
    key_env_vars: &["FACTORY_API_KEY"],
    kangentic_mcp: AgentDetectionInfoKangenticMcp::PerSession,
    supports_caller_session_id: false,
    captures_interactive_session_id: true,
    resume_prompt_delivery: ResumePromptDelivery::CommandLine,
    reports_compaction: true,
    reports_agent_start: true,
    takes_system_prompt: true,
    supports_wsl_cli: true,
    reports_turn_end: true,
    // An Esc ends a turn, and no hook says so.
    idle_prompt_ends_open_turn: true,
    follows_session_start_moves: true,
    activity: ActivityDetection::HooksAndPty,
    permissions: &[
        (PermissionMode::Plan, "Spec Mode (Plan First)"),
        (PermissionMode::Default, "Default (Ask for Each Action)"),
        (PermissionMode::AcceptEdits, "Auto Low (Safe Edits)"),
        (PermissionMode::Auto, "Auto Medium (Local Development)"),
        (
            PermissionMode::BypassPermissions,
            "Auto High (Push and Deploy)",
        ),
    ],
    default_permission: PermissionMode::Default,
    exit_sequence: &["\x03", "/quit\r"],
};

/// What a Droid on a host reads and writes there. The user's own `mcp.json` is only read.
pub const DROID_REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
    home: &[".factory/mcp.json"],
    project: &[".factory/mcp.json", ".kangentic/droid-wsl-hook.sh"],
    private: &[],
};

/// The files of a session's folder that have to be on the host before Droid starts.
pub const DROID_REMOTE_SESSION_FILES: [&str; 1] = [DROID_HOOK_SETTINGS_FILE];

/// [`DroidAdapter::detect_first_output`], for the terminal host, which has no adapter.
#[must_use]
pub fn shows_droid(data: &str) -> bool {
    data.contains("\x1b[?25l")
}

/// The flags of a run without a terminal.
#[must_use]
pub fn droid_exec_model_args(choice: HeadlessModel<'_>) -> Vec<String> {
    let flags = [("--model", choice.model), ("-r", choice.effort)];
    let given = flags
        .into_iter()
        .filter_map(|(flag, value)| Some([flag, value.filter(|value| !value.is_empty())?]));
    given.flatten().map(str::to_owned).collect()
}

/// Droid. The app has one.
pub struct DroidAdapter {
    machine: Machine,
    detector: AgentDetector,
    command_builder: DroidCommandLines,
    /// The sessions that use the `mcp.json` of each folder. The app's entry stays until the last one ends.
    mcp_holds: SharedFolderHolds,
    capabilities: DroidCapabilities,
    targets: Arc<CliTargets>,
    runs: Arc<CliRuns>,
}

impl fmt::Debug for DroidAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DroidAdapter")
            .finish_non_exhaustive()
    }
}

impl DroidAdapter {
    /// `hook` is the app's hook program, and `config_path` its settings file. It looks for the folders of nvm, so it
    /// blocks.
    #[must_use]
    pub fn new(
        machine: Machine,
        services: Arc<DetectionServices>,
        runs: Arc<CliRuns>,
        hook: AgentHook,
        config_path: String,
    ) -> Self {
        let (off_main, targets) = (
            Arc::clone(&services.off_main),
            Arc::clone(&services.targets),
        );
        let read_help = droid_help_reader(off_main, Arc::clone(&targets), machine.platform);
        Self {
            detector: droid_detector(&machine, services),
            command_builder: DroidCommandLines::new(machine.clone(), hook, config_path),
            mcp_holds: SharedFolderHolds::new(machine.platform),
            capabilities: DroidCapabilities::new(read_help),
            targets,
            runs,
            machine,
        }
    }

    /// Each account is a file with a key. The CLI's own login is one for the whole computer.
    #[must_use]
    pub fn accounts(&self) -> KeyFileAccountSupport {
        DROID.key_file_accounts()
    }

    /// The conversation of a Droid on a host, to copy here.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh);
        let place = place.filter(|_| is_plain_id_name(agent_session_id));
        let file = place.map(|place| {
            droid_transcript_file_path(&self.machine, agent_session_id, cwd, Some(&place))
        });
        file.into_iter().collect()
    }

    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        self.detector.detect(override_path, options).await
    }

    #[must_use]
    pub const fn detector(&self) -> &AgentDetector {
        &self.detector
    }

    /// The command that starts a session. It writes files, so it blocks.
    #[must_use]
    pub fn build_command(&self, options: &SpawnCommandOptions) -> String {
        let command = self.command_builder.build(options);
        if droid_mcp_wiring(options).is_some() {
            let session_id = options.pty_session_id.as_deref();
            self.mcp_holds.retain(session_id, &options.cwd);
        }
        command
    }

    /// The variables of a session that reach the app's MCP server. They are never in a file.
    #[must_use]
    pub fn build_env(&self, options: &SpawnCommandOptions) -> Option<IndexMap<String, String>> {
        self.command_builder.environment(options)
    }

    /// Takes the app's entry out of the folder's `mcp.json` when its last session ends. Without a session, all of them
    /// have.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        if let Some(folder) = self.mcp_holds.release(session_id, directory) {
            self.command_builder.remove_mcp_config(&folder);
        }
    }

    /// Droid shows neither the model nor the tokens to the app.
    #[must_use]
    pub fn live_telemetry_unsupported(&self) -> AgentLiveTelemetryUnsupported {
        AgentLiveTelemetryUnsupported {
            unavailable_label: t!("Telemetry: TUI only"),
            unavailable_title: t!(
                "Droid does not stream live telemetry to Kangentic.\nRun /cost or /context inside the Droid TUI to see model, tokens, and cost.\nTracked upstream: Factory-AI/factory (see docs/integrations/agents/droid.md)."
            ),
        }
    }

    /// Droid hides the cursor when it takes the terminal over.
    #[must_use]
    pub fn detect_first_output(&self, data: &str) -> bool {
        shows_droid(data)
    }

    /// The id of a conversation whose hooks said none.
    pub async fn capture_session_id(
        &self,
        spawned_at_ms: i64,
        cwd: &str,
        cli_target: Option<&StoredCliTarget>,
    ) -> Option<String> {
        let place = cli_target.and_then(place_from_stored);
        capture_session_id_from_filesystem(&self.machine, spawned_at_ms, cwd, place.as_ref()).await
    }

    /// The file of a conversation. It waits for one that is not there yet. One of a host is a copy, and waiting would
    /// not bring it.
    pub async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        if !place.is_some_and(CliPlace::is_ssh) {
            return locate_session_file(&self.machine, agent_session_id, cwd, place).await;
        }
        let arrived = droid_transcript_file_path(&self.machine, agent_session_id, cwd, place);
        let look = move |machine: &Machine| machine.disk.exists(&arrived).then_some(arrived);
        self.machine.blocking(look).await
    }

    /// The conversation, and the file it is from. It blocks.
    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        let source_path = droid_transcript_file_path(&self.machine, agent_session_id, cwd, place);
        ParsedTranscript {
            entries: parse_droid_transcript(&self.machine, agent_session_id, &source_path),
            source_path,
        }
    }

    /// One page of the conversation. It blocks.
    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        cwd: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        let path = droid_transcript_file_path(&self.machine, agent_session_id, cwd, place);
        read_droid_transcript_page(&self.machine, agent_session_id, &path, request)
    }

    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        self.capabilities.discover(cli_path, force_refresh).await
    }

    async fn headless_start(
        &self,
        cli_path: &str,
        cwd: &str,
        choice: HeadlessModel<'_>,
    ) -> Result<CliStart, HeadlessRunError> {
        let mut args = ["exec", "-o", "text"].map(str::to_owned).to_vec();
        args.extend(droid_exec_model_args(choice));
        Ok(CliStart {
            cli_path: cli_path.to_owned(),
            args,
            cwd: cwd.to_owned(),
            cli_target: self
                .targets
                .resolve_cli_target(Some(cli_path), true)
                .await?,
            ..CliStart::default()
        })
    }

    /// A title for a text.
    ///
    /// # Errors
    /// When the run fails or says nothing.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        choice: HeadlessModel<'_>,
    ) -> Result<String, HeadlessRunError> {
        let options = RunCliPrintOptions {
            start: self.headless_start(cli_path, cwd, choice).await?,
            prompt: build_summarize_prompt(prompt),
            prompt_via: PromptVia::Argument,
            ..RunCliPrintOptions::default()
        };
        Ok(run_cli_print_summarize(&self.runs, options).await?)
    }

    /// An effort that is not chosen is left to the model.
    #[must_use]
    pub const fn answer_capabilities(&self) -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: false,
            search: false,
            model: true,
            effort: true,
            default_effort: None,
        }
    }

    /// The answer to a question that brings its own facts. It is piped, because it is longer than a command line of
    /// Windows can be.
    ///
    /// # Errors
    /// When the run fails or says nothing.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        choice: HeadlessModel<'_>,
    ) -> Result<String, HeadlessRunError> {
        let options = RunCliPrintOptions {
            start: self.headless_start(cli_path, cwd, choice).await?,
            prompt: prompt.to_owned(),
            ..RunCliPrintOptions::default()
        };
        Ok(run_cli_print_answer(&self.runs, options).await?)
    }

    /// Takes the conversations along when a project moves. It blocks.
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        migrate_droid_project_data(&self.machine, old_path, new_path);
    }
}
