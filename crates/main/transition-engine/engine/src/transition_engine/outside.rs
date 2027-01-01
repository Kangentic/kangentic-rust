//! What a start of an agent asks of the rest of the app.

use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::launch::{FreshAgentSessionId, RemoteFileDeclaration};
use kangentic_agent_launch::prompt::{
    ExpiredConversationRecapInput, TaskVarsInput, TemplateVars, WorkflowXmlInput,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_remote_hosts::files::host_script::HostScriptRunner;
use kangentic_shared_types::{
    AgentLaunchOptionInfo, ConversationExpiredNotice, ExitSequenceStep, ResolvedExecutionTarget,
    ResumeAccountMatch, SessionRecord, SessionStatus, SpawnRemote, Task,
};
use tokio_util::sync::CancellationToken;

use super::options::{ResolvedAccount, SpawnCommandOptions};
use crate::StoredMode;
use crate::agent::{Agent, Asked};
use crate::cleanup::cleanup_outside::SessionEnds;

/// A new conversation that needs an id.
#[derive(Clone, Copy)]
pub struct FreshConversation<'a> {
    pub cli_path: &'a str,
    pub working_directory: &'a str,
    pub permission_mode: &'a StoredMode,
    pub non_interactive: Option<bool>,
    /// The message on the command line.
    pub prompt: Option<&'a str>,
    pub place: Option<&'a CliPlace>,
    pub server: Option<&'a ResolvedExecutionTarget>,
    pub signal: &'a CancellationToken,
}

/// An agent that a start can launch. A member that an adapter of the original may leave out has the answer of a
/// missing one here.
pub trait LaunchAgent: Agent {
    fn name(&self) -> &str;

    fn display_name(&self) -> &str;

    /// The kind its sessions are stored as.
    fn session_type(&self) -> &str;

    /// What reads its output, and holds its hooks.
    fn parser(&self) -> Rc<dyn AgentParser>;

    /// `supportsPlanAutoApproval`
    fn supports_plan_auto_approval(&self) -> bool {
        false
    }

    /// `restoresPermissionModeOnResume`
    fn restores_permission_mode_on_resume(&self) -> bool {
        false
    }

    /// `supportsWslCli`
    fn supports_wsl_cli(&self) -> bool {
        false
    }

    /// `supportsCallerSessionId`: the CLI takes an id the app chose.
    fn supports_caller_session_id(&self) -> bool;

    /// Whether [`first_prompt_may_be_typed`](Self::first_prompt_may_be_typed) is there. Only such an agent is
    /// started early.
    fn tells_if_first_prompt_may_be_typed(&self) -> bool;

    /// `firstPromptMayBeTyped`: this launch draws its input box in the alternate screen.
    fn first_prompt_may_be_typed(&self, options: &SpawnCommandOptions) -> bool;

    /// `launchOptions`
    fn launch_options(&self) -> &[AgentLaunchOptionInfo] {
        &[]
    }

    /// `getExitSequence`
    fn exit_sequence(&self) -> Vec<ExitSequenceStep> {
        vec![ExitSequenceStep::Keys("\u{3}".to_owned())]
    }

    /// `remoteCliName`: what its CLI is called on a host.
    fn remote_cli_name(&self) -> Option<&str>;

    /// `remoteFiles`: the files of a host it reads and writes while its command is built.
    fn remote_files(&self) -> Option<&RemoteFileDeclaration> {
        None
    }

    fn detect<'a>(&'a self, cli_path_override: Option<&'a str>) -> Asked<'a, AgentInfo>;

    /// Makes the folder one the agent starts in without asking.
    fn ensure_trust<'a>(&'a self, cwd: &'a str, target: Option<&'a CliTarget>) -> Asked<'a, ()>;

    /// `resolveFreshAgentSessionId`, which needs the adapter itself.
    fn fresh_session_id<'a>(
        &'a self,
        conversation: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId>;

    /// `abandonFreshSession`: drops a conversation on an agent server whose launch was called off.
    fn abandon_fresh_session(&self, agent_session_id: &str, server: &ResolvedExecutionTarget);

    /// Writes the hooks of the session too.
    ///
    /// # Errors
    /// When a file cannot be written.
    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught>;

    /// `buildEnv`
    ///
    /// # Errors
    /// When something it needs cannot be read.
    fn build_env(&self, _options: &SpawnCommandOptions) -> Result<Option<Environment>, Caught> {
        Ok(None)
    }
}

/// Builds the command again with a model and an effort, for a start that waited for its turn.
pub type RebuildCommand = Rc<dyn Fn(Option<&str>, Option<&str>) -> Result<String, Caught>>;

/// A terminal to open with an agent in it.
#[derive(Clone)]
pub struct AgentStart {
    pub request: SpawnRequest,
    /// `SpawnSessionInput.rebuildCommand`. `None` for one that never waits.
    pub rebuild: Option<RebuildCommand>,
}

/// The terminals (`SessionManager`).
pub trait StartSessions: SessionEnds {
    /// The shell the user chose.
    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>>;

    /// Opens the terminal, or puts it in the queue. Answers which.
    fn spawn(&self, start: AgentStart) -> LocalBoxFuture<'_, Result<SessionStatus, Caught>>;

    /// `markIdleAuthoritative`: the agent waits for input.
    fn mark_idle(&self, session_id: &str);

    /// `getAgentReportedTranscriptPath`
    fn reported_transcript_path(&self, session_id: &str) -> Option<String>;

    /// `reannounceOpenTurn`: tells of a turn that began before the session had a row.
    fn reannounce_open_turn(&self, session_id: &str);

    fn is_hidden_until_adopted(&self, session_id: &str) -> bool;

    /// Whether the agent shows its input box, waiting for that for no longer than `wait`. No once the signal ends.
    fn await_alt_screen<'a>(
        &'a self,
        session_id: &'a str,
        wait: Duration,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, bool>;

    /// Shows a hidden session. No when it has ended.
    fn adopt(&self, session_id: &str) -> bool;

    /// The conversation the session's agent reported.
    fn agent_session_id(&self, session_id: &str) -> Option<String>;

    /// `getFreeAgentSlots() > 0`
    fn has_free_agent_slot(&self) -> bool;

    fn has_session_for_task(&self, task_id: &str) -> bool;

    /// Whether the task's column has no room for another agent.
    fn column_blocks(&self, task_id: &str, project_id: &str) -> bool;
}

/// A conversation that a resume opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumedConversation<'a> {
    pub agent_session_id: &'a str,
    pub cwd: &'a str,
}

/// The logins agents run on. In `conversation`, `None` is no resume or a conversation that nobody knows, and
/// `Some(None)` is one that ran on no stored login.
pub trait StartAccounts {
    /// `resolveSpawnAccount`. A failure is `None`.
    fn resolve<'a>(
        &'a self,
        agent_name: &'a str,
        chosen: Option<&'a str>,
        conversation: Option<Option<&'a str>>,
        resume: Option<ResumedConversation<'a>>,
    ) -> LocalBoxFuture<'a, Option<ResolvedAccount>>;

    /// `conversationAccountOf`
    fn conversation_account(
        &self,
        records: &[SessionRecord],
        agent_session_id: Option<&str>,
        is_resume: bool,
    ) -> Option<Option<String>>;

    /// `resumeAccountMatch`
    fn resume_match(
        &self,
        conversation: Option<Option<&str>>,
        account: Option<&ResolvedAccount>,
    ) -> ResumeAccountMatch;

    /// `buildSessionEnv`: the agent's own environment with the login's over it.
    fn session_env(
        &self,
        agent_env: Option<Environment>,
        account: Option<&ResolvedAccount>,
    ) -> Option<Environment>;

    /// `stopBackgroundSessionOnAccount`. Answers whether one was stopped.
    fn stop_background_session(
        &self,
        agent: &Rc<dyn LaunchAgent>,
        agent_session_id: &str,
        cli_path: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Caught>>;
}

/// What a resume stops a background session with, on the accounts of the agent.
pub fn background_stopper(
    accounts: &Rc<dyn StartAccounts>,
    agent: &Rc<dyn LaunchAgent>,
) -> impl Fn(&str, &str) -> LocalBoxFuture<'static, Result<bool, Caught>> + use<> {
    let (accounts, agent) = (Rc::clone(accounts), Rc::clone(agent));
    move |id: &str, cli_path: &str| accounts.stop_background_session(&agent, id, cli_path)
}

/// Where a start finds the agent's CLI.
#[derive(Debug, Clone, PartialEq)]
pub struct StartCli {
    pub cli_path: String,
    /// The place it is in, when that is not this computer.
    pub cli_target: Option<CliTarget>,
    /// Set for a project on a host.
    pub remote: Option<SpawnRemote>,
    pub version: Option<String>,
}

/// The files of a host that were copied here for a start.
pub trait PulledFiles {
    /// `pushHostFilesForSpawn`: writes back what the start changed, and keeps them for the session.
    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>>;

    /// The start failed, so they are let go.
    fn abandon(&self);
}

/// The hosts that projects can be on.
pub trait StartHosts {
    /// `resolveSpawnCli`: the CLI on the project's host, or on this computer. `None` when it is not installed.
    fn find_cli<'a>(
        &'a self,
        project_path: Option<&'a str>,
        cwd: &'a str,
        agent: &'a dyn LaunchAgent,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Caught>>;

    /// `resolveRemoteLaunch(..) !== null`
    fn runs_on_host<'a>(
        &'a self,
        project_path: Option<&'a str>,
        cwd: &'a str,
        agent: &'a dyn LaunchAgent,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>>;

    /// `withAttachmentsOnHost`: copies the files to the host, and gives the text that names them there.
    fn attachments_on_host<'a>(
        &'a self,
        project_path: Option<&'a str>,
        local_paths: &'a [String],
        attachments_text: Option<String>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>>;

    /// `pullHostFilesFor`. `None` for an agent that needs none, and on this computer.
    fn pull_files<'a>(
        &'a self,
        files: Option<&'a RemoteFileDeclaration>,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> LocalBoxFuture<'a, Result<Option<Rc<dyn PulledFiles>>, Caught>>;

    /// `hostScriptRunner`. `None` for a project on this computer.
    ///
    /// # Errors
    /// When nobody can say where the project is.
    fn script_runner(
        &self,
        project_path: Option<&str>,
        local_folder: &str,
    ) -> Result<Option<HostScriptRunner>, Caught>;
}

/// The rest of the app.
pub trait StartApp {
    /// `resolveTaskTemplateVars`, with the app's own host.
    fn template_vars(&self, input: &TaskVarsInput<'_>) -> TemplateVars;

    /// `readWorkflowPromptFacts`. `None` for a task of no workflow.
    fn workflow_facts(&self, task: &Task, project_id: &str) -> Option<WorkflowXmlInput>;

    /// `getDevPortForTask`
    fn dev_port(&self, task_id: &str) -> Option<u16>;

    /// `buildExpiredConversationRecap`, with the project's sources.
    fn expired_recap<'a>(
        &'a self,
        input: &'a ExpiredConversationRecapInput,
    ) -> LocalBoxFuture<'a, String>;

    /// The commit the folder is at.
    fn start_head<'a>(&'a self, cwd: &'a str)
    -> LocalBoxFuture<'a, Result<Option<String>, Caught>>;

    /// Tells the user that a new conversation took the place of one that is gone.
    fn conversation_expired(&self, notice: ConversationExpiredNotice);

    /// `recordKangenticTypedInProject`: what the agent gets as input came from the app, and not from the user.
    fn note_typed(&self, project_id: &str, session_id: &str, text: &str);

    /// `markRecapSession`: the session's first turn only answers a recap.
    fn mark_recap(&self, session_id: &str);

    /// `appendCallerSession`: the MCP server's address, with the session that calls it.
    fn caller_url(&self, server_url: Option<&str>, session_id: &str) -> Option<String>;
}
