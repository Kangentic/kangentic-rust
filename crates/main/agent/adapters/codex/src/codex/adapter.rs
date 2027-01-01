//! `codex-adapter.ts` and `status-parser.ts`

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_print::{CliRuns, CliStart, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, is_plain_id_name, place_from_stored, place_identity,
};
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, parse_bridge_event_line};
use kangentic_agent_common::agent::prompt::auto_name::{
    build_summarize_prompt, run_cli_print_summarize,
};
use kangentic_agent_launch::answer::run_cli_print_answer;
use kangentic_agent_launch::bounded::bounded_wait;
use kangentic_agent_launch::conversation::{
    CallWindow, MAX_PARSE_SOURCE_BYTES, TranscriptPageRead, TranscriptPageReadRequest,
    TranscriptTailCache,
};
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::launch::{RemoteFileDeclaration, shim_family_key};
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCapabilities, AgentLaunchOptionInfo, AgentPermissionEntry, AnswerCapabilities,
    ExitSequencePause, ExitSequenceStep, Number, PermissionMode, RemoteTranscriptSearch,
    SessionEvent, SpawnFolderTrust, SpawnHookTrust, StoredCliTarget, SubmissionContext,
    TranscriptPageUnavailableReason, TranscriptToolCounts, TranscriptUsage,
};

use super::accounts::CodexAccounts;
use super::capability_discovery::discover_codex_capabilities;
use super::command_builder::{
    CodexFindings, NO_STARTUP_UPDATE_PROMPT_OVERRIDE, build_codex_command, build_codex_env,
    codex_effort_exec_args,
};
use super::command_injection_verifier::CodexRolloutPaths;
use super::config_toml::{CodexConfig, ConfigPaths, normalize_for_compare};
use super::detector::codex_detector;
use super::help_features::CodexHelpFeaturesCache;
use super::hook_manager::remove_legacy_hooks;
use super::hook_trust::{CodexHookTrustCheck, CodexTrustReadTarget, read_host_codex_version};
use super::model_catalog::{
    CATALOG_DISCOVERY_WAIT, CATALOG_TTL_MS, CodexModelCatalogCache, FAILED_READ_RETRY_MS,
};
use super::model_command::{codex_model_command, takes_model_command_arguments};
use super::permissions::codex_permissions;
use super::session_history_parser::CodexHistoryReader;
use super::subagent_usage::{
    CODEX_SUBAGENT_SPAWN_TOOL, CodexSubagentRollouts, ParsedSubagentUsage,
    SubagentTranscriptSignature,
};
use super::transcript_parser::{
    CODEX_PATCH_PATH_FIELD, CODEX_PATCH_TOOL, FoundCodexRollouts, codex_host_rollout_search,
    locate_codex_transcript_file, parse_codex_transcript, read_codex_transcript_page,
};
use super::transcript_usage::{
    CodexResultCursors, codex_transcript_tool_counts, codex_transcript_usage,
};
use crate::Machine;
use crate::json::{Record, parse};
use crate::launch::{
    AnswerError, ConfiguredModel, HistoryParse, ParsedTranscript, SettingsChangeSpec,
    SpawnCommandOptions,
};
use crate::shared::{filled, js_regex, locked, share};

/// Longest a start waits for each thing it reads from Codex.
const SPAWN_READS_SETTLE: Duration = Duration::from_secs(8);

/// How the key of a folder ends, whatever computer it is for.
fn folder_trust_key_end(machine: &Machine, folder: &str) -> String {
    let platform = machine.platform;
    let folder = normalize_for_compare(&platform.resolve(&[folder]), ConfigPaths::Local(platform));
    format!("\n{folder}")
}

/// `folderTrustKey(folder, place)`: one folder for one computer, however a caller writes it.
fn folder_trust_key(machine: &Machine, folder: &str, place: Option<&CliPlace>) -> String {
    let place = place.map_or_else(|| "local".to_owned(), place_identity);
    place + &folder_trust_key_end(machine, folder)
}

/// What the adapter works with. The app makes these once for every agent.
#[derive(Clone)]
pub struct CodexServices {
    pub machine: Machine,
    pub detection: Arc<DetectionServices>,
    pub runs: Arc<CliRuns>,
    /// The program Codex's hooks run.
    pub hook: AgentHook,
    pub tails: Arc<TranscriptTailCache>,
}

/// An answer of `discoverCapabilities`, and how long it counts.
struct KeptCapabilities {
    capabilities: AgentCapabilities,
    at_ms: i64,
    ttl_ms: i64,
}

type CapabilitiesCache = Arc<Mutex<HashMap<String, KeptCapabilities>>>;

/// Codex. The app makes one, because it remembers what it read from each Codex, and which session started with
/// what.
pub struct CodexAdapter {
    services: CodexServices,
    detector: AgentDetector,
    accounts: CodexAccounts,
    config: CodexConfig,
    /// The sessions that may still have hooks an old build wrote into a project.
    hook_holds: SharedFolderHolds,
    hook_trust: CodexHookTrustCheck,
    model_catalog: CodexModelCatalogCache,
    help_features: CodexHelpFeaturesCache,
    capabilities: CapabilitiesCache,
    /// What came of the last write of trust for each folder. It is not known yet for which session that was.
    folder_trust: Mutex<HashMap<String, SpawnFolderTrust>>,
    /// What each command was built with, by the app's id of the session, until the start takes it.
    spawn_hook_trust: Mutex<HashMap<String, SpawnHookTrust>>,
    spawn_folder_trust: Mutex<HashMap<String, SpawnFolderTrust>>,
    history: CodexHistoryReader,
    found_rollouts: FoundCodexRollouts,
    typed_rollouts: CodexRolloutPaths,
    result_cursors: CodexResultCursors,
    subagents: CodexSubagentRollouts,
}

impl fmt::Debug for CodexAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CodexAdapter")
            .finish_non_exhaustive()
    }
}

/// What the adapter says about itself.
impl CodexAdapter {
    pub const NAME: &'static str = "codex";
    pub const DISPLAY_NAME: &'static str = "Codex CLI";
    pub const SESSION_TYPE: &'static str = "codex_agent";
    pub const PROCESS_NAMES: &'static [&'static str] = &["codex", "@openai/codex"];
    pub const HOOKS_RUN_NODE: bool = true;
    pub const REPORTS_RATE_LIMITS: bool = true;
    pub const REPORTS_COMPACTION: bool = true;
    pub const SUPPORTS_CALLER_SESSION_ID: bool = false;
    /// How the message of a resumed session reaches it: `resumePromptDelivery`.
    pub const RESUME_PROMPT_DELIVERY: &'static str = "command-line";
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "codex";
    pub const CAPTURES_INTERACTIVE_SESSION_ID: bool = true;
    /// Each session gets the app's MCP server in its command: `kangenticMcp`.
    pub const KANGENTIC_MCP: &'static str = "per-session";
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    /// The tool that changes files, and the field with the file: `fileChangeTools`.
    pub const FILE_CHANGE_TOOLS: &'static [(&'static str, &'static str)] =
        &[(CODEX_PATCH_TOOL, CODEX_PATCH_PATH_FIELD)];
    /// Where a command in the background is reported: `backgroundCommands.source`.
    pub const BACKGROUND_COMMANDS_SOURCE: &'static str = "session-history";
    pub const BACKGROUND_COMMANDS_LAUNCH_HINT: bool = false;
    /// The images Codex takes by a pasted path.
    pub const PASTED_IMAGE_NATIVE_EXTENSIONS: &'static [&'static str] =
        &["png", "jpg", "jpeg", "gif", "webp"];
    pub const SUBAGENT_SPAWN_TOOL_NAME: &'static str = CODEX_SUBAGENT_SPAWN_TOOL;
    pub const REPORTS_TURN_END: bool = true;
    /// What Codex shows for a paste over [`Self::LONG_PASTE_OVER_CHARACTERS`], as a pattern for JavaScript:
    /// `longPasteShownAs`.
    pub const LONG_PASTE_PATTERN: &'static str = r"\[PastedContent\d+chars\]";
    pub const LONG_PASTE_OVER_CHARACTERS: u32 = 1000;
    /// Its hooks tell what it does, and until they do a silent terminal counts as waiting: `runtime.activity`.
    pub const ACTIVITY: &'static str = "hooks_and_pty";
    pub const FILESYSTEM_MATCH_WITHIN_SPAWN_WINDOW: bool = true;
    /// A terminal nobody typed into has no rollout, and so no id.
    pub const CONVERSATION_STARTS_AT_FIRST_PROMPT: bool = true;
    /// Codex adds to its rollout, and never writes it again.
    pub const HISTORY_IS_FULL_REWRITE: bool = false;
    /// Neither the rollout nor the terminal says whether the hooks work, so silence still counts.
    pub const HISTORY_SUPPRESSES_PTY_FALLBACK: bool = false;
    pub const STREAM_SUPPRESSES_PTY_FALLBACK: bool = false;
    /// A slash command never gets into the rollout, so nobody can tell whether Codex took it.
    pub const CAN_VERIFY_SLASH_SUBMISSION: bool = false;

    /// `permissions`: what every Codex has. [`Self::discover_capabilities`] knows what this one has.
    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        codex_permissions(false)
    }

    /// `launchOptions`, in the language the app runs in. The connector to ChatGPT's apps can stop a start.
    #[must_use]
    pub fn launch_options() -> Vec<AgentLaunchOptionInfo> {
        vec![AgentLaunchOptionInfo {
            id: "disableApps".to_owned(),
            label: t!("Disable ChatGPT Apps"),
            description: t!(
                "Skips Codex's optional ChatGPT Apps connector, which can hang startup. Doesn't touch your global config."
            ),
            default: false,
        }]
    }

    /// `answerCapabilities`
    #[must_use]
    pub fn answer_capabilities() -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: false,
            search: false,
            model: true,
            effort: true,
            default_effort: Some("low".to_owned()),
        }
    }

    /// `remoteFiles()`: what a session changes on a host.
    #[must_use]
    pub const fn remote_files() -> RemoteFileDeclaration {
        RemoteFileDeclaration {
            home: &[".codex/config.toml"],
            project: &[".kangentic/codex-wsl-hook.sh"],
            private: &[],
        }
    }

    /// `getExitSequence()`: Ctrl+C twice. The first ends a turn or clears a draft. A shorter pause can send the
    /// second to a terminal Codex has already left.
    #[must_use]
    pub fn exit_sequence() -> Vec<ExitSequenceStep> {
        let interrupt = || ExitSequenceStep::Keys("\x03".to_owned());
        let pause = ExitSequenceStep::Pause(ExitSequencePause {
            delay_ms: Number::new(400.0),
        });
        vec![interrupt(), pause, interrupt()]
    }

    /// `detectFirstOutput(data)`: Codex hides the cursor when it takes the terminal over.
    #[must_use]
    pub fn detects_first_output(data: &str) -> bool {
        data.contains("\x1b[?25l")
    }

    /// `CodexStatusParser.parseEvent(line)`. `parseStatus` has no counterpart: Codex has no status line.
    #[must_use]
    pub fn parse_event(line: &str) -> Option<SessionEvent> {
        parse_bridge_event_line(line)
    }

    /// `interpolateTemplate(template, variables)`
    #[must_use]
    pub fn interpolate_template(template: &str, variables: &TemplateVars) -> String {
        interpolate_template(template, variables)
    }

    /// `runtime.sessionId.fromHook(hookContext)`: the id in what the start of a session told the hook.
    #[must_use]
    pub fn session_id_from_hook(hook_context: &str) -> Option<String> {
        let context = parse(hook_context).filter(|context| !context.is_null());
        let Some(context) = context else {
            tracing::warn!("[codex] Failed to parse SessionStart hookContext");
            return None;
        };
        let keys = ["session_id", "thread_id", "threadId"];
        let found = keys
            .iter()
            .find_map(|key| context.get(key).filter(|id| !id.is_null()));
        if let Some(id) = found.and_then(|id| id.as_str()) {
            let start = js::first_units(id, 16);
            tracing::info!("[codex] Captured session ID from hook: {start}...");
            return Some(id.to_owned());
        }
        let keys: Vec<&str> = context
            .as_object()
            .into_iter()
            .flat_map(Record::keys)
            .map(String::as_str)
            .collect();
        tracing::warn!(
            "[codex] SessionStart hookContext missing session_id. Keys: {}",
            keys.join(", ")
        );
        None
    }

    /// `runtime.sessionId.fromOutput(data)`: the id Codex shows when it starts, or in the command it offers when it
    /// ends. With capitals, "Session ID" names a conversation that was not kept.
    #[must_use]
    pub fn session_id_from_output(data: &str) -> Option<String> {
        const UUID: &str = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
        let banner = js_regex!(&format!(r"session id:\s+({UUID})"));
        // A command somebody typed does not follow this sentence.
        let summary = js_regex!(
            &format!(r"To continue this session, run:\s+codex\s+resume\s+({UUID})"),
            "i"
        );
        let old_command = js_regex!(r"codex\s+resume\s+(thr_\S+)");
        [banner, summary, old_command]
            .iter()
            .find_map(|pattern| pattern.group(data, 1))
            .map(|id| id.to_string())
    }
}

impl CodexAdapter {
    /// Has to be made once: a second one would read each Codex again.
    #[must_use]
    pub fn new(services: CodexServices) -> Self {
        let CodexServices {
            machine,
            detection,
            runs,
            ..
        } = &services;
        let platform = machine.platform;
        let (off_main, targets) = (
            Arc::clone(&detection.off_main),
            Arc::clone(&detection.targets),
        );
        let help_features = CodexHelpFeaturesCache::new(off_main, targets, platform);
        let capabilities = CapabilitiesCache::default();
        let detector = codex_detector(machine, Arc::clone(detection));
        let (help, kept) = (help_features.clone(), Arc::clone(&capabilities));
        // An update in place leaves the path as it was, and what was read was of the old Codex.
        detector.on_cli_replaced(Some(Arc::new(move |cli_path| {
            help.forget(cli_path);
            locked(&kept).remove(&shim_family_key(cli_path, platform));
        })));
        Self {
            detector,
            accounts: CodexAccounts {
                machine: machine.clone(),
                runs: Arc::clone(runs),
            },
            config: CodexConfig::new(machine.clone()),
            hook_holds: SharedFolderHolds::new(platform),
            hook_trust: CodexHookTrustCheck::new(machine.clone(), Arc::clone(runs)),
            model_catalog: CodexModelCatalogCache::new(machine.clone(), Arc::clone(runs)),
            help_features,
            capabilities,
            folder_trust: Mutex::default(),
            spawn_hook_trust: Mutex::default(),
            spawn_folder_trust: Mutex::default(),
            history: CodexHistoryReader::default(),
            found_rollouts: FoundCodexRollouts::default(),
            typed_rollouts: CodexRolloutPaths::default(),
            result_cursors: CodexResultCursors::default(),
            subagents: CodexSubagentRollouts::default(),
            services,
        }
    }

    const fn machine(&self) -> &Machine {
        &self.services.machine
    }

    fn capabilities_key(&self, cli_path: &str) -> String {
        shim_family_key(cli_path, self.machine().platform)
    }

    /// The read of who is signed in, for the reports about a missing id.
    #[must_use]
    pub const fn accounts(&self) -> &CodexAccounts {
        &self.accounts
    }

    /// `detect(overridePath, options)`. A Codex it finds is asked for its help, its trust in the hooks and its
    /// models, so that the first start does not wait. One an earlier launch found is only shown.
    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        let info = self.detector.detect(override_path, options).await;
        let path = filled(info.path.as_deref()).filter(|_| info.found && !info.remembered);
        let Some(path) = path else {
            return info;
        };
        drop(self.help_features.read(path));
        if info.cli_target.is_none() {
            self.start_trust_read(path, None).await;
            self.model_catalog.start(path, None, false);
            return info;
        }
        // A distro that cannot be read now is never read as this computer.
        let targets = &self.services.detection.targets;
        if let Ok(Some(target)) = targets.resolve_cli_target(Some(path), true).await {
            if let Some(version) = filled(info.version.as_deref()) {
                let read = CodexTrustReadTarget {
                    target: target.clone(),
                    version: version.to_owned(),
                };
                self.start_trust_read(path, Some(read)).await;
            }
            self.model_catalog.start(path, Some(target), false);
        }
        info
    }

    async fn start_trust_read(&self, path: &str, wsl: Option<CodexTrustReadTarget>) {
        let (check, path) = (self.hook_trust.clone(), path.to_owned());
        self.machine()
            .blocking(move |_| check.start(&path, wsl))
            .await;
    }

    /// `invalidateDetectionCache()`
    pub fn invalidate_detection_cache(&self) {
        self.detector.invalidate_cache();
        locked(&self.capabilities).clear();
        self.help_features.clear();
    }

    /// `remoteTranscriptFiles(options)`: the host looks for the rollout, because its name has more than the id.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<RemoteTranscriptSearch> {
        match place_from_stored(cli_target) {
            Some(place @ CliPlace::Ssh(_)) if is_plain_id_name(agent_session_id) => {
                vec![codex_host_rollout_search(
                    self.machine(),
                    agent_session_id,
                    &place,
                )]
            }
            _ => Vec::new(),
        }
    }

    /// `ensureTrust(workingDirectory, place)`: lets Codex start in the folder without asking, and waits until what
    /// [`Self::build_command`] needs was read. What takes longer than eight seconds is left out of the command.
    pub async fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) {
        let outcome = self
            .config
            .ensure_worktree_trust(working_directory, place)
            .await;
        let key = folder_trust_key(self.machine(), working_directory, place);
        locked(&self.folder_trust).insert(key, outcome);

        let help = async {
            if let Some(CliPlace::Ssh(_)) = place {
                return None;
            }
            let found = self.detector.live_found_paths();
            let found: Vec<&str> = found.iter().map(String::as_str).collect();
            self.help_features.settle(&found, SPAWN_READS_SETTLE).await;
            Some(())
        };
        let mut host_help = None;
        if let Some(CliPlace::Ssh(host)) = place
            && let Ok(Some(version)) = read_host_codex_version(host).await
        {
            self.hook_trust.start_on_host(host, &version);
            let (cache, host) = (self.help_features.clone(), host.clone());
            // It goes on when the wait below is over.
            host_help = Some(share(
                async move { cache.read_on_host(&host, &version).await },
            ));
        }
        let host_help = async {
            if let Some(host_help) = host_help {
                bounded_wait(host_help, SPAWN_READS_SETTLE).await;
            }
        };
        tokio::join!(
            self.hook_trust.settle(SPAWN_READS_SETTLE),
            self.model_catalog.settle(SPAWN_READS_SETTLE),
            help,
            host_help,
        );
    }

    /// `acceptedEffort(cliPath, effort, model)`: the effort, when Codex lists it for the model. A value from another
    /// agent would fail every turn.
    fn accepted_effort(&self, options: &SpawnCommandOptions) -> Option<String> {
        let effort = filled(options.effort.as_deref().map(js::trim))?;
        let why = match self.model_catalog.catalog_for(&options.agent_path) {
            Some(catalog) if catalog.accepts_effort(effort, options.model.as_deref()) => {
                return Some(effort.to_owned());
            }
            Some(_) => "Codex does not list it for this model",
            None => "no model list read for this Codex",
        };
        tracing::info!("[codex] effort \"{effort}\" left out: {why}");
        None
    }

    /// `buildCommand(options)`. Reads and changes the disk.
    pub fn build_command(&self, options: &SpawnCommandOptions) -> String {
        let machine = self.machine();
        let path = options.agent_path.as_str();
        let place = options.cli_target.as_ref().map(CliTarget::place);
        let host = match place {
            Some(CliPlace::Ssh(host)) => Some(host.host_id.as_str()),
            _ => None,
        };
        // What was read from a host is kept by the host. Its Codex has no path here.
        let (reading, help_features) = match host {
            Some(host) => (
                self.hook_trust.reading_for_host(host),
                self.help_features.features_for_host(host),
            ),
            None => (
                self.hook_trust.reading_for(path),
                self.help_features.features_for(path),
            ),
        };
        let findings = CodexFindings {
            hook_state_override: reading.state_override,
            hook_set: reading.hook_set,
            help_features,
        };
        let accepted = SpawnCommandOptions {
            effort: self.accepted_effort(options),
            ..options.clone()
        };
        let built = build_codex_command(machine, &self.services.hook, &accepted, &findings);

        let wants_hooks = filled(options.events_output_path.as_deref()).is_some();
        if wants_hooks {
            let root = filled(options.project_root.as_deref()).unwrap_or(&options.cwd);
            self.hook_holds
                .retain(options.pty_session_id.as_deref(), root);
        }
        if let Some(session_id) = filled(options.pty_session_id.as_deref()) {
            let hook_trust = if !wants_hooks {
                SpawnHookTrust::NoHooks
            } else if built.hooks_passed {
                SpawnHookTrust::Confirmed
            } else {
                match reading.trust {
                    // The program of the hooks could not be put in place.
                    SpawnHookTrust::Confirmed => SpawnHookTrust::SetupFailed,
                    trust => trust,
                }
            };
            locked(&self.spawn_hook_trust).insert(session_id.to_owned(), hook_trust);
            let key = folder_trust_key(machine, &options.cwd, place);
            let folder_trust = locked(&self.folder_trust).get(&key).copied();
            let folder_trust = folder_trust.unwrap_or(SpawnFolderTrust::Unknown);
            locked(&self.spawn_folder_trust).insert(session_id.to_owned(), folder_trust);
        }
        built.command
    }

    /// `takeSpawnHookTrust(sessionId)`
    pub fn take_spawn_hook_trust(&self, session_id: &str) -> Option<SpawnHookTrust> {
        locked(&self.spawn_hook_trust).remove(session_id)
    }

    /// `takeSpawnFolderTrust(sessionId)`
    pub fn take_spawn_folder_trust(&self, session_id: &str) -> Option<SpawnFolderTrust> {
        locked(&self.spawn_folder_trust).remove(session_id)
    }

    /// `buildEnv(options)`: the token of the app's MCP server, which other programs could read in the command.
    #[must_use]
    pub fn build_env(options: &SpawnCommandOptions) -> Option<IndexMap<String, String>> {
        build_codex_env(options)
    }

    /// `removeHooks(directory, sessionId)`: takes out the hooks an old build wrote, once no session of the project
    /// is left. Changes the disk.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        if let Some(session_id) = filled(session_id) {
            // A command that was never started is released here too.
            self.take_spawn_hook_trust(session_id);
            self.take_spawn_folder_trust(session_id);
        }
        if let Some(folder) = self.hook_holds.release(session_id, directory) {
            remove_legacy_hooks(self.machine(), &self.services.hook, &folder);
        }
    }

    /// The verifier `getSubmissionVerifier('command-injection')` answers. Any other text has none, so nobody can
    /// tell. Reads the disk.
    #[must_use]
    pub fn is_command_submitted(&self, context: &SubmissionContext) -> bool {
        self.typed_rollouts
            .is_submitted(self.machine(), &self.services.tails, context)
    }

    /// `runtime.sessionHistory.parse`
    #[must_use]
    pub fn parse_session_history(&self, content: &str) -> HistoryParse {
        self.history.parse(self.machine(), content)
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place)`: the rollout of any day. Reads the disk.
    #[must_use]
    pub fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        self.found_rollouts
            .find(self.machine(), agent_session_id, place)
    }

    /// `parseTranscript(agentSessionId, cwd, place)`. Reads the disk.
    #[must_use]
    pub fn parse_transcript(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        let machine = self.machine();
        let Some(path) = locate_codex_transcript_file(machine, agent_session_id, place) else {
            return ParsedTranscript::default();
        };
        ParsedTranscript {
            entries: parse_codex_transcript(
                machine,
                agent_session_id,
                &path,
                MAX_PARSE_SOURCE_BYTES,
            ),
            source_path: Some(path),
        }
    }

    /// `readTranscriptPage(agentSessionId, cwd, request, place)`. Reads the disk.
    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        let machine = self.machine();
        locate_codex_transcript_file(machine, agent_session_id, place).map_or(
            TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing),
            |path| read_codex_transcript_page(machine, agent_session_id, &path, request),
        )
    }

    fn rollout_for(
        &self,
        agent_session_id: Option<&str>,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        self.locate_session_history_file(filled(agent_session_id)?, place)
    }

    /// `transcriptUsage(input)`. Reads the disk.
    #[must_use]
    pub fn transcript_usage(
        &self,
        agent_session_id: Option<&str>,
        place: Option<&CliPlace>,
    ) -> Option<TranscriptUsage> {
        codex_transcript_usage(self.machine(), &self.rollout_for(agent_session_id, place)?)
    }

    /// `transcriptToolCounts(input)`. Reads the disk.
    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        agent_session_id: Option<&str>,
        window: CallWindow,
        place: Option<&CliPlace>,
    ) -> Option<TranscriptToolCounts> {
        let path = self.rollout_for(agent_session_id, place)?;
        codex_transcript_tool_counts(self.machine(), &path, window)
    }

    /// `transcriptToolResultTokens(input)`: about how many tokens the results of each tool took. Reads the disk.
    #[must_use]
    pub fn transcript_tool_result_tokens(
        &self,
        agent_session_id: Option<&str>,
        window: CallWindow,
        place: Option<&CliPlace>,
    ) -> Option<Record> {
        let path = self.rollout_for(agent_session_id, place)?;
        self.result_cursors
            .result_tokens(self.machine(), &path, window)
    }

    /// `statSubagentTranscripts(agentSessionId, cwd, place)`. Reads the disk.
    #[must_use]
    pub fn stat_subagent_transcripts(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<SubagentTranscriptSignature> {
        self.subagents
            .signature(self.machine(), agent_session_id, place)
    }

    /// `parseSubagentUsage(agentSessionId, cwd, place)`. Reads the disk.
    #[must_use]
    pub fn parse_subagent_usage(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> ParsedSubagentUsage {
        self.subagents
            .usage(self.machine(), agent_session_id, place)
    }

    /// `discoverCapabilities(cliPath, forceRefresh)`: the models, efforts and permissions of one Codex.
    ///
    /// An answer with Codex's own list of models counts for as long as that list. One without counts for five
    /// minutes, when Codex gave none, and not at all when it is still being asked.
    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        let clock = &self.machine().clock;
        let key = self.capabilities_key(cli_path);
        if !force_refresh
            && let Some(kept) = locked(&self.capabilities).get(&key)
            && clock.now_ms() - kept.at_ms < kept.ttl_ms
        {
            return kept.capabilities.clone();
        }
        // Whether the list was there. Empty when it was not asked for.
        let from_list = OnceLock::new();
        let help = self.help_features.read(cli_path);
        let read_catalog = async |target: Option<CliTarget>| {
            self.model_catalog.start(cli_path, target, force_refresh);
            let catalog = self
                .model_catalog
                .wait(cli_path, CATALOG_DISCOVERY_WAIT)
                .await;
            from_list.get_or_init(|| catalog.is_some());
            catalog
        };
        let help_of = help.clone();
        let read_model_flag = async { help_of.await.is_some_and(|help| help.model_override) };
        let targets = &self.services.detection.targets;
        let mut capabilities = discover_codex_capabilities(
            self.machine(),
            targets,
            cli_path,
            read_catalog,
            read_model_flag,
        )
        .await;
        let help = help.await;
        if help.is_some_and(|help| help.approve_for_me) {
            capabilities.permissions = Some(codex_permissions(true));
        }
        let ttl_ms = match from_list.get() {
            Some(true) if help.is_some() => Some(CATALOG_TTL_MS),
            Some(true) => Some(FAILED_READ_RETRY_MS),
            // The list may have come after the wait was over, and this answer does not have it.
            Some(false)
                if self.model_catalog.is_settled(cli_path)
                    && self.model_catalog.catalog_for(cli_path).is_none() =>
            {
                Some(FAILED_READ_RETRY_MS)
            }
            _ => None,
        };
        if let Some(ttl_ms) = ttl_ms {
            let kept = KeptCapabilities {
                capabilities: capabilities.clone(),
                at_ms: clock.now_ms(),
                ttl_ms,
            };
            locked(&self.capabilities).insert(key, kept);
        }
        capabilities
    }

    /// `configuredModelFromCommand(command)`: the model the command was started with. The prompt comes after the
    /// setting this stops at.
    #[must_use]
    pub fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        let flags = command
            .split_once(NO_STARTUP_UPDATE_PROMPT_OVERRIDE)
            .map_or(command, |(flags, _)| flags);
        let found = js_regex!(r#"--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#).captures(flags)?;
        let id = (1..=3).find_map(|group| found.get(group))?;
        let id = js::trim(id.as_str());
        (!id.is_empty()).then(|| ConfiguredModel {
            id: id.to_owned(),
            display_name: self.model_display_name(id).unwrap_or_else(|| id.to_owned()),
        })
    }

    /// `modelDisplayName(modelId)`: Codex's own name for a model, from any list that was read.
    #[must_use]
    pub fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.model_catalog.display_name_of(model_id)
    }

    /// `getInjectionSequence(spec)`: the line that switches a running Codex. None for one whose `/model` would open a
    /// list, or whose models are not known. It goes by the Codex that was found last.
    #[must_use]
    pub fn injection_sequence(&self, spec: &SettingsChangeSpec) -> Vec<String> {
        if !takes_model_command_arguments(self.detector.cached_version(None).as_deref()) {
            return Vec::new();
        }
        let path = self.detector.cached_path();
        let catalog = filled(path.as_deref()).and_then(|path| self.model_catalog.catalog_for(path));
        let line = catalog.and_then(|catalog| codex_model_command(spec, &catalog));
        line.into_iter().collect()
    }

    /// The run of `codex exec` for a title or an answer. It may change nothing, and leaves no session behind.
    async fn exec_run(
        &self,
        prompt: String,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<RunCliPrintOptions, AnswerError> {
        let mut args: Vec<String> = [
            "exec",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--ephemeral",
        ]
        .map(str::to_owned)
        .into();
        if let Some(model) = filled(model) {
            args.extend(["--model".to_owned(), model.to_owned()]);
        }
        args.extend(codex_effort_exec_args(effort));
        let targets = &self.services.detection.targets;
        Ok(RunCliPrintOptions {
            start: CliStart {
                cli_path: cli_path.to_owned(),
                args,
                cwd: cwd.to_owned(),
                cli_target: targets.resolve_cli_target(Some(cli_path), true).await?,
                ..CliStart::default()
            },
            prompt,
            ..RunCliPrintOptions::default()
        })
    }

    /// `summarize(prompt, cliPath, cwd, options)`
    ///
    /// # Errors
    /// When the distro of the CLI cannot be read, or the run gives no title.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<String, AnswerError> {
        let prompt = build_summarize_prompt(prompt);
        let run = self.exec_run(prompt, cli_path, cwd, model, effort).await?;
        Ok(run_cli_print_summarize(&self.services.runs, run).await?)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`
    ///
    /// # Errors
    /// When the distro of the CLI cannot be read, or the run gives no answer.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<String, AnswerError> {
        let run = self
            .exec_run(prompt.to_owned(), cli_path, cwd, model, effort)
            .await?;
        Ok(run_cli_print_answer(&self.services.runs, run).await?)
    }

    /// `onWorktreeRemoved(worktreePath, place)`: drops the trust in a folder that is gone.
    pub async fn on_worktree_removed(&self, worktree_path: &str, place: Option<&CliPlace>) {
        // The removal does not always say which computer the worktree was for.
        let end = folder_trust_key_end(self.machine(), worktree_path);
        locked(&self.folder_trust).retain(|key, _| !key.ends_with(&end));
        self.config
            .remove_worktree_trust(worktree_path, place)
            .await;
    }

    /// `sweepRemovedFolderTrust()`
    pub async fn sweep_removed_folder_trust(&self) -> usize {
        self.config.sweep_removed_folder_trust().await
    }

    /// `onProjectRelocated(oldPath, newPath)`: Codex finds a conversation by its id, so only the trust moves.
    pub async fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        self.config.migrate_project_data(old_path, new_path).await;
    }
}
