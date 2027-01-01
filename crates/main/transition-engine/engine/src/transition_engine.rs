//! Starts a task's agent, and runs a column's automations.
//!
//! The original is one class. Its starts are [`AgentStarts`] here: a start of the task's agent, a start for an
//! old `spawn_agent` automation, and an agent that is started early, while the task's worktree is still set up.
//! Its automations are [`ColumnAutomations`].

use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::agent::cli::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_agent_common::agent::cli::cli_target::CliTargets;
use kangentic_agent_common::node_path::WorkingDirectory;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_agent_launch::prompt::{TaskVarsInput, TemplateMove, TemplateVars};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::disk::DiskError;
use kangentic_database::Stamps;
use kangentic_db_repositories::{AttachmentRepository, LocalAttachmentFiles, RepositoryError};
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AgentExecutionServer, AgentProjectExecution, AutomationConfig, LaunchStartPath, Secret, Task,
};
use tokio_util::sync::CancellationToken;

use crate::StoredMode;
use crate::project_rows::ProjectRows;
use crate::resume::resume_prompt_delivery::IsSlashCommand;
use crate::sessions::session_disk::SessionDisk;
use crate::spawn::early_agent::EarlyAgentHandle;

mod automations;
mod early;
mod hosts;
mod launch;
mod options;
mod outside;
mod start;

pub use automations::{
    AutomationGroup, AutomationRunner, CheckConditions, ColumnAutomations, ConditionCall,
    ConditionGap, ConditionGapCause, ConditionInput, ConditionMove, ConditionRow, ConditionTask,
    ConditionsUnchecked, GroupColumns, GroupError, GroupOptions, HeldRow, condition_input,
};
pub use early::EarlyStart;
pub use hosts::ProjectStartHosts;
pub use options::{ResolvedAccount, SpawnCommandOptions};
pub use outside::{
    AgentStart, FreshConversation, LaunchAgent, PulledFiles, RebuildCommand, ResumedConversation,
    StartAccounts, StartApp, StartCli, StartHosts, StartSessions, background_stopper,
};

/// `TransitionEngineConfig`: the project, and the settings that hold in it.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionEngineConfig {
    pub permission_mode: StoredMode,
    pub project_path: Option<String>,
    pub project_id: String,
    pub project_name: Option<String>,
    pub design_guide: String,
    /// `gitConfig.defaultBaseBranch`
    pub default_base_branch: String,
    pub mcp_server_enabled: Option<bool>,
    pub browser_automation_enabled: Option<bool>,
    pub mcp_server_url: Option<String>,
    pub mcp_server_token: Option<Secret>,
    pub default_agent: String,
    pub cli_path_overrides: IndexMap<String, Option<String>>,
    pub execution_servers: IndexMap<String, AgentExecutionServer>,
    pub execution: IndexMap<String, AgentProjectExecution>,
    pub launch_options: IndexMap<String, IndexMap<String, bool>>,
}

/// What a new conversation opens on in place of the prompt that a lost one is still owed. `None` for no message.
pub type OwedPromptOpening = Rc<dyn Fn(Option<&str>) -> Option<String>>;

/// `SpawnOverrides`: what one start does differently.
#[derive(Clone, Default)]
pub struct SpawnOverrides {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The login the user chose.
    pub account_id: Option<String>,
    /// What the agent is told when its session starts, besides its first message.
    pub session_start_context: Option<String>,
    /// The column whose own conversation this is. `None` for the task's.
    pub isolated_swimlane_id: Option<String>,
    /// Begins a new conversation even when there is one to continue.
    pub force_fresh: bool,
    /// An agent that was started for the task while its worktree was set up.
    pub early_agent: Option<Rc<EarlyAgentHandle>>,
    pub start_path: Option<LaunchStartPath>,
    /// Starts nothing unless the task's conversation can go on.
    pub resume_only: bool,
    /// The task stays in its column, so a resume may keep the mode the user last set.
    pub keep_session_mode: bool,
    pub owed_prompt_opening: Option<OwedPromptOpening>,
    /// Puts the message that came with the move under the column's first message.
    pub carried_message_joins_template: bool,
    /// The column's first message. `None` takes the app's.
    pub first_message: Option<String>,
}

/// What a start of a task's agent is asked with.
#[derive(Clone, Copy)]
pub struct StartOptions<'a> {
    /// The mode of the task's column.
    pub permission_override: Option<&'a StoredMode>,
    /// The message to open on, when the column has none or the conversation goes on.
    pub resume_prompt: Option<&'a str>,
    pub agent_override: Option<&'a str>,
    /// What goes before the first message, such as a handoff from another agent.
    pub handoff_prompt_prefix: Option<&'a str>,
    pub overrides: &'a SpawnOverrides,
    pub signal: &'a CancellationToken,
}

/// Why a start that was to go on with a conversation began a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOverReason {
    /// The agent never wrote the old one.
    NeverStarted,
    /// It is gone.
    Expired,
}

impl StartOverReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NeverStarted => "never-started",
            Self::Expired => "expired",
        }
    }
}

/// What became of a start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnOutcome {
    pub start_over: Option<StartOverReason>,
    /// The agent opens on a recap and is to answer nothing but that.
    pub recap_only: bool,
    /// The message that did not go out with the start.
    pub unsent_prompt: Option<String>,
    /// The message the new conversation opens on, which is still to be typed.
    pub typed_opening: Option<String>,
    /// Nothing was started, because the conversation cannot go on ([`SpawnOverrides::resume_only`]).
    pub declined: bool,
}

/// Why a start did not happen.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    CalledOff(#[from] AbortError),
    #[error("No agent adapter registered for \"{0}\"")]
    UnknownAgent(String),
    #[error(transparent)]
    CliNotFound(#[from] AgentCliNotFoundError),
    #[error(transparent)]
    Configuration(#[from] UserConfigurationError),
    #[error("Cannot create session directory at {}: {source}", .source.path.display())]
    SessionDirectory { source: DiskError },
    #[error(transparent)]
    Rows(#[from] RepositoryError),
    #[error(transparent)]
    Failed(Caught),
}

impl From<Caught> for StartError {
    fn from(error: Caught) -> Self {
        if error.error().name.as_deref() == Some("AbortError") {
            return Self::CalledOff(AbortError);
        }
        Self::Failed(error)
    }
}

/// `agentRegistry.get`
pub type FindAgent = Rc<dyn Fn(&str) -> Option<Rc<dyn LaunchAgent>>>;

/// The app around the starts of one project.
#[derive(Clone)]
pub struct StartParts {
    /// Read anew for each start. A project that cannot be read starts nothing.
    pub config: Rc<dyn Fn() -> Result<TransitionEngineConfig, RepositoryError>>,
    pub rows: Rc<dyn ProjectRows>,
    /// The ids of new sessions.
    pub stamps: Rc<dyn Stamps>,
    pub timers: Rc<Timers>,
    pub agents: FindAgent,
    pub sessions: Rc<dyn StartSessions>,
    pub accounts: Rc<dyn StartAccounts>,
    pub hosts: Rc<dyn StartHosts>,
    pub app: Rc<dyn StartApp>,
    /// Holds what the agent's hooks ask when it wants its plan approved, too.
    pub holds: Rc<CommandHolds>,
    pub is_slash_command: Rc<IsSlashCommand>,
    pub shims: Arc<ShimLauncher>,
    pub cli_targets: Arc<CliTargets>,
    pub disk: SessionDisk,
    /// Where a project with no folder runs its agents.
    pub app_folder: Rc<dyn WorkingDirectory>,
}

/// Where a start takes its message and its agent from.
#[derive(Debug, Clone, Copy, Default)]
struct StartConfig<'a> {
    agent: Option<&'a str>,
    prompt_template: Option<&'a str>,
    non_interactive: Option<bool>,
}

/// Starts the agents of a project's tasks.
#[derive(Clone)]
pub struct AgentStarts {
    parts: StartParts,
}

impl AgentStarts {
    #[must_use]
    pub const fn new(parts: StartParts) -> Self {
        Self { parts }
    }

    /// `resumeSuspendedSession`: goes on with the task's conversation, or begins one with the column's message.
    ///
    /// # Errors
    /// When it is called off, or no agent could be started.
    pub async fn start(
        &self,
        task: &Task,
        skip_prompt_template: bool,
        options: StartOptions<'_>,
    ) -> Result<SpawnOutcome, StartError> {
        throw_if_called_off(options.signal)?;
        let template_vars = self.template_vars(task, None, None)?;
        let first_message = options.overrides.first_message.as_deref();
        let config = StartConfig {
            prompt_template: (!skip_prompt_template)
                .then(|| first_message.unwrap_or(DEFAULT_SPAWN_PROMPT_TEMPLATE)),
            ..StartConfig::default()
        };
        self.start_agent(config, task, template_vars, options).await
    }

    /// `runLegacySpawnAgent`: the same for an old automation that starts an agent with a message of its own.
    ///
    /// # Errors
    /// See [`start`](Self::start).
    pub async fn start_for_automation(
        &self,
        config: &AutomationConfig,
        task: &Task,
        permission_override: Option<&StoredMode>,
        agent_override: Option<&str>,
        overrides: &SpawnOverrides,
        signal: &CancellationToken,
    ) -> Result<SpawnOutcome, StartError> {
        let template_vars = self.template_vars(task, None, None)?;
        let config = StartConfig {
            agent: config.agent.as_deref(),
            prompt_template: config.prompt_template.as_deref(),
            non_interactive: config.non_interactive,
        };
        let options = StartOptions {
            permission_override,
            resume_prompt: None,
            agent_override,
            handoff_prompt_prefix: None,
            overrides,
            signal,
        };
        self.start_agent(config, task, template_vars, options).await
    }

    /// The values for a message about the task.
    fn template_vars(
        &self,
        task: &Task,
        task_move: Option<&TemplateMove>,
        agent_reply: Option<&str>,
    ) -> Result<TemplateVars, RepositoryError> {
        let config = (self.parts.config)()?;
        let attachment_paths = self.attachment_paths(&task.id)?;
        let workflow = self.parts.app.workflow_facts(task, &config.project_id);
        Ok(self.parts.app.template_vars(&TaskVarsInput {
            task,
            default_base_branch: &config.default_base_branch,
            attachment_paths: &attachment_paths,
            dev_port: self.parts.app.dev_port(&task.id),
            project_path: config.project_path.as_deref(),
            project_name: config.project_name.as_deref(),
            task_move,
            agent_reply,
            workflow: workflow.as_ref(),
            design_guide: Some(&config.design_guide),
        }))
    }

    fn attachment_paths(&self, task_id: &str) -> Result<Vec<String>, RepositoryError> {
        self.parts.rows.read(|connection, stamps| {
            // Only the rows are read, and no file.
            AttachmentRepository::new(connection, stamps, &LocalAttachmentFiles)
                .get_paths_for_task(task_id)
        })
    }
}

fn throw_if_called_off(signal: &CancellationToken) -> Result<(), AbortError> {
    if signal.is_cancelled() {
        return Err(AbortError);
    }
    Ok(())
}

/// Whether there is more than white space in it (`text?.trim()`).
fn has_text(text: Option<&str>) -> bool {
    text.is_some_and(|text| !kangentic_shared_domain::js::trim(text).is_empty())
}

#[cfg(test)]
mod tests {
    use kangentic_analytics::analytics::caught::Facts;

    use super::{Caught, StartError};

    /// A start that was called off is not one that failed, so nobody is told of an error.
    #[test]
    fn takes_an_abort_from_the_app_as_a_start_that_was_called_off() {
        let named = |name: &str| {
            let mut facts = Facts::default();
            facts.error.name = Some(name.to_owned());
            StartError::from(Caught::new(facts, None))
        };
        assert!(matches!(named("AbortError"), StartError::CalledOff(_)));
        assert!(matches!(named("Error"), StartError::Failed(_)));
    }
}
