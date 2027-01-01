//! `opencode-adapter.ts`: how the app starts OpenCode, and what it knows of the sessions it started.
//!
//! What it says of a terminal that ended is in [`identify_open_code_user_setup_failure`] and
//! [`describe_open_code_startup_failure`], and what a status file holds in [`parse_open_code_status`].
//!
//! [`identify_open_code_user_setup_failure`]: super::identify_open_code_user_setup_failure
//! [`describe_open_code_startup_failure`]: super::describe_open_code_startup_failure
//! [`parse_open_code_status`]: super::parse_open_code_status

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{AgentDetector, AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, host_path_for_target, place_from_stored, target_of_place,
};
use kangentic_agent_common::agent::hooks::hook_utils::parse_bridge_event_line;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::folders::SharedFolderHolds;
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_agent_launch::launch::RemoteFileDeclaration;
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_i18n::t;
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_types::{
    AgentCapabilities, AgentExecutionServer, AgentLiveTelemetryUnsupported, AgentPermissionEntry,
    AgentRemoteExecutionInfo, AgentRemoteExecutionInfoAuthKind,
    AgentRemoteExecutionInfoWorkingDirectoryScope, AnswerCapabilities, Is, Number, OrUnknown,
    PermissionMode, RemoteServerStatus, ResolvedExecutionTarget, SessionEvent, SessionIdCreation,
    SessionIdHookLoadEvidence, SessionIdStoreEvidence, SpawnPluginMajor, StoredCliTarget,
};
use tokio::task::spawn_blocking;

use super::command::{
    OpenCodeCommandBuilder, OpenCodeCommandError, activity_plugin_root, installs_activity_plugin,
    open_code_model_from_command, runs_activity_plugin,
};
use super::discovery::OpenCodeDiscovery;
use super::distro::DistroSessions;
use super::history::{
    OpenCodeSessionStore, OpenCodeStore, SessionIdCapture, open_code_data_home, open_code_db_path,
};
use super::host::{HostVersions, first_line_of};
use super::inventory::OpenCodeModelInventoryCache;
use super::plugin::{
    LOAD_MARKER_CLOCK_SLACK_MS, LOAD_MARKER_DISTRO_CLOCK_SLACK_MS, read_plugin_load_evidence,
    remove_hooks,
};
use super::relocation::migrate_open_code_project_data;
use super::remote::probe_open_code_server;
use super::remote_v2::{create_open_code_v2_session, probe_open_code_v2_server};
use super::session_id::OpenCodeSessionIds;
use super::subagents::{OPENCODE_V1_SUBAGENT_TOOL, OPENCODE_V2_SUBAGENT_TOOL};
use super::version::{
    OPENCODE_REMOTE_NEEDS_SERVER_FLAG, is_open_code_v2, open_code_detector,
    open_code_has_server_flag, open_code_major_version, open_code_spawn_wires_v2,
    open_code_takes_new_session_id,
};
use crate::js;
use crate::spawn::{AdapterServices, SpawnOptions, full};

const REMOTE_MODE_CAVEAT: &str = "The server is the authority for providers, models, and MCP tools in remote mode. The Kangentic MCP server and the activity-tracking plugin are not available for remote OpenCode sessions - the terminal has no way to push local config into an already-running server. Remote mode needs the same major version on both ends, and OpenCode 2.2.5 or later for OpenCode 2.";

/// The model a command names, and what to call it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredModel {
    pub id: String,
    pub display_name: String,
}

fn held<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `OpenCodeAdapter`. The app has one. Its functions that are not `async` read files and block.
pub struct OpenCodeAdapter {
    pub(super) services: AdapterServices,
    pub(super) store: Arc<OpenCodeStore>,
    pub(super) detector: Arc<AgentDetector>,
    pub(super) distros: DistroSessions,
    builder: OpenCodeCommandBuilder,
    discovery: OpenCodeDiscovery,
    models: OpenCodeModelInventoryCache,
    session_ids: OpenCodeSessionIds,
    hosts: HostVersions,
    hook_holds: SharedFolderHolds,
    /// Which plugin the command of a terminal wired, until somebody asks.
    plugin_majors: Mutex<HashMap<String, SpawnPluginMajor>>,
    /// The folders whose session runs on a server, in the order they were started.
    remote_targets: Mutex<IndexMap<String, ResolvedExecutionTarget>>,
    /// The servers that answered as OpenCode 2 while the version was not known.
    open_code_2_servers: Mutex<HashSet<String>>,
}

impl OpenCodeAdapter {
    pub const NAME: &'static str = "opencode";
    pub const DISPLAY_NAME: &'static str = "OpenCode";
    pub const REPORTS_COMPACTION: bool = true;
    pub const SESSION_TYPE: &'static str = "opencode_agent";
    pub const PROCESS_NAMES: &'static [&'static str] = &["opencode"];
    pub const SUPPORTS_CALLER_SESSION_ID: bool = false;
    pub const RESUME_PROMPT_DELIVERY: &'static str = "typed";
    pub const CAPTURES_INTERACTIVE_SESSION_ID: bool = true;
    pub const KANGENTIC_MCP: &'static str = "per-session";
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::AcceptEdits;
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "opencode";
    pub const REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
        home: &[],
        project: &[
            ".opencode/plugins/kangentic-activity.js",
            ".opencode/plugins/kangentic-activity/index.js",
        ],
        private: &[],
    };
    pub const PASTED_IMAGE_NATIVE_EXTENSIONS: [&'static str; 4] = ["png", "jpg", "jpeg", "gif"];
    pub const SCOPES_TRANSCRIPT_READS_BY_TIME: bool = true;
    /// `subagentSpawnToolName`: of both majors, whichever is installed.
    pub const SUBAGENT_SPAWN_TOOLS: [&'static str; 2] =
        [OPENCODE_V1_SUBAGENT_TOOL, OPENCODE_V2_SUBAGENT_TOOL];
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = true;
    /// `runtime.activity.kind`
    pub const ACTIVITY: &'static str = "hooks_and_pty";
    /// `runtime.statusFile.isFullRewrite`
    pub const STATUS_FILE_IS_FULL_REWRITE: bool = true;
    /// `runtime.sessionId.conversationStartsAtFirstPrompt`
    pub const CONVERSATION_STARTS_AT_FIRST_PROMPT: bool = true;
    /// `canVerifySlashSubmission()`
    pub const CAN_VERIFY_SLASH_SUBMISSION: bool = false;
    /// `canEscalateOnVerificationFailure()`
    pub const CAN_ESCALATE_ON_VERIFICATION_FAILURE: bool = false;
    /// `getInjectionSequence(spec)`: a running session cannot be told of a new model or effort.
    pub const INJECTION_SEQUENCE: [&'static str; 0] = [];
    pub const EXIT_SEQUENCE: [&'static str; 1] = ["\x03"];
    pub const ANSWER_CAPABILITIES: AnswerCapabilities = AnswerCapabilities {
        streaming: true,
        search: true,
        model: true,
        effort: true,
        default_effort: None,
    };

    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        let platform = services.platform;
        Self {
            store: Arc::new(OpenCodeStore::new(services.store.clone(), platform)),
            detector: Arc::new(open_code_detector(
                Arc::clone(&services.detection),
                &services.home,
            )),
            distros: DistroSessions::new(Arc::clone(&services.targets), platform),
            builder: OpenCodeCommandBuilder {
                disk: Arc::clone(&services.disk),
                platform,
                plugins: services.plugins.clone(),
            },
            discovery: OpenCodeDiscovery::new(services.clone()),
            models: OpenCodeModelInventoryCache::default(),
            session_ids: OpenCodeSessionIds::default(),
            hosts: HostVersions::new(Arc::clone(&services.targets)),
            hook_holds: SharedFolderHolds::new(platform),
            plugin_majors: Mutex::default(),
            remote_targets: Mutex::default(),
            open_code_2_servers: Mutex::default(),
            services,
        }
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entries = [
            (PermissionMode::Plan, "Plan"),
            (PermissionMode::Default, "Default Agent"),
            (PermissionMode::AcceptEdits, "Build"),
            (PermissionMode::BypassPermissions, "Build (Auto-approve)"),
        ];
        let entry = |(mode, label): (PermissionMode, &str)| AgentPermissionEntry {
            mode: OrUnknown::Known(mode),
            label: label.to_owned(),
        };
        entries.map(entry).into()
    }

    /// `fileChangeTools`
    #[must_use]
    pub fn file_change_tools() -> Vec<FileChangeTool> {
        let tool = |tool: &str| FileChangeTool {
            tool: tool.to_owned(),
            path_field: "filePath".to_owned(),
        };
        ["edit", "write"].map(tool).into()
    }

    /// `liveTelemetryUnsupported`, in the language of the app.
    #[must_use]
    pub fn live_telemetry_unsupported() -> AgentLiveTelemetryUnsupported {
        AgentLiveTelemetryUnsupported {
            unavailable_label: t!("Telemetry: TUI only"),
            unavailable_title: t!(
                "A local OpenCode session reports telemetry once its first turn starts. A remote one never does.\nThe TUI shows the model, context and cost."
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

    /// `runtime.statusFile.parseEvent(line)`. `agent`, `questionKey` and `answerKey` are for Kilo's reader and not in
    /// an event. Nor is `hookContext`, which the app takes from the line itself.
    #[must_use]
    pub fn parse_event(line: &str) -> Option<SessionEvent> {
        parse_bridge_event_line(line)
    }

    /// `runtime.sessionId.fromHook(hookContext)`
    #[must_use]
    pub fn session_id_from_hook(hook_context: &str) -> Option<String> {
        let context = js::parse_json(hook_context)?;
        let named = ["sessionID", "session_id"]
            .into_iter()
            .find_map(|name| context.get(name).filter(|id| !id.is_null()))?;
        full(named.as_str()).map(str::to_owned)
    }

    /// `runtime.sessionId.fromOutput(data)`: only an id with a label. A shell may show an old command with another.
    #[must_use]
    pub fn session_id_from_output(data: &str) -> Option<String> {
        static ANSI_ESCAPE: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"\x1b\[[0-9;?]*[a-zA-Z]", ""));
        static LABELED: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(
                r#"(?:session(?:[ _-]?id)?|sid)["']?\s*[:=]\s*["']?(ses_[A-Za-z0-9_-]{16,64}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})["']?"#,
                "i",
            )
        });
        let clean = ANSI_ESCAPE.replace_all(data, "");
        LABELED.group(&clean, 1).map(str::to_owned)
    }

    #[must_use]
    pub fn detect_first_output(data: &str) -> bool {
        data.contains("\x1b[?25l")
    }

    #[must_use]
    pub fn interpolate_template(template: &str, variables: &TemplateVars) -> String {
        interpolate_template(template, variables)
    }

    pub(super) fn remote_targets(
        &self,
    ) -> MutexGuard<'_, IndexMap<String, ResolvedExecutionTarget>> {
        held(&self.remote_targets)
    }

    pub(super) fn open_code_2_servers(&self) -> MutexGuard<'_, HashSet<String>> {
        held(&self.open_code_2_servers)
    }

    /// Whether the session of this folder runs on a server.
    pub(super) fn is_remote(&self, cwd: &str) -> bool {
        self.remote_targets().contains_key(cwd)
    }

    pub(super) fn now(&self) -> Number {
        Number::from(self.now_ms())
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.services.detection.clock.now_ms()).unwrap_or(0)
    }

    pub(super) fn database_path(&self) -> String {
        let environment = (self.services.environment)();
        open_code_db_path(&environment, self.services.platform, &self.services.home)
    }

    /// `remoteExecution.probeServer(server)`
    pub async fn probe_server(&self, server: &AgentExecutionServer) -> RemoteServerStatus {
        let http = &*self.services.http;
        let version = self.detector.cached_version(None);
        if !is_open_code_v2(version.as_deref()) {
            return probe_open_code_server(http, server).await;
        }
        if !open_code_has_server_flag(version.as_deref()) {
            return RemoteServerStatus::NotReachable {
                reachable: Is,
                reason: OPENCODE_REMOTE_NEEDS_SERVER_FLAG.to_owned(),
            };
        }
        probe_open_code_v2_server(http, server).await
    }

    /// `remoteExecution.knownTargets()`
    #[must_use]
    pub fn known_targets(&self) -> Vec<(String, ResolvedExecutionTarget)> {
        let targets = self.remote_targets();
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
        *self.remote_targets() = targets.into_iter().collect();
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
        self.distros.forget_versions();
        self.hosts.forget();
        self.models.mark_stale();
    }

    /// `resumeKeepsSessionModel`
    #[must_use]
    pub fn resume_keeps_session_model(&self) -> bool {
        is_open_code_v2(self.detector.cached_version(None).as_deref())
    }

    /// `versionFor(cliPath)`
    pub(super) async fn version_for(&self, cli_path: &str) -> Option<String> {
        if let Some(version) = self.detector.cached_version(Some(cli_path)) {
            return Some(version);
        }
        let options = DetectOptions::default();
        self.detector
            .detect(Some(cli_path), options)
            .await
            .version
            .clone()
    }

    /// `ensureTrust(workingDirectory, place)`: OpenCode asks for no trust. A host is asked for its version, which
    /// [`Self::build_command`] cannot wait for.
    pub async fn ensure_trust(&self, place: Option<&CliPlace>) {
        if let Some(CliPlace::Ssh(place)) = place {
            self.hosts.probe(place).await;
        }
    }

    /// `createSessionId(cliPath, workingDirectory, place, executionTarget)`
    pub async fn create_session_id(
        &self,
        cli_path: &str,
        place: Option<&CliPlace>,
        execution_target: Option<&ResolvedExecutionTarget>,
    ) -> SessionIdCreation {
        let version = if let Some(CliPlace::Ssh(place)) = place {
            self.hosts.probe(place).await;
            self.hosts.version(place)
        } else {
            self.version_for(cli_path).await
        };
        let not_asked = SessionIdCreation::NotAsked {
            agent_session_id: (),
        };
        let of = |agent_session_id: Option<String>| match agent_session_id {
            Some(agent_session_id) => SessionIdCreation::Ok { agent_session_id },
            None => SessionIdCreation::Failed {
                agent_session_id: (),
            },
        };
        if let Some(target) = execution_target {
            if !open_code_has_server_flag(version.as_deref()) {
                return not_asked;
            }
            return of(create_open_code_v2_session(&*self.services.http, target).await);
        }
        if !open_code_takes_new_session_id(version.as_deref()) {
            return not_asked;
        }
        of(self.session_ids.mint(self.now_ms()).ok())
    }

    /// `unreadableVersionRefusal(cliVersion, place)`
    fn unreadable_version(
        &self,
        cli_version: Option<&str>,
        cli_target: Option<&CliTarget>,
    ) -> OpenCodeCommandError {
        let seen = match cli_target.map(CliTarget::place) {
            Some(CliPlace::Ssh(place)) => self
                .hosts
                .failure(place)
                .unwrap_or_else(|| "opencode --version on the host gave no answer.".to_owned()),
            _ => match full(cli_version) {
                Some(version) => format!("opencode --version printed: {}", first_line_of(version)),
                None => "Run opencode --version to check the install.".to_owned(),
            },
        };
        OpenCodeCommandError::VersionUnreadable { seen }
    }

    /// `cliVersionFor(agentPath, place)`: what is known without waiting.
    fn cli_version_for(&self, agent_path: &str, cli_target: Option<&CliTarget>) -> Option<String> {
        match cli_target.map(CliTarget::place) {
            Some(CliPlace::Ssh(place)) => self.hosts.version(place),
            _ => self.detector.cached_version(Some(agent_path)),
        }
    }

    /// `probeAuth(cliPath)`: whether somebody is signed in, or `None` when that cannot be read.
    pub async fn probe_auth(&self, cli_path: &str) -> Option<bool> {
        let targets = &self.services.targets;
        let target = targets
            .resolve_cli_target(Some(cli_path), true)
            .await
            .ok()?;
        let platform = self.services.platform;
        let place = target.as_ref().map(CliTarget::place);
        let data_home = if let Some(CliPlace::Wsl(distro)) = place {
            let own = distro
                .facts
                .env
                .get("XDG_DATA_HOME")
                .map(|path| js::trim(path));
            match own.filter(|path| path.starts_with('/')) {
                Some(data_home) => host_path_for_target(data_home, place, platform),
                None => platform.join(&[&distro.facts.home_unc, ".local", "share"]),
            }
        } else {
            open_code_data_home(
                &(self.services.environment)(),
                platform,
                &self.services.home,
            )
        };
        let in_data_home = |file: &str| platform.join(&[&data_home, "opencode", file]);
        let keeps_logins_in_database =
            place.is_none() && is_open_code_v2(self.version_for(cli_path).await.as_deref());
        let database = keeps_logins_in_database.then(|| in_data_home("opencode.db"));
        let file = in_data_home("auth.json");
        let (store, disk) = (Arc::clone(&self.store), Arc::clone(&self.services.disk));
        let read = spawn_blocking(move || {
            if database.is_some_and(|database| store.credential_count(&database) > 0) {
                return Some(true);
            }
            match disk.read_text(&file) {
                Ok(logins) => {
                    let logins = js::parse_json(&logins)?;
                    Some(logins.as_object().is_some_and(|logins| !logins.is_empty()))
                }
                Err(error) => is_not_found(&error).then_some(false),
            }
        });
        read.await.ok().flatten()
    }

    /// `buildCommand(options)`. It also installs the plugin, and notes where the session runs.
    ///
    /// # Errors
    /// When the session is on a server this OpenCode cannot open, or that made no session for it.
    pub fn build_command(
        &self,
        options: &SpawnOptions<'_>,
    ) -> Result<String, OpenCodeCommandError> {
        let version = self.cli_version_for(options.agent_path, options.cli_target);
        let version = version.as_deref();
        if options.execution_target.is_some() && open_code_major_version(version).is_none() {
            return Err(self.unreadable_version(version, options.cli_target));
        }
        let command = self.builder.command(options, version)?;
        if let Some(pty_session_id) = options.pty_session_id {
            let major = match (
                runs_activity_plugin(options),
                open_code_spawn_wires_v2(version),
            ) {
                (false, _) => SpawnPluginMajor::None,
                (true, true) => SpawnPluginMajor::N2,
                (true, false) => SpawnPluginMajor::N1,
            };
            held(&self.plugin_majors).insert(pty_session_id.to_owned(), major);
        }
        let cwd = options.cwd.to_owned();
        if let Some(target) = options.execution_target {
            self.remote_targets().insert(cwd, target.clone());
            return Ok(command);
        }
        self.remote_targets().shift_remove(&cwd);
        // Only the copy on a host is taken out again. One on this computer stays for the sessions to come.
        let is_on_host = options
            .cli_target
            .is_some_and(|target| target.place().is_ssh());
        if is_on_host && installs_activity_plugin(options, version) {
            let folder = activity_plugin_root(options);
            self.hook_holds.retain(options.pty_session_id, folder);
        }
        Ok(command)
    }

    /// `buildEnv(options)`. `None` when there is nothing to tell OpenCode.
    ///
    /// # Errors
    /// When the script an OpenCode elsewhere reaches the app's tools with cannot be written.
    pub fn build_env(
        &self,
        options: &SpawnOptions<'_>,
    ) -> io::Result<Option<IndexMap<String, String>>> {
        let version = self.cli_version_for(options.agent_path, options.cli_target);
        let options = SpawnOptions {
            effort: self.spawn_effort(options),
            ..options.clone()
        };
        self.builder.env(&options, version.as_deref())
    }

    /// `spawnEffort(cliPath, model, effort)`: only a level the model has, once the models were listed.
    fn spawn_effort<'a>(&self, options: &SpawnOptions<'a>) -> Option<&'a str> {
        let (effort, model) = (full(options.effort)?, full(options.model)?);
        let inventory = self.models.inventory_of(options.agent_path);
        let levels = inventory
            .as_ref()
            .and_then(|inventory| inventory.effort_levels_by_model.as_ref());
        let has_level = levels.is_none_or(|by_model| {
            let own = by_model.get(js::trim(model));
            own.is_some_and(|own| own.iter().any(|level| level == effort))
        });
        has_level.then_some(effort)
    }

    /// `takeSpawnPluginMajor(sessionId)`: answers once for each command.
    pub fn take_spawn_plugin_major(&self, session_id: &str) -> Option<SpawnPluginMajor> {
        held(&self.plugin_majors).remove(session_id)
    }

    /// `removeHooks(directory, sessionId)`: for a session, only what it put on a host, and only when it was the last
    /// one there. Without a session, whatever is in the folder.
    pub fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        if let Some(session_id) = session_id {
            held(&self.plugin_majors).remove(session_id);
            if !self.hook_holds.holds(session_id) {
                return;
            }
        }
        if let Some(folder) = self.hook_holds.release(session_id, directory) {
            remove_hooks(&*self.services.disk, self.services.platform, &folder);
        }
    }

    /// `runtime.sessionId.fromFilesystem(options)`: waits for the session a terminal's CLI makes for itself.
    /// `should_continue` is asked after each wait whether the id is still wanted.
    pub async fn session_id_from_filesystem(
        &self,
        spawned_at_ms: i64,
        cwd: &str,
        cli_target: Option<&StoredCliTarget>,
        should_continue: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Option<String> {
        if self.is_remote(cwd) {
            return None;
        }
        if let Some(stored) = cli_target {
            let target = target_of_place(&place_from_stored(stored)?)?;
            if matches!(target.place(), CliPlace::Ssh(place) if place.files.is_none()) {
                return None;
            }
            return self
                .distros
                .capture_session_id(&target, cwd, spawned_at_ms)
                .await;
        }
        let detector = Arc::clone(&self.detector);
        let capture = SessionIdCapture {
            spawned_at_ms,
            cwd: cwd.to_owned(),
            store: OpenCodeSessionStore::open_code(self.database_path()),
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
        cli_target: Option<&StoredCliTarget>,
        spawned_at_ms: Option<i64>,
        claimed_session_ids: &HashSet<String>,
    ) -> SessionIdStoreEvidence {
        if cli_target.is_some() || self.is_remote(cwd) {
            return SessionIdStoreEvidence::Unknown;
        }
        self.store.store_evidence(
            &self.database_path(),
            cwd,
            spawned_at_ms,
            claimed_session_ids,
        )
    }

    /// `runtime.sessionId.hookLoadEvidence(options)`
    #[must_use]
    pub fn session_id_hook_load_evidence(
        &self,
        cwd: &str,
        cli_target: Option<&StoredCliTarget>,
        spawned_at_ms: Option<i64>,
        events_output_path: Option<&str>,
    ) -> SessionIdHookLoadEvidence {
        let clock_slack_ms = match cli_target {
            Some(StoredCliTarget::StoredSshCliTarget(_)) => {
                return SessionIdHookLoadEvidence::Unknown;
            }
            Some(StoredCliTarget::StoredWslCliTarget(_)) => LOAD_MARKER_DISTRO_CLOCK_SLACK_MS,
            None => LOAD_MARKER_CLOCK_SLACK_MS,
        };
        let Some(events_output_path) = full(events_output_path).filter(|_| !self.is_remote(cwd))
        else {
            return SessionIdHookLoadEvidence::Unknown;
        };
        read_plugin_load_evidence(
            &*self.services.disk,
            self.services.platform,
            events_output_path,
            spawned_at_ms,
            clock_slack_ms,
        )
    }

    /// `discoverCapabilities(cliPath, forceRefresh)`: waits for the models only when it is forced to.
    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        let version = self.version_for(cli_path).await;
        let capabilities = self
            .discovery
            .capabilities(cli_path, version.as_deref())
            .await;
        if capabilities.supports_model_override != Some(true) {
            return capabilities;
        }
        let read_models = || {
            let (discovery, cli_path) = (self.discovery.clone(), cli_path.to_owned());
            async move { discovery.models(&cli_path, version.as_deref()).await }
        };
        let inventory = self
            .models
            .inventory_for(cli_path, force_refresh, read_models);
        let Some(inventory) = inventory.await else {
            return capabilities;
        };
        AgentCapabilities {
            models: Some(inventory.models.clone()),
            model_display_names: Some(inventory.display_names.clone()),
            effort_levels_by_model: inventory.effort_levels_by_model.clone(),
            ..capabilities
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

    /// `onProjectRelocated(oldPath, newPath)`
    pub fn on_project_relocated(&self, old_path: &str, new_path: &str) {
        let platform = self.services.platform;
        let database = self.database_path();
        migrate_open_code_project_data(
            &self.services.store,
            platform,
            old_path,
            new_path,
            &database,
        );
    }
}
