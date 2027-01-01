//! What the Command Terminals ask of the rest of the app.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_core::adapter::SettingsChangeSpec;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_i18n::Locale;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::LaunchReports;
use kangentic_ipc_task_lifecycle::app::{ServiceAgent, ToolServer};
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_background_session::{
    BackgroundStops, EndedCommandTerminals,
};
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_browser::CommandTerminalBrowserCleanup;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_history::CommandTerminalHistory;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_leftovers::{
    CommandTerminalLeftovers, ReapReportHold,
};
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::{
    RemoteCommandTerminals, TerminalSessions,
};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_pty_host::protocol::RemoteLinkState;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_pty_sessions::manager::{CommandTerminalEnd, StartError};
use kangentic_shared_types::{
    BoardPromptSendResult, Session, SpawnSessionInputRestoredGrid, SshHostConnectionState,
};
use kangentic_transition_engine::main_thread::Listening;
use kangentic_transition_engine::resume::resume_prompt_delivery::IsSlashCommand;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::transition_engine::{
    LaunchAgent, SpawnCommandOptions, StartAccounts, StartCli, StartHosts,
};
use kangentic_workflows::agent::agent_app::Settings;

use super::checkout::StartGit;
use super::slots::CommandTerminalSlots;
use crate::app::{AppState, Background, Failure, Reports, Timers};

/// Hears a host's id, and where its link stands.
pub type LinkListener = dyn Fn(&str, RemoteLinkState);

/// An agent that a Command Terminal can run.
pub trait TerminalAgent: ServiceAgent {
    /// `canResumeConversationById(adapter)`
    fn resumes_by_id(&self) -> bool;

    /// Whether `createSessionId` is there: a new conversation can get its id before its terminal opens.
    fn creates_session_id(&self) -> bool;

    /// `getInjectionSequence`: what is typed to change the settings of an agent that runs. Empty for an agent
    /// without one.
    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Vec<String>;

    /// `buildCommand` with `capturePromptText`: the agent's hooks tell the text of a prompt, which names the
    /// terminal.
    ///
    /// # Errors
    /// When a file cannot be written.
    fn build_terminal_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught>;
}

/// `agentRegistry`
pub trait TerminalAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn TerminalAgent>>;
}

/// `sessionManager`, for the Command Terminals.
pub trait CommandTerminalSessions: TerminalSessions {
    /// `getShell`: the shell the user chose.
    fn shell(&self) -> LocalBoxFuture<'static, Result<String, Failure>>;

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'static, Result<Session, StartError>>;

    /// Opens the shell of this start and types nothing. The start with the same id gets it.
    fn open_ready_shell(
        &self,
        request: SpawnRequest,
    ) -> LocalBoxFuture<'static, Result<(), StartError>>;

    /// Whether the shell for this session still waits.
    fn is_shell_ready(&self, session_id: &str) -> bool;

    /// Keeps that shell for the start, which has work to do before it. Whether it was there.
    fn claim_ready_shell(&self, session_id: &str) -> bool;

    /// Ends the shell for this session, when no start has taken it.
    fn end_ready_shell(&self, session_id: &str);

    /// `endCommandTerminal`. `respawn` marks one that starts again in its slot.
    fn end_terminal(&self, session_id: &str, respawn: bool) -> CommandTerminalEnd;

    /// `renameCommandTerminal`: whether there was one to rename.
    fn rename_terminal(&self, session_id: &str, name: Option<&str>) -> bool;

    /// `setCommandTerminalBranch`
    fn set_branch(&self, session_id: &str, branch: &str);

    /// `getLastDesktopDimensions`
    fn last_desktop_grid(&self, session_id: &str) -> Option<SpawnSessionInputRestoredGrid>;

    /// `getDimensions`
    fn grid(&self, session_id: &str) -> Option<SpawnSessionInputRestoredGrid>;

    /// `awaitExit`. It watches from this call on.
    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, ()>;

    /// `hasLiveOrStartingSession`
    fn has_live_or_starting(&self, task_id: &str) -> bool;

    /// Hears `remote-link` until the answer is dropped: a host's id, and where its link stands.
    fn on_remote_link(&self, listener: Rc<LinkListener>) -> Listening;

    /// `terminalSubmitScheduler.scheduleKeystrokes`, in the name of the session itself.
    fn schedule_keystrokes(&self, session_id: &str, commands: Vec<String>);
}

/// A search for the CLI of a Command Terminal's agent.
#[derive(Clone, Copy)]
pub struct CliSearch<'a> {
    pub project_path: &'a str,
    pub cwd: &'a str,
    pub agent: &'a dyn LaunchAgent,
    /// The path the user set.
    pub chosen: Option<&'a str>,
    /// The project is on a host, so a CLI of this computer is none.
    pub require_remote: bool,
}

impl fmt::Debug for CliSearch<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CliSearch")
            .field("agent", &self.agent.name())
            .field("require_remote", &self.require_remote)
            .finish_non_exhaustive()
    }
}

/// The hosts of the projects.
pub trait TerminalClis {
    /// `resolveSpawnCli`. `None` when the CLI is not installed.
    fn find<'a>(
        &'a self,
        search: CliSearch<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Failure>>;

    /// `remoteHosting.status.get(hostId).state`
    fn link_state(&self, host_id: &str) -> Option<SshHostConnectionState>;
}

/// The board's saved prompts.
pub trait SavedPrompts {
    /// `resolveSavedPromptMessage`
    ///
    /// # Errors
    /// When there is no such prompt.
    fn message(&self, project_path: &str, prompt_id: &str) -> Result<String, Failure>;

    /// `sendBoardPromptToCommandTerminal`. `None` is an id that is no text.
    fn send(
        &self,
        session_id: Option<&str>,
        prompt_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<BoardPromptSendResult, Failure>>;
}

/// The first message of an agent, typed once it runs.
pub trait OpeningPrompts {
    /// `awaitQueuedSessionStart`: whether the session got to run.
    fn queued_started(&self, session_id: &str) -> LocalBoxFuture<'static, bool>;

    /// `deliverOpeningPromptAndWait`, with one try and nothing to check it by. Whether it was sent.
    fn deliver(
        &self,
        task_id: &str,
        session_id: &str,
        prompt: &str,
    ) -> LocalBoxFuture<'static, bool>;
}

/// Ends what a terminal left running that a lost pty host took down.
pub trait LostTerminalReaps {
    /// `new TaskReapReportHold()`
    fn hold_reports(&self) -> Rc<dyn ReapReportHold>;

    /// `reapTaskLeftovers` with the caller `lost_command_terminal` and no Stop script. Whether it finished.
    fn reap(
        &self,
        leftovers: &CommandTerminalLeftovers,
        hold: Rc<dyn ReapReportHold>,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>>;
}

#[derive(Clone)]
pub struct CommandTerminalParts {
    pub repos: ProjectRepos,
    pub sessions: Rc<dyn CommandTerminalSessions>,
    pub agents: Rc<dyn TerminalAgents>,
    pub clis: Rc<dyn TerminalClis>,
    pub hosts: Rc<dyn StartHosts>,
    pub accounts: Rc<dyn StartAccounts>,
    pub background_stops: Rc<dyn BackgroundStops>,
    pub ended: EndedCommandTerminals,
    pub settings: Rc<dyn Settings>,
    pub git: Rc<dyn StartGit>,
    pub disk: SessionDisk,
    pub shims: Arc<ShimLauncher>,
    pub holds: Rc<CommandHolds>,
    pub is_slash_command: Rc<IsSlashCommand>,
    pub tool_server: Rc<dyn ToolServer>,
    pub prompts: Rc<dyn SavedPrompts>,
    pub openings: Rc<dyn OpeningPrompts>,
    pub remotes: Rc<RemoteCommandTerminals>,
    pub history: Rc<CommandTerminalHistory>,
    pub browsers: Rc<CommandTerminalBrowserCleanup>,
    pub slots: Rc<CommandTerminalSlots>,
    pub reaps: Rc<dyn LostTerminalReaps>,
    pub launches: Rc<dyn LaunchReports>,
    /// `trackFeatureUsed`
    pub feature_used: Rc<dyn Fn(AnalyticsFeature)>,
    pub app: Rc<dyn AppState>,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
    /// The language the user reads.
    pub locale: Rc<dyn Fn() -> Locale>,
}

impl fmt::Debug for CommandTerminalParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalParts")
            .finish_non_exhaustive()
    }
}
