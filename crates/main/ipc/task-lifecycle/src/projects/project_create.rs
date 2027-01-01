//! `project-create.ts`: registers a project, and gives it what the last one had.

use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_analytics::analytics::client::Analytics;
use kangentic_analytics::analytics::usage::{OnboardingMilestone, UsageAnalytics};
use kangentic_app_traits::PartError;
use kangentic_artifacts::artifacts::first_design_agent::{HostPrograms, choose_first_design_agent};
use kangentic_artifacts::artifacts::outside as design;
use kangentic_config::config::{ConfigManager, Values, pick_overridable_subset};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_i18n::compare_text;
use kangentic_remote_hosts::hosting::remote_hosting::RemoteHosting;
use kangentic_remote_hosts::sessions::host_agent_probe::{
    HostAgentStatus, HostCommandRunner, probe_agent_on_host,
};
use kangentic_remote_hosts::ssh::ssh_host_admin::SshHostAdmin;
use kangentic_shared_domain::js;
use kangentic_shared_types::ipc::PROJECT_FOLDER_NOT_WRITABLE_PREFIX;
use kangentic_shared_types::{
    DEFAULT_AGENT, Project, ProjectCreateInput, ProjectOpenByPathOverrides,
};
use kangentic_workflows::agent::agent_app::Settings;
use kangentic_workflows::app::{Databases, Projects};
use serde_json::json;

use crate::app::{Agents, Failure, HANDLER_STEP, Reports, ToolServer};
use crate::files::node_errors::{node_code, node_failure};
use crate::projects::project_folder_removal::ProjectDeletions;

/// The settings a project has of its own. The real one is the [`ConfigManager`].
pub trait ProjectOverrides {
    /// `loadProjectOverrides`
    fn load(&self, project_path: &str) -> Option<Values>;

    /// `saveProjectOverrides`
    fn save(&self, project_path: &str, settings: Values);

    /// `getProjectOverridableDefaults`
    fn defaults(&self) -> Values;
}

impl ProjectOverrides for ConfigManager {
    fn load(&self, project_path: &str) -> Option<Values> {
        self.load_project_overrides(Path::new(project_path))
    }

    fn save(&self, project_path: &str, settings: Values) {
        self.save_project_overrides(Path::new(project_path), settings);
    }

    fn defaults(&self) -> Values {
        self.project_overridable_defaults()
    }
}

/// `projectRepo.create`
pub trait NewProjects {
    /// # Errors
    /// When the global database cannot be written.
    fn create(&self, input: &ProjectCreateInput) -> Result<Project, Failure>;
}

/// `context.remoteHosting.admin`, as far as a new project asks it.
pub trait RemoteProjects {
    /// `prepareRemoteProject`: makes the folder here that stands for the one on the host.
    fn prepare<'a>(
        &'a self,
        requested: &'a ProjectCreateInput,
    ) -> LocalBoxFuture<'a, Result<ProjectCreateInput, Failure>>;

    /// `removeShellFolder`
    fn remove_shell_folder<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()>;
}

impl RemoteProjects for SshHostAdmin {
    fn prepare<'a>(
        &'a self,
        requested: &'a ProjectCreateInput,
    ) -> LocalBoxFuture<'a, Result<ProjectCreateInput, Failure>> {
        Box::pin(async { Ok(self.prepare_remote_project(requested.clone()).await?) })
    }

    fn remove_shell_folder<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            Self::remove_shell_folder(self, folder).await;
        })
    }
}

/// `chooseFirstDesignAgent(context, installedOnHost)`
pub trait FirstDesignAgent {
    /// `host_id` is the host of a first project that is not on this computer.
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn choose<'a>(&'a self, host_id: Option<&'a str>) -> LocalBoxFuture<'a, Result<(), Failure>>;
}

/// Picks it from the agents of this computer, or of the host.
pub struct InstalledDesignAgent {
    pub projects: Arc<dyn kangentic_app_traits::Projects>,
    pub settings: Arc<dyn kangentic_app_traits::Settings>,
    pub agents: Arc<dyn design::Agents>,
    pub hosting: Option<Arc<RemoteHosting>>,
}

struct ProgramsOn<'a> {
    run: &'a HostCommandRunner,
    host_id: &'a str,
}

#[async_trait]
impl HostPrograms for ProgramsOn<'_> {
    async fn has(&self, program: &str) -> Result<bool, PartError> {
        let probe = probe_agent_on_host(self.run, self.host_id, program).await;
        Ok(probe.status == HostAgentStatus::Found)
    }
}

impl FirstDesignAgent for InstalledDesignAgent {
    fn choose<'a>(&'a self, host_id: Option<&'a str>) -> LocalBoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move {
            let run = self.hosting.as_ref().map(|hosting| &hosting.run_command);
            let host = run
                .zip(host_id)
                .map(|(run, host_id)| ProgramsOn { run, host_id });
            let host = host.as_ref().map(|host| host as &dyn HostPrograms);
            choose_first_design_agent(&*self.projects, &*self.settings, &*self.agents, host)
                .await?;
            Ok(())
        })
    }
}

impl fmt::Debug for InstalledDesignAgent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InstalledDesignAgent")
            .finish_non_exhaustive()
    }
}

/// `trackEvent` and `trackMilestone`
pub trait UsageCounts {
    fn event(&self, name: &str);

    fn milestone(&self, step: OnboardingMilestone);
}

/// The counts of the app.
pub struct AppUsageCounts {
    pub analytics: Arc<Analytics>,
    pub usage: Arc<UsageAnalytics>,
}

impl UsageCounts for AppUsageCounts {
    fn event(&self, name: &str) {
        self.analytics.track_event(name, None);
    }

    fn milestone(&self, step: OnboardingMilestone) {
        self.usage.track_milestone(step);
    }
}

impl fmt::Debug for AppUsageCounts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppUsageCounts")
            .finish_non_exhaustive()
    }
}

/// Writes how an agent that was started by hand reaches the app's tools.
pub struct ProjectMcpConfig {
    pub settings: Rc<dyn Settings>,
    pub tools: Rc<dyn ToolServer>,
    pub files: Arc<dyn Files>,
    pub reports: Rc<dyn Reports>,
    pub platform: Platform,
}

impl ProjectMcpConfig {
    /// `syncProjectMcpConfig`: writes `.kangentic/mcp-config.json`, or deletes it while the tools are off. What
    /// fails is reported.
    pub fn sync(&self, project_id: &str, project_path: &str) {
        let config = self.settings.effective(project_path);
        let folder = self.platform.join(&[project_path, ".kangentic"]);
        let file = self.platform.join(&[&folder, "mcp-config.json"]);
        let connection = config
            .mcp_server
            .enabled
            .then(|| self.tools.connection(project_id))
            .flatten();
        let Some(connection) = connection else {
            if let Err(error) = self.files.remove_file(&file)
                && let error = node_failure(&error, "unlink", &file)
                && node_code(&error) != Some("ENOENT")
            {
                let tags = [("area", "projects"), ("step", "mcp_config_remove")];
                self.reports.report(HANDLER_STEP, &error, &tags, &[]);
                tracing::error!("[syncProjectMcpConfig] Failed to delete mcp-config.json: {error}");
            }
            return;
        };
        let config = json!({
            "mcpServers": {
                "kangentic": {
                    "type": "http",
                    "url": connection.url,
                    "headers": { "X-Kangentic-Token": connection.token.0 },
                },
            },
        });
        let written = self
            .files
            .create_directories(&folder)
            .map_err(|error| node_failure(&error, "mkdir", &folder))
            .and_then(|()| {
                let written = self.files.write(&file, format!("{config:#}").as_bytes());
                written.map_err(|error| node_failure(&error, "open", &file))
            });
        if let Err(error) = written {
            let tags = [("area", "projects"), ("step", "mcp_config_write")];
            self.reports.report(HANDLER_STEP, &error, &tags, &[]);
            tracing::error!("[syncProjectMcpConfig] Failed to write mcp-config.json: {error}");
        }
    }
}

impl fmt::Debug for ProjectMcpConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectMcpConfig")
            .finish_non_exhaustive()
    }
}

/// The other projects, the one that was opened last first.
fn latest_first(
    projects: &dyn Projects,
    exclude_path: Option<&str>,
) -> Result<Vec<Project>, Failure> {
    let mut projects = projects.list()?;
    projects.sort_by(|left, right| compare_text(&right.last_opened, &left.last_opened));
    projects.retain(|project| Some(project.path.as_str()) != exclude_path);
    Ok(projects)
}

/// `getLastProjectOverrides`: the settings of the last project that has any of its own.
///
/// # Errors
/// When the projects cannot be read.
pub fn last_project_overrides(
    projects: &dyn Projects,
    overrides: &dyn ProjectOverrides,
    exclude_path: Option<&str>,
) -> Result<Values, Failure> {
    for project in latest_first(projects, exclude_path)? {
        let Some(own) = overrides.load(&project.path) else {
            continue;
        };
        let subset = pick_overridable_subset(&own);
        if !subset.is_empty() {
            return Ok(subset);
        }
    }
    Ok(overrides.defaults())
}

/// The model and the effort a project starts its agents with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentDefaults {
    pub default_model: Option<String>,
    pub default_effort: Option<String>,
}

/// `getLastProjectAgentDefaults`: those of the last project that has either.
///
/// # Errors
/// When the projects cannot be read.
pub fn last_project_agent_defaults(
    projects: &dyn Projects,
    exclude_path: Option<&str>,
) -> Result<AgentDefaults, Failure> {
    let is_set = |value: &Option<String>| value.as_ref().is_some_and(|value| !value.is_empty());
    let mut projects = latest_first(projects, exclude_path)?.into_iter();
    let found =
        projects.find(|project| is_set(&project.default_model) || is_set(&project.default_effort));
    Ok(found
        .map(|project| AgentDefaults {
            default_model: project.default_model,
            default_effort: project.default_effort,
        })
        .unwrap_or_default())
}

/// `resolveDefaultAgent`: the first agent that is installed. One that cannot be looked for is not.
pub async fn resolve_default_agent(settings: &dyn Settings, agents: &dyn Agents) -> String {
    let config = settings.global();
    for name in agents.names() {
        let Some(agent) = agents.get(&name) else {
            continue;
        };
        let cli_path = config.agent.cli_paths.get(&name).and_then(Option::as_deref);
        if agent.detect(cli_path).await.is_ok_and(|info| info.found) {
            return name;
        }
    }
    DEFAULT_AGENT.to_owned()
}

/// `findProjectAtPath`
#[must_use]
pub fn find_project_at_path<'a>(
    projects: &'a [Project],
    folder_path: &str,
    platform: Platform,
) -> Option<&'a Project> {
    projects
        .iter()
        .find(|candidate| is_same_path(&candidate.path, folder_path, platform))
}

/// What a new project needs of the app.
pub struct ProjectCreation {
    pub projects: Rc<dyn Projects>,
    pub new_projects: Rc<dyn NewProjects>,
    pub databases: Rc<dyn Databases>,
    pub settings: Rc<dyn Settings>,
    pub overrides: Rc<dyn ProjectOverrides>,
    pub agents: Rc<dyn Agents>,
    pub first_design_agent: Rc<dyn FirstDesignAgent>,
    /// `None` when this app cannot have projects on a host.
    pub remote: Option<Rc<dyn RemoteProjects>>,
    pub deletions: ProjectDeletions,
    pub counts: Rc<dyn UsageCounts>,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
}

impl ProjectCreation {
    /// Refuses a folder the app could not keep its files in.
    fn check_writable(&self, folder: &str) -> Result<(), RefusalError> {
        let own_folder = self.platform.join(&[folder, ".kangentic"]);
        let probe = format!(".write-probe.{}", std::process::id());
        let probe = self.platform.join(&[&own_folder, &probe]);
        let made = self
            .files
            .create_directories(&own_folder)
            .map_err(|error| node_failure(&error, "mkdir", &own_folder));
        let written = made.and_then(|()| {
            self.files
                .write(&probe, b"")
                .map_err(|error| node_failure(&error, "open", &probe))
        });
        written.map_err(|error| {
            let code = node_code(&error).unwrap_or("UNKNOWN");
            let why = format!("{PROJECT_FOLDER_NOT_WRITABLE_PREFIX}{code}: {folder}");
            RefusalError::with_cause(why, error)
        })?;
        if let Err(error) = self.files.remove_file(&probe) {
            tracing::warn!("[PROJECT_OPEN] Could not remove the write probe: {error}");
        }
        Ok(())
    }

    /// What follows on the row of a new project.
    fn finish(&self, project: &Project) -> Result<(), Failure> {
        drop(self.databases.get(&project.id)?);
        let settings =
            last_project_overrides(&*self.projects, &*self.overrides, Some(&project.path))?;
        self.overrides.save(&project.path, settings);
        self.counts.event("project_create");
        self.counts.milestone(OnboardingMilestone::FirstProject);
        Ok(())
    }

    /// `registerLocalProject`: makes a project of a folder on this computer.
    ///
    /// # Errors
    /// A refusal for a folder that is not there, cannot be written, or belongs to a hidden project. Otherwise
    /// why a database failed.
    pub async fn register_local(
        &self,
        project_path: &str,
        overrides: Option<&ProjectOpenByPathOverrides>,
    ) -> Result<Project, Failure> {
        let folder = self.platform.resolve(&[project_path]);
        self.deletions.settle(&folder).await;
        if find_project_at_path(&self.projects.list_hidden()?, &folder, self.platform).is_some() {
            let why = format!(
                "{folder} belongs to a project whose SSH host was removed. Add the host again to bring it back."
            );
            return Err(RefusalError::new(why).into());
        }
        if !self.files.exists(&folder) {
            return Err(RefusalError::new(format!("Project path does not exist: {folder}")).into());
        }
        self.check_writable(&folder)?;
        let name = overrides.and_then(|overrides| overrides.name.as_deref());
        let name = name.map(js::trim).filter(|name| !name.is_empty());
        let default_agent = match overrides.and_then(|overrides| overrides.default_agent.clone()) {
            Some(agent) => agent,
            None => resolve_default_agent(&*self.settings, &*self.agents).await,
        };
        self.first_design_agent.choose(None).await?;
        let defaults = last_project_agent_defaults(&*self.projects, Some(&folder))?;
        let project = self.new_projects.create(&ProjectCreateInput {
            name: name
                .unwrap_or_else(|| self.platform.basename(&folder))
                .to_owned(),
            path: folder,
            remote: None,
            github_url: None,
            default_agent: Some(default_agent),
            default_model: Some(defaults.default_model),
            default_effort: Some(defaults.default_effort),
        })?;
        self.finish(&project)?;
        Ok(project)
    }

    /// `createProjectFromInput`: makes the project a dialog asks for, on this computer or on a host.
    ///
    /// # Errors
    /// A refusal when this app has no hosts. Otherwise why the host's folder or a database failed.
    pub async fn create(&self, requested: &ProjectCreateInput) -> Result<Project, Failure> {
        let host = requested.remote.as_ref().and_then(Option::as_ref);
        let (input, remote) = if let Some(host) = host {
            let remote = self
                .remote
                .as_ref()
                .ok_or_else(|| RefusalError::new("Remote projects are not available."))?;
            let input = remote.prepare(requested).await?;
            self.first_design_agent.choose(Some(&host.host_id)).await?;
            (input, Some(remote))
        } else {
            self.deletions.settle(&requested.path).await;
            self.first_design_agent.choose(None).await?;
            (requested.clone(), None)
        };
        let folder = input.path.clone();
        let created =
            last_project_agent_defaults(&*self.projects, Some(&folder)).and_then(|defaults| {
                self.new_projects.create(&ProjectCreateInput {
                    default_model: input.default_model.clone().or(Some(defaults.default_model)),
                    default_effort: input
                        .default_effort
                        .clone()
                        .or(Some(defaults.default_effort)),
                    ..input
                })
            });
        let project = match created {
            Ok(project) => project,
            Err(error) => {
                if let Some(remote) = remote {
                    remote.remove_shell_folder(&folder).await;
                }
                return Err(error);
            }
        };
        self.finish(&project)?;
        Ok(project)
    }
}

impl fmt::Debug for ProjectCreation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectCreation")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use kangentic_remote_hosts::error::HostError;
    use kangentic_remote_link::protocol::messages::HostCommandResult;

    use super::*;

    /// Whether the first project on a host gets an agent as its Design agent.
    // runs-here: the host is a made-up answer, and no CLI starts.
    #[tokio::test]
    async fn only_an_agent_that_the_host_shows_is_installed_there() {
        let ended = |code| {
            Ok(HostCommandResult {
                code: Some(code),
                stdout: "1.2.3".to_owned(),
                stderr: String::new(),
                timed_out: false,
                error: None,
            })
        };
        let away = Err(HostError::new("The host cannot be reached"));
        for (answer, is_there) in [(ended(0), true), (ended(127), false), (away, false)] {
            let run: HostCommandRunner = Arc::new(move |host_id, request| {
                assert_eq!((host_id, request.file.as_str()), ("box", "agent"));
                let answer = answer.clone();
                Box::pin(async move { answer })
            });
            let host = ProgramsOn {
                run: &run,
                host_id: "box",
            };
            assert_eq!(host.has("agent").await.ok(), Some(is_there));
        }
    }
}
