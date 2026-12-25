//! The settings of the app and of its projects, and what follows when they change.

use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::IndexMap;
use kangentic_accounts::config_changed::AccountsConfigChanges;
use kangentic_agent_core::agent_list::AgentList;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::plan_approval::{PlanApprovalHost, PlanApprovalWriter};
use kangentic_app_config::config::{
    BoardConfigManager, ConfigManager, RuntimeSettings, Values, app_config, apply_runtime_config,
};
use kangentic_app_services::project_create::ProjectMcpConfig;
use kangentic_git_worktrees::git_fetch_scheduler::GitFetchScheduler;
use kangentic_pull_requests::refresh_scheduler::PrRefreshScheduler;
use kangentic_search_index::retrieval_service::RetrievalService;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_content::keybindings::registry::combo_to_accelerator;
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_domain::mobile_bridge::resolve_relay_url;
use kangentic_shared_types::{ConfigSetResult, KeybindingsProbeGlobalResultValue as KeyState, Project, ipc};
use serde_json::{Value, json};

use super::{Broadcasts, filled};
use crate::app::{Failure, ProjectRepos};

/// `configManager`. The settings are the JSON they are saved as, so that one this version does not know stays.
pub trait SettingsStore {
    /// `load`: the settings of the app.
    fn load(&self) -> Arc<Values>;

    /// `getEffectiveConfig`: those that hold in a project, or the app's own without one.
    fn effective(&self, project_path: Option<&str>) -> Arc<Values>;

    /// `save`: false when they did not reach the disk.
    fn save(&self, changes: &Values) -> bool;

    /// `loadProjectOverrides`
    fn project_overrides(&self, project_path: &str) -> Option<Values>;

    /// `saveProjectOverrides`
    fn save_project_overrides(&self, project_path: &str, overrides: Values);

    /// `projectOverridesWritten`: waits until they are on the disk, and says whether they are.
    fn project_overrides_written(&self, project_path: &str) -> LocalBoxFuture<'static, bool>;
}

impl SettingsStore for ConfigManager {
    fn load(&self) -> Arc<Values> {
        Self::load(self)
    }

    fn effective(&self, project_path: Option<&str>) -> Arc<Values> {
        self.effective_config(project_path.map(Path::new))
    }

    fn save(&self, changes: &Values) -> bool {
        Self::save(self, changes)
    }

    fn project_overrides(&self, project_path: &str) -> Option<Values> {
        self.load_project_overrides(Path::new(project_path))
    }

    fn save_project_overrides(&self, project_path: &str, overrides: Values) {
        // Whether it reached the disk is asked of `project_overrides_written`.
        Self::save_project_overrides(self, Path::new(project_path), overrides);
    }

    fn project_overrides_written(&self, project_path: &str) -> LocalBoxFuture<'static, bool> {
        let (settings, project_path) = (self.clone(), project_path.to_owned());
        Box::pin(async move { Self::project_overrides_written(&settings, Path::new(&project_path)).await })
    }
}

/// `boardConfigManager`: what a project's own files say.
pub trait BoardSettings {
    /// `getDefaultBaseBranch`, of the open project.
    fn default_base_branch(&self) -> Option<String>;

    /// `getDefaultBaseBranchForPath`
    fn default_base_branch_of(&self, project_path: &str) -> Option<String>;

    /// `getStopScriptForPath`
    fn stop_script_of(&self, project_path: &str) -> Option<String>;
}

impl BoardSettings for BoardConfigManager {
    fn default_base_branch(&self) -> Option<String> {
        Self::default_base_branch(self)
    }

    fn default_base_branch_of(&self, project_path: &str) -> Option<String> {
        self.default_base_branch_for_path(Path::new(project_path))
    }

    fn stop_script_of(&self, project_path: &str) -> Option<String> {
        self.stop_script_for_path(Path::new(project_path))
    }
}

/// What `mobileBridgeService.reconcile` brings the link to paired phones to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedMobileBridge {
    pub enabled: bool,
    pub relay_url: String,
}

/// `mobileBridgeService`
pub trait MobileBridge {
    /// `reconcile`
    fn reconcile(&self, wanted: WantedMobileBridge);
}

/// `context.appBadge`
pub trait AppBadge {
    /// `refresh`
    fn refresh(&self);
}

/// The parts of the app that take up a setting once it is saved.
pub trait SettingsFollowers {
    /// `applyRuntimeConfig`
    fn apply_runtime(&self, project_path: Option<&str>);

    /// `refreshPlanApprovals`
    fn refresh_plan_approvals(&self);

    /// `invalidateAgentListCache`
    fn forget_agent_list(&self);

    /// `noteAccountsConfigChanged`
    fn accounts_changed(&self);

    /// `invalidateDetectionCache` of every agent.
    fn forget_found_agents(&self);

    /// `syncProjectMcpConfig`
    fn sync_tools_file(&self, project_id: &str, project_path: &str);

    /// `retrievalService.reconcileEmbedWorker`
    fn reconcile_embed_worker(&self);

    /// `prRefreshScheduler.startForProject`
    fn start_pull_requests(&self, project: &Project);

    /// `gitFetchScheduler.startForProject`
    fn start_fetches(&self, project: &Project);

    /// `retrievalService.startForProject`
    fn start_index(&self, project: &Project);
}

/// The running app's own.
pub struct AppSettingsFollowers<Host> {
    pub settings: ConfigManager,
    pub runtime: Rc<dyn RuntimeSettings>,
    pub plan_approvals: Arc<PlanApprovalWriter<Host>>,
    pub agent_list: AgentList,
    pub accounts: Arc<AccountsConfigChanges>,
    pub agents: Arc<AgentRegistry>,
    pub tools_file: Rc<ProjectMcpConfig>,
    pub retrieval: Rc<RetrievalService>,
    pub pull_requests: PrRefreshScheduler,
    pub fetches: GitFetchScheduler,
}

impl<Host: PlanApprovalHost> SettingsFollowers for AppSettingsFollowers<Host> {
    fn apply_runtime(&self, project_path: Option<&str>) {
        apply_runtime_config(&*self.runtime, &self.settings, project_path.map(Path::new));
    }

    fn refresh_plan_approvals(&self) {
        self.plan_approvals.schedule_refresh(None);
    }

    fn forget_agent_list(&self) {
        self.agent_list.invalidate();
    }

    fn accounts_changed(&self) {
        self.accounts.note_accounts_config_changed();
    }

    fn forget_found_agents(&self) {
        for agent in self.agents.adapters() {
            agent.invalidate_detection_cache();
        }
    }

    fn sync_tools_file(&self, project_id: &str, project_path: &str) {
        self.tools_file.sync(project_id, project_path);
    }

    fn reconcile_embed_worker(&self) {
        self.retrieval.reconcile_embed_worker();
    }

    fn start_pull_requests(&self, project: &Project) {
        self.pull_requests.start_for_project(project);
    }

    fn start_fetches(&self, project: &Project) {
        self.fetches.start_for_project(project);
    }

    fn start_index(&self, project: &Project) {
        self.retrieval.start_for_project(project);
    }
}

impl<Host> fmt::Debug for AppSettingsFollowers<Host> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppSettingsFollowers")
            .finish_non_exhaustive()
    }
}

/// `globalShortcut`: keys that reach the app while another one has the focus.
pub trait GlobalShortcuts {
    /// `isRegistered`
    fn is_registered(&self, accelerator: &str) -> bool;

    /// `register`: false when another app has the keys.
    ///
    /// # Errors
    /// When the system cannot read the keys.
    fn register(&self, accelerator: &str) -> Result<bool, Failure>;

    /// `unregister`
    fn unregister(&self, accelerator: &str);
}

/// The messages about settings.
#[derive(Clone)]
pub struct SettingsMessages {
    pub repos: ProjectRepos,
    pub settings: Rc<dyn SettingsStore>,
    pub boards: Rc<dyn BoardSettings>,
    pub followers: Rc<dyn SettingsFollowers>,
    pub bridge: Rc<dyn MobileBridge>,
    pub badge: Rc<dyn AppBadge>,
    pub windows: Rc<dyn Broadcasts>,
    pub shortcuts: Rc<dyn GlobalShortcuts>,
    /// `__KANGENTIC_DEV__`: whether the relay on this computer may be chosen.
    pub is_dev_build: bool,
}

/// Whether the settings that were sent change a section. A section is an object, and `null` changes nothing.
fn changes(settings: &Values, section: &str) -> bool {
    settings.get(section).is_some_and(|section| !section.is_null())
}

impl SettingsMessages {
    fn open_path(&self) -> Option<String> {
        filled(self.repos.open.path())
    }

    /// `IPC.CONFIG_GET`: the settings of a project, with what its own files say, and of the open one without an id.
    ///
    /// # Errors
    /// A refusal for a project that is not there, and when the projects cannot be read. When `git` is `null` and
    /// the project's files have only a stop script, the original has no branch to keep and fails, and so does this.
    pub fn get(&self, project_id: Option<&str>) -> Result<Arc<Values>, Failure> {
        let other = project_id.filter(|id| !id.is_empty() && self.repos.open.id().as_deref() != Some(id));
        let (project_path, board_branch) = if let Some(id) = other {
            let project = self.repos.projects.get(id)?;
            let project = project.ok_or_else(|| RefusalError::new("Unknown project"))?;
            let branch = self.boards.default_base_branch_of(&project.path);
            (Some(project.path), branch)
        } else {
            (self.open_path(), self.boards.default_base_branch())
        };
        let config = self.settings.effective(project_path.as_deref());
        let board_branch = filled(board_branch);
        let stop_script = filled(project_path).and_then(|path| self.boards.stop_script_of(&path));
        if board_branch.is_none() && stop_script.as_deref().is_none_or(str::is_empty) {
            return Ok(config);
        }
        let mut config = Arc::unwrap_or_clone(config);
        let git = config.entry("git").or_insert_with(|| json!({}));
        if git.is_null() {
            if board_branch.is_none() {
                return Err("Cannot read properties of null (reading 'defaultBaseBranch')".into());
            }
            *git = json!({});
        }
        if let Value::Object(git) = git {
            if let Some(branch) = board_branch {
                git.insert("defaultBaseBranch".to_owned(), json!(branch));
            }
            git.insert("stopScript".to_owned(), json!(stop_script));
        }
        Ok(Arc::new(config))
    }

    /// `IPC.CONFIG_GET_GLOBAL`
    #[must_use]
    pub fn get_global(&self) -> Arc<Values> {
        self.settings.load()
    }

    /// `IPC.CONFIG_SET`: changes the app's settings, and has everything that keeps one take it up.
    #[must_use]
    pub fn set(&self, config: &Values) -> ConfigSetResult {
        let persisted = self.settings.save(config);
        self.followers.apply_runtime(self.open_path().as_deref());
        if changes(config, "agent") {
            self.followers.refresh_plan_approvals();
            self.followers.forget_agent_list();
            if !config["agent"]["accounts"].is_null() {
                self.followers.accounts_changed();
            }
        }
        if changes(config, "mcpServer")
            && let (Some(project_id), Some(project_path)) = (filled(self.repos.open.id()), self.open_path())
        {
            self.followers.sync_tools_file(&project_id, &project_path);
        }
        if changes(config, "mobileBridge") {
            let effective = app_config(&self.settings.effective(self.open_path().as_deref()));
            let bridge = effective.mobile_bridge.as_ref();
            self.bridge.reconcile(WantedMobileBridge {
                enabled: bridge.and_then(|bridge| bridge.enabled).unwrap_or(false),
                relay_url: resolve_relay_url(bridge, self.is_dev_build),
            });
        }
        if changes(config, "notifications") {
            self.badge.refresh();
        }
        self.windows.broadcast(ipc::CONFIG_CHANGED);
        // The original loads these two parts first, so they come last.
        if changes(config, "agent") {
            self.followers.forget_found_agents();
        }
        if changes(config, "knowledgeGraph") {
            self.followers.reconcile_embed_worker();
        }
        ConfigSetResult { persisted }
    }

    /// `IPC.CONFIG_SET_SYNC`, which a page that closes waits for. True when the settings reached the disk.
    #[must_use]
    pub fn set_now(&self, config: &Values) -> bool {
        self.settings.save(config)
    }

    /// `IPC.CONFIG_GET_PROJECT`: the open project's own settings.
    #[must_use]
    pub fn get_project(&self) -> Option<Values> {
        self.settings.project_overrides(&self.open_path()?)
    }

    /// `IPC.CONFIG_SET_PROJECT`
    ///
    /// # Errors
    /// A refusal when no project is open.
    pub async fn set_project(&self, overrides: Values) -> Result<ConfigSetResult, Failure> {
        let path = self.open_path();
        let path = path.ok_or_else(|| RefusalError::new("No project open"))?;
        let changes_agents = changes(&overrides, "agent");
        self.settings.save_project_overrides(&path, overrides);
        self.followers.apply_runtime(Some(&path));
        if changes_agents {
            self.followers.refresh_plan_approvals();
        }
        self.windows.broadcast(ipc::CONFIG_CHANGED);
        let persisted = self.settings.project_overrides_written(&path).await;
        Ok(ConfigSetResult { persisted })
    }

    fn project_at(&self, project_path: &str) -> Result<Project, Failure> {
        let mut projects = self.repos.projects.list()?.into_iter();
        let project = projects.find(|project| project.path == project_path);
        Ok(project.ok_or_else(|| RefusalError::new("Unknown project path"))?)
    }

    /// `IPC.CONFIG_GET_PROJECT_BY_PATH`
    ///
    /// # Errors
    /// A refusal for a folder that is no project's, and when the projects cannot be read.
    pub fn get_project_by_path(&self, project_path: &str) -> Result<Option<Values>, Failure> {
        self.project_at(project_path)?;
        Ok(self.settings.project_overrides(project_path))
    }

    /// `IPC.CONFIG_SET_PROJECT_BY_PATH`
    ///
    /// # Errors
    /// A refusal for a folder that is no project's, and when the projects cannot be read.
    pub async fn set_project_by_path(
        &self,
        project_path: &str,
        overrides: Values,
    ) -> Result<ConfigSetResult, Failure> {
        let project = self.project_at(project_path)?;
        let changes_agents = changes(&overrides, "agent");
        self.settings.save_project_overrides(project_path, overrides);
        if changes_agents {
            self.followers.refresh_plan_approvals();
        }
        let is_open = self.repos.open.path().as_deref() == Some(project_path);
        if is_open {
            self.followers.apply_runtime(Some(project_path));
            self.windows.broadcast(ipc::CONFIG_CHANGED);
            self.followers.start_fetches(&project);
        }
        let written = self.settings.project_overrides_written(project_path);
        if is_open {
            self.followers.start_pull_requests(&project);
            self.followers.start_index(&project);
        }
        let persisted = written.await;
        Ok(ConfigSetResult { persisted })
    }

    /// `IPC.CONFIG_SYNC_DEFAULT_TO_PROJECTS`: gives every project these settings, and says how many reached the disk.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn sync_default_to_projects(&self, defaults: &Values) -> Result<usize, Failure> {
        let projects = self.repos.projects.list()?;
        for project in &projects {
            let existing = self.settings.project_overrides(&project.path);
            let merged = deep_merge_config(existing.unwrap_or_default(), defaults);
            self.settings.save_project_overrides(&project.path, merged);
        }
        if let Some(path) = self.open_path() {
            self.followers.apply_runtime(Some(&path));
        }
        let written = projects.iter();
        let written = written.map(|project| self.settings.project_overrides_written(&project.path));
        let written = join_all(written).await;
        Ok(written.into_iter().filter(|written| *written).count())
    }

    fn probe(&self, combo: &str) -> Result<KeyState, Failure> {
        let Some(accelerator) = combo_to_accelerator(combo).filter(|keys| !keys.is_empty()) else {
            return Ok(KeyState::Unsupported);
        };
        if self.shortcuts.is_registered(&accelerator) {
            return Ok(KeyState::Available);
        }
        if !self.shortcuts.register(&accelerator)? {
            return Ok(KeyState::Taken);
        }
        self.shortcuts.unregister(&accelerator);
        Ok(KeyState::Available)
    }

    /// `IPC.KEYBINDINGS_PROBE_GLOBAL`: tries each of the keys, to learn whether another app has them.
    #[must_use]
    pub fn probe_global_keys(&self, combos: Vec<String>) -> IndexMap<String, KeyState> {
        let states = combos.into_iter().map(|combo| {
            let state = self.probe(&combo).unwrap_or(KeyState::Unsupported);
            (combo, state)
        });
        states.collect()
    }
}

impl fmt::Debug for SettingsMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SettingsMessages").finish_non_exhaustive()
    }
}
