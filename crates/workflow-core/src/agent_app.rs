//! What the start of a workflow's agent asks of the rest of the app. Like [`crate::app`], one trait for each part.
//!
//! An agent is named, never handed over: whoever has the adapters looks the name up. A method that answers a
//! future does what it does before its first wait when that future is first polled, unless it says otherwise.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::launch::{ShimLaunch, ShimLaunchStrategy, WorkflowAgentFacts};
use kangentic_shared_types::{
    AgentAccountKind, AgentDetectionInfo, AppConfig, ExitSequenceStep, OrUnknown, PermissionMode, Project,
    Secret, Session, SessionIdCreationOutcome, SpawnRemote, StoredCliTarget,
};

use crate::error::Result;
use crate::turn_app::HungTurn;

/// Runs work that nobody waits for, on the thread that owns the workflows.
pub trait Background {
    /// The work starts after the caller has returned, as with `setImmediate`.
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
}

/// `configManager`, and what is read from the settings of a project.
pub trait Settings {
    /// `getEffectiveConfig(projectPath)`
    fn effective(&self, project_path: &str) -> Rc<AppConfig>;

    /// `load()`: the settings of the app.
    fn global(&self) -> Rc<AppConfig>;

    /// `resolveBrowserAutomationConfig(config.browserAutomation).enabled`
    fn has_browser_automation(&self, config: &AppConfig) -> bool;

    /// `resolveProjectDefaultBaseBranch`
    fn default_base_branch(&self, project_path: &str) -> String;
}

/// The folders of this computer.
pub trait Folders {
    /// `fs.existsSync(path)`
    fn exists(&self, path: &str) -> bool;

    /// With the folders above it. One that is there is fine.
    ///
    /// # Errors
    /// When it cannot be made.
    fn create(&self, path: &str) -> std::io::Result<()>;

    /// A folder and all in it. One that is not there is fine.
    ///
    /// # Errors
    /// When something in it cannot be removed.
    fn remove(&self, path: &str) -> std::io::Result<()>;

    /// `fs.stat(path).mtimeMs`: when the file changed last. `None` when that cannot be read.
    fn modified_at(&self, path: &str) -> Option<f64>;
}

impl<Disk: Files> Folders for Disk {
    fn exists(&self, path: &str) -> bool {
        Files::exists(self, path)
    }

    fn create(&self, path: &str) -> std::io::Result<()> {
        self.create_directories(path)
    }

    fn remove(&self, path: &str) -> std::io::Result<()> {
        self.remove_tree(path)
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a file's time in milliseconds has a fraction to spare"
    )]
    fn modified_at(&self, path: &str) -> Option<f64> {
        Some(self.stat(path).ok()?.modified_ns as f64 / 1e6)
    }
}

/// How a workflow's agent reaches the app's own tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpConnection {
    pub url: String,
    pub token: Secret,
}

/// `mcpServerHandle`
pub trait McpServer {
    /// The project's address with the workflow in it (`appendWorkflowAgentCaller`), so that the server knows who
    /// calls. `None` while the server does not run.
    fn connection(&self, project_id: &str, workflow_id: &str) -> Option<McpConnection>;
}

/// What an agent's adapter says about it.
#[derive(Debug, Clone)]
pub struct AgentFacts {
    pub display_name: String,
    /// The kind of its session records.
    pub session_type: String,
    pub workflow_agent: WorkflowAgentFacts,
    /// It honors [`AgentCommand::readable_directories`].
    pub supports_readable_directories: bool,
    pub supports_read_only_launch: bool,
    /// It can tell from the output that a start failed.
    pub describes_startup_failure: bool,
}

/// The id an agent's CLI made before the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionIdCreation {
    pub agent_session_id: Option<String>,
    pub outcome: SessionIdCreationOutcome,
}

/// `ResolvedAccount`: the login an agent runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLogin {
    pub id: String,
    pub agent: String,
    pub kind: OrUnknown<AgentAccountKind>,
    pub env: IndexMap<String, Secret>,
}

/// What an agent's command is built from: the part of `SpawnCommandOptions` that a workflow's agent has.
#[derive(Debug, Clone)]
pub struct AgentCommand {
    pub agent_path: String,
    pub task_id: String,
    pub prompt: Option<String>,
    pub cwd: String,
    pub permission_mode: PermissionMode,
    pub project_root: String,
    /// The id of the agent's own conversation.
    pub session_id: Option<String>,
    pub resume: bool,
    pub status_output_path: String,
    pub events_output_path: String,
    pub shell: String,
    pub mcp_server_enabled: bool,
    pub browser_automation_enabled: bool,
    pub mcp_server: McpConnection,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub read_only: bool,
    /// More folders it may read.
    pub readable_directories: Vec<String>,
    /// The id of the app's session, which holds the files the adapter writes for it.
    pub pty_session_id: String,
    pub cli_target: Option<CliTarget>,
    pub account: Option<AgentLogin>,
    /// What the agent is told as its session starts, with no turn of its own.
    pub session_start_context: Option<String>,
}

/// Whose history an adapter looks for.
#[derive(Debug, Clone, Copy)]
pub struct HistoryOf<'a> {
    pub agent_session_id: &'a str,
    pub cwd: &'a str,
    pub place: Option<&'a CliPlace>,
    /// The path the agent itself named.
    pub reported_path: Option<&'a str>,
}

/// `agentRegistry` and the adapters in it, as far as a workflow's agent needs them.
pub trait AgentAdapters {
    /// `None` for an agent the app does not have.
    fn facts(&self, agent: &str) -> Option<AgentFacts>;

    /// `listAgents`
    fn list<'a>(
        &'a self,
        cli_paths: &'a IndexMap<String, Option<String>>,
    ) -> LocalBoxFuture<'a, Result<Vec<AgentDetectionInfo>>>;

    /// `kangenticMcpBlockedReason`: why the app's tools cannot reach the agent in this folder.
    fn mcp_blocked_reason(&self, agent: &str, folder: &str, target: Option<&CliTarget>) -> Option<String>;

    /// `createSessionId`, for an agent whose facts say that it has it.
    fn create_session_id<'a>(
        &'a self,
        agent: &'a str,
        cli_path: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<SessionIdCreation>>;

    /// `ensureTrust`
    fn ensure_trust<'a>(
        &'a self,
        agent: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<()>>;

    /// `firstPromptMayBeTyped`: this start has an input box to type its prompt into.
    fn first_prompt_may_be_typed(&self, agent: &str, command: &AgentCommand) -> bool;

    /// `buildCommand`
    ///
    /// # Errors
    /// When the adapter cannot write what the command needs.
    fn build_command(&self, agent: &str, command: &AgentCommand) -> Result<String>;

    /// `buildSessionEnv`: the adapter's variables, then the account's. `None` when neither has one.
    ///
    /// # Errors
    /// When the adapter cannot make them.
    fn session_env(&self, agent: &str, command: &AgentCommand) -> Result<Option<IndexMap<String, Secret>>>;

    /// `getExitSequence`
    fn exit_sequence(&self, agent: &str) -> Option<Vec<ExitSequenceStep>>;

    /// `describeStartupFailure`: what the output says of a start that failed.
    fn describe_startup_failure(&self, agent: &str, output: &str, exit_code: i64) -> Option<String>;

    /// `releaseCommandHold`: takes back what a command that will not run wrote for its session.
    fn release_command_hold(&self, agent: &str, folder: &str, session_id: &str);

    /// `hungTurn`: `None` for an agent that says nothing about it.
    fn hung_turn(&self, agent: &str) -> Option<HungTurn>;

    /// `locateSessionHistoryFile`
    fn locate_history_file<'a>(
        &'a self,
        agent: &'a str,
        history: HistoryOf<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<String>>>;

    /// `statSubagentTranscripts(...).maxMtimeMs`: when a subagent of the conversation wrote last.
    fn newest_subagent_write(&self, agent: &str, history: HistoryOf<'_>) -> Option<f64>;
}

/// The conversation that an account has to be able to go on with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountResume<'a> {
    pub agent_session_id: &'a str,
    pub cwd: &'a str,
}

/// The accounts of the agents: `account-service.ts`.
pub trait Accounts {
    /// `resolveSpawnAccount`, with no account that the conversation had before. It never fails.
    fn for_spawn<'a>(
        &'a self,
        agent: &'a str,
        account_id: Option<&'a str>,
        resume: Option<AccountResume<'a>>,
    ) -> LocalBoxFuture<'a, Option<AgentLogin>>;
}

/// Where an agent's CLI is, and where it runs.
#[derive(Debug, Clone)]
pub struct SpawnCli {
    pub cli_path: String,
    pub cli_target: Option<CliTarget>,
    /// `None` on this computer.
    pub remote: Option<SpawnRemote>,
    pub version: Option<String>,
}

/// The files of a host that were brought here for one start.
pub trait HostFileSync {
    /// Forgets them. For a start that comes to nothing.
    fn abandon(&self);

    /// `pushHostFilesForSpawn`: remembers them for the session, then sends them back.
    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<()>>;
}

/// Projects on other computers: `src/main/remote/`.
pub trait Hosts {
    /// `resolveSpawnCli`: `None` when the CLI is not there.
    fn resolve_cli<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: &'a str,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<SpawnCli>>>;

    /// `pullHostFilesFor`: `None` when the start needs no file of a host.
    fn pull_files<'a>(
        &'a self,
        agent: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<Option<Box<dyn HostFileSync>>>>;

    /// `agentPathsForProject(project).fromAgent(folder)`: a folder an agent named, as this computer has it.
    fn local_folder(&self, project: &Project, folder: &str) -> String;
}

/// A prompt, and the command it may ride.
#[derive(Debug, Clone, Copy)]
pub struct PromptLaunch<'a> {
    pub prompt: &'a str,
    pub is_resuming: bool,
    pub agent: &'a str,
    pub strategy: ShimLaunchStrategy,
    pub agent_path: &'a str,
    pub shell: &'a str,
    /// This start has an input box to type into.
    pub may_be_typed: bool,
    pub is_on_host: bool,
}

/// A command that was built, for [`LaunchRules::is_cut_short`].
#[derive(Debug, Clone, Copy)]
pub struct BuiltCommand<'a> {
    pub agent: &'a str,
    pub command: &'a str,
    pub shell: &'a str,
    pub env: Option<&'a IndexMap<String, Secret>>,
    pub status_output_path: &'a str,
    pub events_output_path: &'a str,
    pub is_on_host: bool,
}

/// How a prompt reaches an agent that starts.
pub trait LaunchRules {
    /// The app's [`ShimLauncher`](kangentic_agent_launch::launch::ShimLauncher), asked for this shell.
    fn shim<'a>(
        &'a self,
        agent_path: &'a str,
        shell: &'a str,
        prompt: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ShimLaunch>;

    /// `promptRidesCommandLine`
    fn rides_command_line(&self, launch: PromptLaunch<'_>) -> bool;

    /// `promptMayBeTypedInstead`
    fn may_be_typed_instead(&self, prompt: &str, is_resuming: bool, may_be_typed: bool) -> bool;

    /// `unreadShimStartOf(...) !== null`: a shim that cannot be read past limits the whole command.
    ///
    /// # Errors
    /// When the shim cannot be judged.
    fn is_cut_short(&self, built: BuiltCommand<'_>) -> Result<bool>;
}

/// What `index.offTaskAgentTurns` is asked. Whoever sends it adds `collectRemoteTargets(agentRegistry)`.
#[derive(Debug, Clone, PartialEq)]
pub struct OffTaskAgentTurns {
    pub project_id: String,
    pub session_id: String,
    pub agent_session_id: String,
    pub session_type: String,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub transcript_path: Option<String>,
}

/// What an agent that belongs to no task has spent.
pub trait Spending {
    /// `captureWorkflowAgentUsage`, into the usage history of the session's project (`getProjectDb`).
    ///
    /// # Errors
    /// When the database does not open.
    fn capture(&self, session: &Session) -> Result<()>;

    /// `retrievalClient.call('index.offTaskAgentTurns')`. The call goes out when this is called, before the
    /// answer is waited for.
    fn index_turns(&self, turns: OffTaskAgentTurns) -> LocalBoxFuture<'static, Result<()>>;
}

/// A message to type into a workflow's agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentMessage {
    /// The workflow, which the session has in place of a task.
    pub task_id: String,
    pub session_id: String,
    pub message: String,
}

/// `pasteAgentMessageInBackground`
pub trait Messages {
    /// `on_missed` hears why the message was not typed in: the report's reason, or its outcome when it has none.
    /// It hears nothing when the message was `confirmed` or `unconfirmed`.
    fn paste(&self, message: AgentMessage, on_missed: Box<dyn FnOnce(&str)>);
}
