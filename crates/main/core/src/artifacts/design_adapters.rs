//! The agents of the app, each as a Design agent asks for it.

use std::sync::Arc;

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_accounts::env::build_session_env;
use kangentic_accounts::service;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_core::adapter::{self, AgentAdapter, Feature};
use kangentic_agent_core::agent_list::workflow_agent_facts;
use kangentic_agent_core::project_context::AppAgents;
use kangentic_agent_launch::launch::{
    ConversationResume, CreateSessionRequest, FreshLaunch, SessionIdRead,
};
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_artifacts::artifacts::outside::{
    Agents, ArtifactAgent, DesignAccount, DesignAdapter, DesignCommand, Designers,
};
use kangentic_shared_types::{
    AgentPermissionEntry, ExitSequenceStep, PermissionMode, ResolvedExecutionTarget, Secret,
};
use kangentic_transition_engine::transition_engine::LaunchAgent as _;

use super::design_app::{DesignApp, Result};
use crate::workflows::workflow_agents::{plain, secret};

impl Agents for DesignApp {
    fn get(&self, name: &str) -> Option<Arc<dyn ArtifactAgent>> {
        AppAgents(Arc::clone(&self.0.registry)).get(name)
    }

    fn names(&self) -> Vec<String> {
        AppAgents(Arc::clone(&self.0.registry)).names()
    }
}

impl Designers for DesignApp {
    fn designer(&self, name: &str) -> Option<Arc<dyn DesignAdapter>> {
        Some(Arc::new(Designer {
            base: Agents::get(self, name)?,
            adapter: Arc::clone(self.0.registry.get(name)?),
            app: self.clone(),
        }))
    }
}

/// One agent.
struct Designer {
    base: Arc<dyn ArtifactAgent>,
    adapter: Arc<dyn AgentAdapter>,
    app: DesignApp,
}

fn login(agent: &str, account: DesignAccount) -> service::ResolvedAccount {
    service::ResolvedAccount {
        id: account.id,
        agent: agent.to_owned(),
        kind: account.kind,
        env: plain(&account.env),
    }
}

/// The options of the command line, for the agent `agent`.
fn whole_options(agent: &str, command: &DesignCommand) -> adapter::SpawnCommandOptions {
    let command = command.clone();
    let resumes = command
        .conversation
        .as_ref()
        .is_some_and(|conversation| conversation.resumes);
    adapter::SpawnCommandOptions {
        permission_mode: command.permission_mode,
        project_root: Some(command.project_root),
        session_id: command.conversation.map(|conversation| conversation.id),
        resume: resumes,
        status_output_path: Some(command.outputs.status),
        events_output_path: Some(command.outputs.events),
        task_process_tag: Some(command.task_process_tag),
        shell: Some(command.shell),
        mcp_server_enabled: Some(true),
        mcp_server_url: Some(command.tool_server.url),
        mcp_server_token: Some(command.tool_server.token.0),
        browser_automation_enabled: command.browser_automation_enabled,
        model: command.model,
        effort: command.effort,
        system_prompt: command.system_prompt.map(str::to_owned),
        edit_folders: Some(command.edit_folders),
        skip_bypass_warning: command.skips_bypass_warning,
        pty_session_id: Some(command.session_id),
        cli_target: command.cli_target,
        account: command.account.map(|account| login(agent, account)),
        ..adapter::SpawnCommandOptions::new(
            command.agent_path,
            command.task_id,
            command.cwd,
            PermissionMode::Default,
        )
    }
}

#[async_trait]
impl ArtifactAgent for Designer {
    fn session_type(&self) -> String {
        self.base.session_type()
    }

    fn reads_transcripts(&self) -> bool {
        self.base.reads_transcripts()
    }

    fn publishes_artifacts(&self) -> bool {
        self.base.publishes_artifacts()
    }

    fn remote_cli_name(&self) -> Option<String> {
        self.base.remote_cli_name()
    }

    async fn is_installed(&self, override_path: Option<&str>) -> Result<bool> {
        self.base.is_installed(override_path).await
    }
}

#[async_trait]
impl DesignAdapter for Designer {
    fn name(&self) -> &str {
        self.adapter.name()
    }

    fn display_name(&self) -> &str {
        self.adapter.facts().display_name
    }

    fn permissions(&self) -> Vec<AgentPermissionEntry> {
        self.adapter.facts().permissions.clone()
    }

    fn default_permission(&self) -> PermissionMode {
        self.adapter.facts().default_permission
    }

    fn design_model(&self) -> Option<String> {
        self.adapter.facts().design_model.map(str::to_owned)
    }

    fn design_effort(&self) -> Option<String> {
        self.adapter.facts().design_effort.map(str::to_owned)
    }

    fn takes_system_prompt(&self) -> bool {
        self.adapter.has(Feature::TakesSystemPrompt)
    }

    fn artifact_publishing(&self) -> Option<Arc<dyn ArtifactPublishing>> {
        self.adapter.artifact_publishing()
    }

    fn tools_blocked_reason(&self, cwd: &str, place: Option<&CliPlace>) -> Option<String> {
        self.adapter.kangentic_mcp_blocked_reason(cwd, place)
    }

    async fn ensure_trust(&self, cwd: &str, place: Option<&CliPlace>) -> Result<()> {
        Ok(self.adapter.ensure_trust(cwd, place).await?)
    }

    fn reports_launch_session_id(&self, launch: &FreshLaunch) -> bool {
        self.adapter.reports_launch_session_id(launch)
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<ArtifactError> {
        let creating = self.adapter.create_session_id(request);
        let name = self.adapter.name();
        Box::pin(async move {
            match creating {
                Some(creating) => Ok(creating.await?),
                // It is asked only of an agent whose facts say that it can.
                None => Err(ArtifactError::Refused(format!(
                    "{name} makes no session of its own"
                ))),
            }
        })
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        self.adapter.abandon_fresh_session(session_id, server);
    }

    fn build_command(&self, command: &DesignCommand) -> Result<String> {
        let options = whole_options(self.adapter.name(), command);
        Ok(self.adapter.build_command(&options)?)
    }

    fn session_env(&self, command: &DesignCommand) -> Result<Option<IndexMap<String, Secret>>> {
        let own = self
            .adapter
            .build_env(&whole_options(self.adapter.name(), command))?;
        let account = command.account.as_ref().map(|account| plain(&account.env));
        Ok(build_session_env(own, account.as_ref()).map(secret))
    }

    fn release_command_hold(&self, cwd: &str, session_id: &str) {
        let (name, cwd, id) = (self.adapter.name(), cwd.to_owned(), session_id.to_owned());
        self.app.0.desk.tell(move |desk| {
            let parser = desk.agents.find(name).map(|agent| agent.parser());
            desk.starts.holds.release(parser.as_deref(), &cwd, &id);
        });
    }

    fn first_prompt_may_be_typed(&self, command: &DesignCommand) -> bool {
        let options = whole_options(self.adapter.name(), command);
        self.adapter.first_prompt_may_be_typed(&options)
    }

    fn exit_sequence(&self) -> Option<Vec<ExitSequenceStep>> {
        Some(self.adapter.facts().exit_sequence.clone())
    }

    fn names_missing_conversation(&self, output: &str, agent_session_id: &str) -> Option<bool> {
        self.adapter
            .has(Feature::NamesMissingConversation)
            .then(|| {
                self.adapter
                    .names_missing_conversation(output, agent_session_id)
            })
    }

    fn conversation_resume(&self) -> ConversationResume {
        workflow_agent_facts(self.adapter.facts()).resume
    }

    async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Result<Option<String>> {
        let conversation = adapter::Conversation {
            place: place.cloned(),
            ..adapter::Conversation::new(agent_session_id, cwd)
        };
        Ok(self
            .adapter
            .locate_session_history_file(conversation)
            .await?)
    }
}
