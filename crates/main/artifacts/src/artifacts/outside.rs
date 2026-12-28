//! What other parts of the app do for the artifacts and the Design agent.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget};
use kangentic_agent_launch::launch::{
    ConversationResume, CreateSessionRequest, FreshLaunch, SessionIdRead,
};
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_shared_types::{
    ActivityState, AgentAccountKind, AgentPermissionEntry, AppConfig, AppConfigBrowserAutomation,
    ArtifactsConfig, ExitSequenceStep, Number, OrUnknown, PermissionMode, Project,
    ResolvedExecutionTarget, Secret, Session, SessionUsage, SpawnRemote, SpawnSessionInput,
    StoredCliTarget, Task,
};
use rusqlite::Connection;
use serde_json::Value;

use super::ArtifactError;

/// The databases of the projects.
pub trait ProjectDatabases: Send + Sync {
    /// `getExistingProjectDb(projectId)`: does `work` on a project's database. A project that was deleted
    /// has none, and then nothing runs.
    ///
    /// # Errors
    ///
    /// When the database does not open.
    fn with_existing(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ArtifactError>;

    /// `getProjectRepos(context, projectId)`: does `work` on a project's database, and makes one where there
    /// is none.
    ///
    /// # Errors
    ///
    /// When the database does not open.
    fn with_project(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ArtifactError>;
}

impl dyn ProjectDatabases {
    /// What `work` answers with the project's database, or `None` for a project that has none.
    ///
    /// # Errors
    ///
    /// When the database does not open, or `work` fails.
    pub fn in_existing<T, Failure: Into<ArtifactError>>(
        &self,
        project_id: &str,
        work: impl Fn(&Connection) -> Result<T, Failure>,
    ) -> Result<Option<T>, ArtifactError> {
        let mut done = None;
        self.with_existing(project_id, &mut |connection| done = Some(work(connection)))?;
        done.transpose().map_err(Into::into)
    }
}

/// The projects the app knows.
pub trait Projects: Send + Sync {
    /// `projectRepo.getById(projectId)`
    ///
    /// # Errors
    ///
    /// When the global database cannot be read.
    fn get(&self, project_id: &str) -> Result<Option<Project>, ArtifactError>;

    /// `projectRepo.list().length > 0`
    ///
    /// # Errors
    ///
    /// When the global database cannot be read.
    fn has_any(&self) -> Result<bool, ArtifactError>;

    /// `context.currentProjectId`
    fn current(&self) -> Option<String>;
}

/// The app's settings.
pub trait Settings: Send + Sync {
    /// `configManager.load()`: the settings with no project's own on top. Changes of the design guide that are
    /// no changes are left out, as `storedDesignGuideChanges` does.
    fn load(&self) -> AppConfig;

    /// `configManager.getEffectiveConfig(projectPath)`
    fn effective(&self, project_path: Option<&str>) -> AppConfig;

    /// `configManager.save({ artifacts })`: saves the members that are set, and leaves the others. Whether
    /// it reached the disk.
    fn save_artifacts(&self, artifacts: ArtifactsConfig) -> bool;
}

/// The app's windows, and whoever else follows a board.
pub trait Announcements: Send + Sync {
    /// `sendToRenderer(mainWindow, channel, ...args)`
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]);

    /// `broadcast(mainWindow, channel)`: the main window and every other window that listens.
    fn broadcast(&self, channel: &str);

    /// `boardEvents.emitBoardChanged(event)`
    fn board_changed(&self, event: BoardChanged);
}

/// The terminals the app runs, as `SessionManager` answers for them.
#[async_trait]
pub trait Sessions: Send + Sync {
    /// `getSession`
    fn get(&self, session_id: &str) -> Option<Session>;

    /// `getSessionAgentName`
    fn agent_name(&self, session_id: &str) -> Option<String>;

    /// `getSessionProjectId`
    fn project_id(&self, session_id: &str) -> Option<String>;

    /// `getSessionTaskId`
    fn task_id(&self, session_id: &str) -> Option<String>;

    /// `getDesignAgentFor`: the task a Design agent's session draws for.
    fn design_agent_for(&self, session_id: &str) -> Option<String>;

    /// `getRawScrollback(sessionId, { tailChars })`: the end of what the terminal printed, or all of it.
    async fn raw_scrollback(
        &self,
        session_id: &str,
        tail_characters: Option<usize>,
    ) -> Result<String, ArtifactError>;
}

/// What only the sessions of a Design agent are asked.
///
/// A future that waits for an agent may be dropped before it answers.
#[async_trait]
pub trait DesignerSessions: Sessions {
    /// `listSessions`: in the order they were made.
    fn list(&self) -> Vec<Session>;

    /// `getActivityCache()[sessionId]`
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// `getPendingDraft`: what somebody typed and did not send.
    fn pending_draft(&self, session_id: &str) -> Option<String>;

    /// `getOpenWork(sessionId).backgroundShells.length > 0`
    fn has_background_shells(&self, session_id: &str) -> bool;

    /// `isTaskOpen`: whether a window shows the task of the session.
    fn is_task_open(&self, session_id: &str) -> bool;

    /// `getSessionCliTarget`
    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget>;

    /// `hasAgentLeft`: the agent ended, and its shell is still open.
    async fn has_agent_left(&self, session_id: &str) -> bool;

    /// `awaitAgentReady(sessionId, ceilingMs)`
    async fn await_agent_ready(&self, session_id: &str, ceiling: Duration) -> bool;

    /// `awaitInputReady(sessionId, timeoutMs)`: whether the agent shows its input box within `wait`.
    async fn await_input_ready(&self, session_id: &str, wait: Duration) -> bool;

    /// `awaitStartupDrawn`
    async fn await_startup_drawn(&self, session_id: &str);

    /// `setStartStalled`
    fn set_start_stalled(&self, session_id: &str, is_stalled: bool);

    /// `markIdleAuthoritative`
    fn mark_idle_authoritative(&self, session_id: &str);

    /// `noteDesignAgentExitedAtStart(sessionId, unwatched)`
    fn note_exited_at_start(&self, session_id: &str, is_unwatched: bool);

    /// `noteDesignAgentStalledAtStart(sessionId, unwatched)`
    fn note_stalled_at_start(&self, session_id: &str, is_unwatched: bool);

    /// `getShell`: the shell a new terminal runs.
    async fn shell(&self) -> String;

    /// `spawn`. The original hands the adapter along as `agentParser`. Here it is the one `agent_name` names.
    ///
    /// # Errors
    ///
    /// When the terminal does not start.
    async fn spawn(&self, input: SpawnSessionInput) -> Result<Session, ArtifactError>;

    /// `kill`
    fn kill(&self, session_id: &str);

    /// `awaitExit`: ends once the agent of the session is gone. It is asked before [`Self::remove`], and has
    /// to know by then whom it waits for.
    fn await_exit(&self, session_id: &str) -> BoxFuture<'static, ()>;

    /// `remove`
    fn remove(&self, session_id: &str);

    /// `getUsageCache()[sessionId]`
    fn usage(&self, session_id: &str) -> Option<SessionUsage>;

    /// `getToolCallCount`
    fn tool_call_count(&self, session_id: &str) -> Number;

    /// `getCompactionCount`
    fn compaction_count(&self, session_id: &str) -> Number;
}

/// The adapters of the agents, `agentRegistry`.
pub trait Agents: Send + Sync {
    /// `get`
    fn get(&self, name: &str) -> Option<Arc<dyn ArtifactAgent>>;

    /// `list`: the names, in the order of the registry.
    fn names(&self) -> Vec<String>;
}

/// One agent, as far as its `AgentAdapter` is asked here.
#[async_trait]
pub trait ArtifactAgent: Send + Sync {
    /// `sessionType`: the word its sessions are filed under.
    fn session_type(&self) -> String;

    /// Whether it has `parseTranscript` or `parseTranscriptWindow`, so its messages are read from its files.
    fn reads_transcripts(&self) -> bool;

    /// Whether it has `artifactPublishing`.
    fn publishes_artifacts(&self) -> bool;

    /// `remoteCliName`: what its program is called on a host.
    fn remote_cli_name(&self) -> Option<String>;

    /// `detect(override)`: whether its program is on this computer.
    async fn is_installed(&self, override_path: Option<&str>) -> Result<bool, ArtifactError>;
}

/// The adapters, asked for one that is to design.
pub trait Designers: Agents {
    /// `get`
    fn designer(&self, name: &str) -> Option<Arc<dyn DesignAdapter>>;
}

/// The app's tool server, as an agent reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolServer {
    pub url: String,
    pub token: Secret,
}

/// The account an agent runs on: `ResolvedAccount`.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignAccount {
    pub id: String,
    pub kind: OrUnknown<AgentAccountKind>,
    pub env: IndexMap<String, Secret>,
}

/// The conversation a command starts or goes on in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandConversation {
    /// `sessionId`: the agent's own id for it.
    pub id: String,
    /// `resume`
    pub resumes: bool,
}

/// The members of `SpawnCommandOptions` a Design agent sets. `mcpServerEnabled` is always true.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignCommand {
    pub agent_path: String,
    /// The made-up task of the session, not the one it draws for.
    pub task_id: String,
    pub cwd: String,
    pub permission_mode: OrUnknown<PermissionMode>,
    pub project_root: String,
    pub outputs: SessionOutputs,
    /// `taskProcessTag`: the task it draws for.
    pub task_process_tag: String,
    /// `ptySessionId`
    pub session_id: String,
    pub shell: String,
    pub browser_automation_enabled: bool,
    pub tool_server: ToolServer,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub system_prompt: Option<&'static str>,
    pub edit_folders: Vec<String>,
    /// `skipBypassWarning`
    pub skips_bypass_warning: bool,
    pub cli_target: Option<CliTarget>,
    pub account: Option<DesignAccount>,
    pub conversation: Option<CommandConversation>,
}

/// The files an agent of a session writes: `sessionOutputPaths`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOutputs {
    pub status: String,
    pub events: String,
}

/// One agent as the Design agent, as far as its `AgentAdapter` is asked here.
#[async_trait]
pub trait DesignAdapter: ArtifactAgent {
    /// `name`
    fn name(&self) -> &str;

    /// `displayName`
    fn display_name(&self) -> &str;

    /// `permissions`
    fn permissions(&self) -> Vec<AgentPermissionEntry>;

    /// `defaultPermission`
    fn default_permission(&self) -> PermissionMode;

    /// `designModel`
    fn design_model(&self) -> Option<String> {
        None
    }

    /// `designEffort`
    fn design_effort(&self) -> Option<String> {
        None
    }

    /// `takesSystemPrompt`
    fn takes_system_prompt(&self) -> bool {
        false
    }

    /// `artifactPublishing`
    fn artifact_publishing(&self) -> Option<Arc<dyn ArtifactPublishing>> {
        None
    }

    /// `kangenticMcpBlockedReason(cwd, place)`: why the agent would not reach the app's tools.
    fn tools_blocked_reason(&self, _cwd: &str, _place: Option<&CliPlace>) -> Option<String> {
        None
    }

    /// `ensureTrust(cwd, place)`
    ///
    /// # Errors
    ///
    /// When the agent's settings cannot be written.
    async fn ensure_trust(&self, cwd: &str, place: Option<&CliPlace>) -> Result<(), ArtifactError>;

    /// `reportsLaunchSessionId(launch)`
    fn reports_launch_session_id(&self, _launch: &FreshLaunch) -> bool {
        false
    }

    /// `createSessionId`. Asked only of an agent whose [`Self::conversation_resume`] says that it can.
    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<ArtifactError>;

    /// `abandonFreshSession(sessionId, executionTarget)`
    fn abandon_fresh_session(&self, _session_id: &str, _server: &ResolvedExecutionTarget) {}

    /// `buildCommand(options)`
    ///
    /// # Errors
    ///
    /// When the agent cannot be started like this.
    fn build_command(&self, command: &DesignCommand) -> Result<String, ArtifactError>;

    /// `buildSessionEnv(adapter, options)`: what the agent wants in its environment, and on top of it what
    /// its account does.
    ///
    /// # Errors
    ///
    /// When a file it needs cannot be written.
    fn session_env(
        &self,
        command: &DesignCommand,
    ) -> Result<Option<IndexMap<String, Secret>>, ArtifactError>;

    /// `releaseCommandHold(adapter, cwd, sessionId)`: takes back what [`Self::build_command`] left in the
    /// folder, for a command that is never run.
    fn release_command_hold(&self, cwd: &str, session_id: &str);

    /// `firstPromptMayBeTyped(options)`
    fn first_prompt_may_be_typed(&self, _command: &DesignCommand) -> bool {
        false
    }

    /// `getExitSequence()`
    fn exit_sequence(&self) -> Option<Vec<ExitSequenceStep>> {
        None
    }

    /// `namesMissingConversation(finalOutput, agentSessionId)`: whether the output says there is no such
    /// conversation. `None` for an agent that cannot tell.
    fn names_missing_conversation(&self, _output: &str, _agent_session_id: &str) -> Option<bool> {
        None
    }

    /// How a conversation of the agent is found again.
    fn conversation_resume(&self) -> ConversationResume;

    /// `locateSessionHistoryFile(agentSessionId, cwd, place)`
    ///
    /// # Errors
    ///
    /// When the agent's folders cannot be read.
    async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Result<Option<String>, ArtifactError>;
}

/// Which program of an agent to look for, and where: the input of `resolveSpawnCli`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliQuestion {
    pub agent: String,
    pub project_path: String,
    pub cwd: String,
    pub cli_path_override: Option<String>,
    /// The project is on a host, so a program on this computer does not do.
    pub requires_remote: bool,
}

/// The program, and where it runs: `SpawnCli`.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnCli {
    pub cli_path: String,
    /// The program there goes by its name alone on a host, so a place is not enough to find it again.
    pub cli_target: Option<CliTarget>,
    /// `remoteLaunch.remote`
    pub remote: Option<SpawnRemote>,
    pub version: Option<String>,
}

/// The files of an agent that were fetched from a host, so that its settings can be changed: `HostFileSync`.
#[async_trait]
pub trait HostFiles: Send + Sync {
    /// `pushHostFilesForSpawn(hostFiles, sessionId, ..)`: writes the changes back, and remembers the files
    /// for the end of the session.
    ///
    /// # Errors
    ///
    /// When a file changed on the host meanwhile, or the host does not answer.
    async fn push_for_spawn(&self, session_id: &str) -> Result<(), ArtifactError>;

    /// `abandon()`
    fn abandon(&self);
}

/// Where the program of an agent runs: this computer, a Linux in it, or a host.
#[async_trait]
pub trait SpawnPlaces: Send + Sync {
    /// `resolveSpawnCli(input)`: `None` when the program is not there.
    ///
    /// # Errors
    ///
    /// When the host refuses or does not answer.
    async fn resolve_cli(&self, question: &CliQuestion) -> Result<Option<SpawnCli>, ArtifactError>;

    /// `pullHostFilesFor(adapter, cwd, place)`: `None` when there is nothing to fetch.
    ///
    /// # Errors
    ///
    /// When a file cannot be fetched.
    async fn pull_host_files(
        &self,
        agent: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Result<Option<Box<dyn HostFiles>>, ArtifactError>;

    /// `remoteHosting.hostService.endSessionsLeftRunning(hostId, projects, { onlySessionIds })`: ends a
    /// session an earlier run of the app left on a host. With no hosts there is nothing to do.
    ///
    /// # Errors
    ///
    /// When the host does not answer.
    async fn end_session_left_running(
        &self,
        host_id: &str,
        project_id: &str,
        session_id: &str,
    ) -> Result<(), ArtifactError>;
}

/// The build of a task the app serves, for its Design agent to look at: `design-serve.ts`.
#[async_trait]
pub trait ServedBuilds: Send + Sync {
    /// `ensureDesignServe(projectId, taskId)`: starts it unless it runs. Nobody waits for it, and it reports
    /// its own failures.
    fn ensure(&self, project_id: &str, task_id: &str);

    /// `stopDesignServe(taskId)`
    async fn stop(&self, task_id: &str);

    /// `stopDesignServesOfProject(projectId)`
    async fn stop_of_project(&self, project_id: &str);
}

/// The turns of a Design agent to write to the token ledger: `MethodParams<'index.offTaskAgentTurns'>`, without
/// the targets on servers, which whoever sends it adds with `collectRemoteTargets`.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnWrite {
    pub project_id: String,
    pub session_id: String,
    pub agent_session_id: String,
    pub session_type: String,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub transcript_path: Option<String>,
}

/// The conversation an account is picked for: `SpawnResume`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumedOnAccount<'a> {
    pub agent_session_id: &'a str,
    pub cwd: &'a str,
}

/// What else the app does for a Design agent.
#[async_trait]
pub trait DesignAgentHost: Send + Sync {
    /// `appendCallerSession(mcpServerHandle.urlForProject(projectId), sessionId)` with the server's token.
    /// `None` when the server could not start. The original has it before anybody can ask.
    async fn tool_server(&self, project_id: &str, session_id: &str) -> Option<ToolServer>;

    /// `resolveSpawnAccount(agent, undefined, conversationAccountId, resume)`. With `resumed`, no
    /// `conversation_account_id` is the `null` of a conversation that ran on no account. Without, it is
    /// `undefined`, and the account is picked as for any new agent.
    async fn resolve_account(
        &self,
        agent: &str,
        conversation_account_id: Option<&str>,
        resumed: Option<ResumedOnAccount<'_>>,
    ) -> Option<DesignAccount>;

    /// `sessionOutputPaths(sessionDirectory)`
    fn session_outputs(&self, session_directory: &str) -> SessionOutputs;

    /// `resolveBrowserAutomationConfig(stored).enabled`
    fn browser_automation_enabled(&self, stored: Option<&AppConfigBrowserAutomation>) -> bool;

    /// `worktreeSkipBeforeBase(task, projectPath, worktreesEnabled) === null`: the task is to get a worktree,
    /// and has none yet.
    fn awaits_worktree(&self, task: &Task, project_root: &str, worktrees_enabled: bool) -> bool;

    /// `workflowMemoryGate.reading().low`
    fn is_memory_low(&self) -> bool;

    /// `writeTaskCanvasSheet(artifactPlaceFor(projectPath), task)`
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    async fn write_canvas_sheet(
        &self,
        project_path: &str,
        task: &Task,
    ) -> Result<(), ArtifactError>;

    /// `reportPreflightFailure({ cause: 'design_agent', error, startPath: 'design_agent' })`
    fn report_preflight_failure(&self, error: &ArtifactError);

    /// `closeDesignBrowser(taskId)`
    ///
    /// # Errors
    ///
    /// When the page cannot be closed.
    fn close_design_browser(&self, task_id: &str) -> Result<(), ArtifactError>;

    /// `getReportedTranscriptPath(sessionId)`
    fn reported_transcript_path(&self, session_id: &str) -> Option<String>;

    /// `retrievalClient.call('index.offTaskAgentTurns', params)`
    ///
    /// # Errors
    ///
    /// When the worker is down or fails.
    async fn index_turns(&self, turns: &TurnWrite) -> Result<(), ArtifactError>;
}

/// A board of a canvas that is drawn as a wireframe: `WireframeBoard`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireframeBoard {
    /// Its place in the canvas, from 0.
    pub index: usize,
    pub title: String,
}

/// What goes ahead of a message to a Design agent: the members of `ArtifactMessageBrief` a brief has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BriefAbout<'a> {
    pub brief: &'static str,
    pub guide: Option<&'a str>,
    pub design_kit: Option<&'a str>,
    pub wireframe_boards: &'a [WireframeBoard],
}

/// What the artifact store does for a message to a Design agent.
#[async_trait]
pub trait DesignDeliveries: Send + Sync {
    /// `deliveryInFlight(projectId, taskId)`: a delivery waits for its turn, or has it.
    fn in_flight(&self, project_id: &str, task_id: &str) -> bool;

    /// The waiting half of `inDeliveryOrder(projectId, taskId, deliver)`. The delivery is in the order, and in
    /// flight, from this call on and not from the first poll. Its turn lasts until the answer is dropped.
    fn take_turn(&self, project_id: &str, task_id: &str) -> BoxFuture<'static, Box<dyn Send>>;

    /// `designKitLineFor(projectPath)`. `None` also stands for a kit that cannot be read, so it stops no message.
    async fn kit_line(&self, project_path: &str) -> Option<String>;

    /// `designServeLineFor(projectPath, taskId)`. The original reports what goes wrong itself.
    async fn serve_line(&self, project_path: &str, task_id: &str) -> Option<String>;

    /// `wireframeBoardsOf(await newestCanvasBoards(store, taskId))`
    ///
    /// # Errors
    ///
    /// When the store of the project cannot be read.
    async fn newest_wireframe_boards(
        &self,
        project: &Project,
        task_id: &str,
    ) -> Result<Vec<WireframeBoard>, ArtifactError>;

    /// `buildBriefMessage(message, about)`
    fn brief_message(&self, message: &str, about: &BriefAbout<'_>) -> String;

    /// `closeTaskBuilds(projectId, taskId)`
    fn close_task_builds(&self, project_id: &str, task_id: &str);
}
