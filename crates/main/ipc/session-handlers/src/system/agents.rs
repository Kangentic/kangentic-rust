//! Which agents there are, whether a server of theirs answers, and a name for a task.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_accounts::service::config_changed::AccountsConfigChanges;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_core::agent_list::{
    AgentList, AgentListHooks, CliPathOverrides, HostProbe, Inventory, name_learned_models,
};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::launch::{SummarizeSlots, probe_failure_status};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, is_defect_or_environment_failure,
};
use kangentic_automations::app::ErrorFacts;
use kangentic_automations::{AutomationAgent, AutomationAgentJob, NamingCall};
use kangentic_i18n::t;
use kangentic_ipc_task_lifecycle::automations::automation_agent_deps::automation_agent_config;
use kangentic_remote_hosts::hosting::remote_hosting::RemoteHosting;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentDetectionInfo, AgentExecutionServer, AgentSummarizeInput, AgentSummarizeResult,
    BackgroundCallJob, Is, RemoteServerStatus, ipc,
};
use kangentic_workflows::agent::agent_app::Settings;

use super::{Broadcasts, filled};
use crate::app::{Failure, HANDLER_STEP, ProjectRepos, Reports};

/// The agents this app knows, as they are on this computer and on a host.
pub trait AgentCatalog {
    /// `listAgents`
    fn list(
        &self,
        cli_paths: &CliPathOverrides,
        force_refresh: bool,
    ) -> LocalBoxFuture<'static, Result<Inventory, Caught>>;

    /// `listAgentsOnHost`
    fn list_on_host(
        &self,
        host_id: &str,
        probe: HostProbe,
        force_refresh: bool,
    ) -> LocalBoxFuture<'static, Result<Inventory, Caught>>;

    /// `nameLearnedModels`: gives the models that sessions ran on the names the agents have for them.
    fn name_learned_models(
        &self,
        agents: &[AgentDetectionInfo],
        learned: &IndexMap<String, Vec<String>>,
    ) -> Vec<AgentDetectionInfo>;

    /// Whether the agent can run on a server of its own: `adapter?.remoteExecution`.
    fn runs_on_servers(&self, agent_name: &str) -> bool;

    /// `remoteExecution.probeServer`. `None` for an agent that runs on none.
    fn probe_server(
        &self,
        agent_name: &str,
        server: AgentExecutionServer,
    ) -> Option<LocalBoxFuture<'static, Result<RemoteServerStatus, Caught>>>;
}

/// The running app's own.
#[derive(Clone)]
pub struct AppAgentCatalog {
    pub list: AgentList,
    pub registry: Arc<AgentRegistry>,
}

impl AgentCatalog for AppAgentCatalog {
    fn list(
        &self,
        cli_paths: &CliPathOverrides,
        force_refresh: bool,
    ) -> LocalBoxFuture<'static, Result<Inventory, Caught>> {
        let (list, cli_paths) = (self.list.clone(), cli_paths.clone());
        Box::pin(async move { list.list(&cli_paths, force_refresh).await })
    }

    fn list_on_host(
        &self,
        host_id: &str,
        probe: HostProbe,
        force_refresh: bool,
    ) -> LocalBoxFuture<'static, Result<Inventory, Caught>> {
        let (list, host_id) = (self.list.clone(), host_id.to_owned());
        Box::pin(async move { list.list_on_host(&host_id, probe, force_refresh).await })
    }

    fn name_learned_models(
        &self,
        agents: &[AgentDetectionInfo],
        learned: &IndexMap<String, Vec<String>>,
    ) -> Vec<AgentDetectionInfo> {
        name_learned_models(&self.registry, agents, Some(learned))
    }

    fn runs_on_servers(&self, agent_name: &str) -> bool {
        let agent = self.registry.get(agent_name);
        agent.is_some_and(|agent| agent.remote_execution().is_some())
    }

    fn probe_server(
        &self,
        agent_name: &str,
        server: AgentExecutionServer,
    ) -> Option<LocalBoxFuture<'static, Result<RemoteServerStatus, Caught>>> {
        let servers = self.registry.get(agent_name)?.remote_execution()?;
        Some(servers.probe_server(server))
    }
}

impl fmt::Debug for AppAgentCatalog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppAgentCatalog")
            .finish_non_exhaustive()
    }
}

/// `context.remoteHosting`, for the agents of a project on a host.
pub trait AgentHosts {
    /// `remoteOfProjectPath`: the host that has the project. `None` for one of this computer.
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn host_of(&self, project_path: &str) -> Result<Option<String>, Failure>;

    /// `probeAgent`, of one host.
    fn probe(&self, host_id: &str) -> HostProbe;
}

impl AgentHosts for Arc<RemoteHosting> {
    fn host_of(&self, project_path: &str) -> Result<Option<String>, Failure> {
        let remote = self.remote_of_project_path(project_path)?;
        Ok(remote.map(|remote| remote.host_id))
    }

    fn probe(&self, host_id: &str) -> HostProbe {
        let (hosting, host_id) = (self.clone(), host_id.to_owned());
        Arc::new(move |cli_name| {
            let (hosting, host_id) = (hosting.clone(), host_id.clone());
            Box::pin(async move { hosting.probe_agent(&host_id, cli_name).await })
        })
    }
}

/// Asks the agent that was found for a name.
pub type AskForName =
    Box<dyn FnOnce(String, NamingCall) -> LocalBoxFuture<'static, Result<String, Failure>>>;

/// The agent that names tasks.
pub trait NamingAgent {
    /// `resolveAutomationAgent(automationAgentDeps(context, projectPath), 'naming')`, and why there is none.
    fn resolve(
        &self,
        project_path: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<AskForName, String>>;
}

/// The one that Settings names.
#[derive(Clone)]
pub struct AppNamingAgent {
    pub agent: Rc<AutomationAgent>,
    pub settings: Rc<dyn Settings>,
}

impl NamingAgent for AppNamingAgent {
    fn resolve(
        &self,
        project_path: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<AskForName, String>> {
        let config = automation_agent_config(&*self.settings, project_path);
        let agent = self.agent.clone();
        Box::pin(async move {
            let found = agent.resolve(&config, AutomationAgentJob::Naming).await;
            let found = found.map_err(|gap| gap.reason)?;
            let ask: AskForName = Box::new(move |prompt, call| {
                Box::pin(async move { agent.run_naming_call(&found, prompt, call).await })
            });
            Ok(ask)
        })
    }
}

impl fmt::Debug for AppNamingAgent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppNamingAgent")
            .finish_non_exhaustive()
    }
}

/// `setAgentListHooks` and `setFirstLiveDetectionListener`. The list tells `changed` from any thread, and
/// [`AgentMessages::inventory_changed`] belongs on the app's own.
pub fn follow_agent_list(
    list: &AgentList,
    detection: &DetectionServices,
    reports: Arc<dyn ErrorReports>,
    changed: Arc<dyn Fn() + Send + Sync>,
) {
    list.set_hooks(AgentListHooks {
        on_changed: Some(changed),
        failure_reporter: Some(Arc::new(ChokepointReporter::new("agent_list", reports))),
    });
    let list = list.clone();
    detection.set_first_live_detection_listener(Some(Arc::new(move || list.agent_now_in_use())));
}

/// `noteInstalledAgentsChanged`
pub trait InstalledAgentsNews {
    fn installed_agents_changed(&self);
}

impl InstalledAgentsNews for Arc<AccountsConfigChanges> {
    fn installed_agents_changed(&self) {
        self.note_installed_agents_changed();
    }
}

/// The messages about agents.
#[derive(Clone)]
pub struct AgentMessages {
    pub repos: ProjectRepos,
    pub settings: Rc<dyn Settings>,
    pub catalog: Rc<dyn AgentCatalog>,
    /// `None` when the app has no projects on a host.
    pub hosts: Option<Rc<dyn AgentHosts>>,
    pub naming: Rc<dyn NamingAgent>,
    pub slots: Arc<SummarizeSlots>,
    pub timers: Rc<Timers>,
    pub windows: Rc<dyn Broadcasts>,
    pub accounts: Rc<dyn InstalledAgentsNews>,
    pub reports: Rc<dyn Reports>,
    pub error_facts: Rc<dyn ErrorFacts>,
}

fn not_reachable(reason: String) -> RemoteServerStatus {
    RemoteServerStatus::NotReachable {
        reachable: Is,
        reason,
    }
}

impl AgentMessages {
    /// The `onChanged` of the agent list: a read in the background found something else than was shown.
    pub fn inventory_changed(&self) {
        self.windows.broadcast(ipc::AGENT_LIST_CHANGED);
        self.accounts.installed_agents_changed();
    }

    /// `IPC.AGENT_LIST`: the agents of a project's computer, and of the open project without a path. An empty path
    /// is no project.
    ///
    /// # Errors
    /// When the projects or the agents cannot be read.
    pub async fn list(
        &self,
        force_refresh: Option<bool>,
        project_path: Option<String>,
    ) -> Result<Vec<AgentDetectionInfo>, Failure> {
        let force_refresh = force_refresh.unwrap_or(false);
        let global = self.settings.global();
        let project_path = filled(project_path.or_else(|| self.repos.open.path()));
        if let (Some(path), Some(hosts)) = (&project_path, &self.hosts)
            && let Some(host_id) = hosts.host_of(path)?
        {
            let probe = hosts.probe(&host_id);
            let agents = self
                .catalog
                .list_on_host(&host_id, probe, force_refresh)
                .await?;
            return Ok(agents.to_vec());
        }
        let effective =
            project_path.map_or_else(|| global.clone(), |path| self.settings.effective(&path));
        let agents = self.catalog.list(&effective.agent.cli_paths, force_refresh);
        let agents = agents.await?;
        let learned = &global.discovered_models_by_agent;
        Ok(self.catalog.name_learned_models(&agents, learned))
    }

    /// `IPC.AGENT_PROBE_EXECUTION_SERVER`: whether the agent's server that Settings names answers.
    pub async fn probe_execution_server(&self, agent_name: &str) -> RemoteServerStatus {
        if !self.catalog.runs_on_servers(agent_name) {
            return not_reachable(t!(
                "{agentName} does not support remote execution",
                agentName = agent_name
            ));
        }
        let config = self.settings.global();
        let server = config.agent.execution_servers.get(agent_name).cloned();
        let Some(probing) = server.and_then(|server| self.catalog.probe_server(agent_name, server))
        else {
            return not_reachable(t!("No server configured"));
        };
        probing.await.unwrap_or_else(|error| {
            let message = error.is_error().then(|| error.to_string());
            probe_failure_status(message.as_deref())
        })
    }

    /// `IPC.AGENT_SUMMARIZE`: a name for a task, from what its prompt says.
    pub async fn summarize(&self, input: AgentSummarizeInput) -> AgentSummarizeResult {
        match self.name_task(input).await {
            Ok(title) => AgentSummarizeResult::Ok { ok: Is, title },
            Err(error) => {
                if is_defect_or_environment_failure(&self.error_facts.caught(&*error)) {
                    let tags = [("area", "system"), ("step", "summarize")];
                    self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                }
                AgentSummarizeResult::Failed {
                    ok: Is,
                    reason: error.to_string(),
                }
            }
        }
    }

    async fn name_task(&self, input: AgentSummarizeInput) -> Result<String, Failure> {
        let prompt = js::trim(&input.prompt);
        if prompt.is_empty() {
            return Err(NoName::EmptyPrompt.into());
        }
        let limit = self.settings.global().auto_name_rate_limit_per_hour;
        let project_id = input.project_id.flatten();
        let project_path = match project_id.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => self.repos.projects.get(id)?.map(|project| project.path),
            None => self.repos.open.path(),
        };
        let resolved = self.naming.resolve(project_path.as_deref()).await;
        let ask = resolved.map_err(NoName::NoAgent)?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of milliseconds"
        )]
        let now_ms = self.timers.now_ms() as i64;
        if !self.slots.try_acquire(limit.get(), now_ms) {
            return Err(NoName::RateLimit(limit.to_string()).into());
        }
        let call = NamingCall {
            project_id: project_id.or_else(|| self.repos.open.id()),
            job: BackgroundCallJob::TaskTitle,
            task_id: input.task_id.flatten(),
        };
        let title = ask(prompt.to_owned(), call).await?;
        if title.is_empty() {
            return Err(NoName::EmptyTitle.into());
        }
        Ok(title)
    }
}

/// Why a task got no name, when nothing broke.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum NoName {
    #[error("empty prompt")]
    EmptyPrompt,
    #[error("{0}")]
    NoAgent(String),
    #[error("rate limit reached ({0}/hour); try again later or raise the cap in Settings")]
    RateLimit(String),
    #[error("summarize produced empty output")]
    EmptyTitle,
}

impl fmt::Debug for AgentMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentMessages")
            .finish_non_exhaustive()
    }
}
