//! `project-resolver.ts`: the projects one request can work on, by name or id.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_agent_launch::running_work::ProjectInQuestion;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_git_worktrees::state::worktree_list::WorktreeBaseRefInput;
use kangentic_project_boards::{
    BoardElsewhere, NamedBoard, boards_elsewhere_hint, find_boards_named, is_name_shared,
};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{AppConfig, Project, ProjectGroup, Task, ValueLocation};
use rusqlite::Connection;
use serde::Serialize;

use crate::error::ToolError;
use crate::js::filled;
use crate::reports::ToolReports;
use crate::request::context::CommandContext;
use crate::request::register_project::{
    RegisterProjectInput, RegisterProjectOutcome, Registrations,
};

/// What the tools need of the app beside one project's commands.
pub trait ToolApp: Send + Sync {
    /// Every project the user sees, in their order.
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn projects(&self) -> Result<Vec<Project>, ToolError>;

    /// The groups of the left panel, in their order.
    ///
    /// # Errors
    /// When they cannot be read.
    fn groups(&self) -> Result<Vec<ProjectGroup>, ToolError>;

    /// The boards of a project that an agent has to tell apart. None in a project with one that nobody named. A project
    /// that is not open is read without opening it.
    ///
    /// # Errors
    /// When its database cannot be read.
    fn named_boards(&self, project_id: &str) -> Result<Vec<NamedBoard>, ToolError>;

    /// The app's settings.
    ///
    /// # Errors
    /// When they cannot be read.
    fn config(&self) -> Result<AppConfig, ToolError>;

    /// `buildCommandContextForProject`, or `None` when the project is gone.
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn command_context(
        &self,
        project_id: &str,
    ) -> Result<Option<Arc<dyn CommandContext>>, ToolError>;

    /// Runs `work` on the database of a project.
    ///
    /// # Errors
    /// When the database does not open.
    fn with_project_database(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ToolError>;

    /// `resolveProjectDefaultBaseBranch`
    ///
    /// # Errors
    /// When the project's settings cannot be read.
    fn default_base_branch(&self, project_path: &str) -> Result<String, ToolError>;

    /// `retrievalService.getEmbedder`, or `None` when a search goes by words alone.
    fn embedder(&self) -> Option<Arc<dyn Embedder>>;
}

/// The project a call works on.
#[derive(Clone)]
pub struct ResolvedProject {
    pub context: Arc<dyn CommandContext>,
    pub project_id: String,
    pub project_name: String,
    /// Whether it is the project of the caller's own address.
    pub is_default: bool,
    /// The caller's task, when the call names no project. Such a call means the board that task is on.
    pub own_board_task_id: Option<String>,
    pub(crate) reports: Arc<ToolReports>,
}

/// Why a call has no project.
#[derive(Debug)]
pub enum Unresolved {
    /// The selector fits none, or several. The agent reads why.
    Refused(String),
    Failed(ToolError),
}

impl From<ToolError> for Unresolved {
    fn from(error: ToolError) -> Self {
        Self::Failed(error)
    }
}

/// A project as `kangentic_list_projects` lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    /// Where the project's agents find it.
    pub path: String,
    pub location: ValueLocation,
    /// The folder on this computer, for a project on a host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell_folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    pub last_opened: String,
    pub is_active: bool,
}

/// A project with its place in the left panel, as `kangentic_list_projects` lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlacedProject {
    #[serde(flatten)]
    pub project: ProjectSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The names of its boards, when it has several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boards: Option<Vec<String>>,
}

/// A group of the left panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroupPlace {
    pub id: String,
    pub name: String,
}

/// The settings that say whether an agent, a model or an effort is a good choice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentValidationConfig {
    pub cli_path_overrides: IndexMap<String, Option<String>>,
    pub discovered_models_by_agent: IndexMap<String, Vec<String>>,
}

/// The projects of one request. What it has read of them stays the same until the request ends.
pub struct RequestResolver {
    app: Arc<dyn ToolApp>,
    reports: Arc<ToolReports>,
    default_context: Arc<dyn CommandContext>,
    default_project_id: String,
    default_project_name: String,
    caller_task_id: Mutex<Option<String>>,
    projects: Mutex<Option<Arc<Vec<Project>>>>,
    tasks_by_project: Mutex<HashMap<String, Arc<Vec<Task>>>>,
}

fn is_uuid_shape(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn named(projects: &[&Project]) -> String {
    let names: Vec<_> = projects
        .iter()
        .map(|project| format!("\"{}\" (id: {})", project.name, project.id))
        .collect();
    names.join(", ")
}

impl RequestResolver {
    #[must_use]
    pub fn new(
        app: Arc<dyn ToolApp>,
        reports: Arc<ToolReports>,
        default_context: Arc<dyn CommandContext>,
        default_project_id: &str,
        default_project_name: &str,
    ) -> Self {
        Self {
            app,
            reports,
            default_context,
            default_project_id: default_project_id.to_owned(),
            default_project_name: default_project_name.to_owned(),
            caller_task_id: Mutex::new(None),
            projects: Mutex::new(None),
            tasks_by_project: Mutex::new(HashMap::new()),
        }
    }

    /// The task whose agent makes this request, which is known only after the resolver is made. A Command Terminal has
    /// none.
    pub fn set_caller_task(&self, task_id: Option<&str>) {
        *self.caller_task() = task_id.map(str::to_owned);
    }

    fn caller_task(&self) -> MutexGuard<'_, Option<String>> {
        let guard = self.caller_task_id.lock();
        guard.unwrap_or_else(PoisonError::into_inner)
    }

    /// The project a call names, or the caller's own when it names none.
    ///
    /// # Errors
    /// When the name fits no project or several, or the projects cannot be read.
    pub fn resolve_project(&self, selector: Option<&str>) -> Result<ResolvedProject, Unresolved> {
        let selector = trim(selector.unwrap_or_default());
        if selector.is_empty() {
            return Ok(ResolvedProject {
                own_board_task_id: self.caller_task().clone(),
                ..self.default_project()
            });
        }
        let projects = self.load_projects()?;
        let lower = selector.to_lowercase();
        if is_uuid_shape(selector) {
            let by_id = projects
                .iter()
                .find(|project| project.id.to_lowercase() == lower);
            if let Some(project) = by_id {
                return self.resolved(project, selector);
            }
        }
        let matching: Vec<_> = projects
            .iter()
            .filter(|project| project.name.to_lowercase() == lower)
            .collect();
        match matching.as_slice() {
            [project] => self.resolved(project, selector),
            [] => {
                if let Some(instead) = self.not_a_project(selector, &projects)? {
                    return Err(Unresolved::Refused(instead));
                }
                let available = named(&projects.iter().collect::<Vec<_>>());
                let available = if available.is_empty() {
                    "(none)"
                } else {
                    &available
                };
                Err(Unresolved::Refused(format!(
                    "No project matching \"{selector}\". Available projects: {available}."
                )))
            }
            several => Err(Unresolved::Refused(format!(
                "Multiple projects match \"{selector}\": {}. Re-run with project set to the target project id.",
                named(several)
            ))),
        }
    }

    /// [`resolve_project`](Self::resolve_project) for a tool that answers with the refusal as an error.
    pub(crate) fn require_project(
        &self,
        selector: Option<&str>,
    ) -> Result<ResolvedProject, ToolError> {
        self.resolve_project(selector)
            .map_err(|unresolved| match unresolved {
                Unresolved::Refused(why) => ToolError::refused(why),
                Unresolved::Failed(error) => error,
            })
    }

    /// What to pass instead, for a selector that names a group or a board.
    fn not_a_project(
        &self,
        selector: &str,
        projects: &[Project],
    ) -> Result<Option<String>, ToolError> {
        let lower = selector.to_lowercase();
        let boards = find_boards_named(projects, selector, None, |project| self.boards_of(project));
        let group = self
            .app
            .groups()?
            .into_iter()
            .find(|group| group.id == selector || trim(&group.name).to_lowercase() == lower);
        let hint = |boards: &[BoardElsewhere]| boards_elsewhere_hint(boards);
        let Some(group) = group else {
            return Ok((!boards.is_empty()).then(|| {
                format!(
                    "\"{selector}\" is a board, not a project. {}",
                    hint(&boards)
                )
            }));
        };
        let members: Vec<_> = projects
            .iter()
            .filter(|project| project.group_id.as_deref() == Some(&*group.id))
            .map(|project| format!("\"{}\"", project.name))
            .collect();
        let as_group = if members.is_empty() {
            format!(
                "\"{}\" is a group with no projects in it. Pass the name of a project.",
                group.name
            )
        } else {
            format!(
                "\"{}\" is a group, not a project. Pass one of its projects: {}.",
                group.name,
                members.join(", ")
            )
        };
        Ok(Some(if boards.is_empty() {
            as_group
        } else {
            format!("{as_group} It is a board's name too. {}", hint(&boards))
        }))
    }

    /// The boards an agent has to tell apart. A project that cannot be read has none.
    fn boards_of(&self, project: &Project) -> Vec<NamedBoard> {
        self.app.named_boards(&project.id).unwrap_or_else(|error| {
            self.reports.command_degraded("list_boards", error.caught());
            Vec::new()
        })
    }

    /// The groups in the order of the left panel, and each project with its group and its boards. It reads the database
    /// of every project.
    ///
    /// # Errors
    /// When the projects or the groups cannot be read.
    pub fn list_places(&self) -> Result<(Vec<GroupPlace>, Vec<PlacedProject>), ToolError> {
        let projects = self.load_projects()?;
        let groups: Vec<_> = self
            .app
            .groups()?
            .into_iter()
            .map(|ProjectGroup { id, name, .. }| GroupPlace { id, name })
            .collect();
        let placed = self.list_projects()?.into_iter().zip(projects.iter());
        let placed = placed.map(|(summary, project)| {
            let of = groups
                .iter()
                .find(|group| project.group_id.as_deref() == Some(&*group.id));
            let boards = self.boards_of(project);
            PlacedProject {
                project: summary,
                group: of.map(|group| group.name.clone()),
                boards: (boards.len() > 1)
                    .then(|| boards.into_iter().map(|board| board.name).collect()),
            }
        });
        let placed = placed.collect();
        Ok((groups, placed))
    }

    fn resolved(&self, project: &Project, selector: &str) -> Result<ResolvedProject, Unresolved> {
        if project.id == self.default_project_id {
            return Ok(self.default_project());
        }
        let Some(context) = self.app.command_context(&project.id)? else {
            return Err(Unresolved::Refused(format!(
                "Project \"{selector}\" (id {}) disappeared between lookup and context build. Retry after confirming the project still exists.",
                project.id
            )));
        };
        Ok(ResolvedProject {
            context,
            project_id: project.id.clone(),
            project_name: project.name.clone(),
            is_default: false,
            own_board_task_id: None,
            reports: Arc::clone(&self.reports),
        })
    }

    /// `defaultContextResolved`: the project of the caller's own address.
    #[must_use]
    pub fn default_project(&self) -> ResolvedProject {
        ResolvedProject {
            context: Arc::clone(&self.default_context),
            project_id: self.default_project_id.clone(),
            project_name: self.default_project_name.clone(),
            is_default: true,
            own_board_task_id: None,
            reports: Arc::clone(&self.reports),
        }
    }

    /// # Errors
    /// When the projects cannot be read.
    pub fn list_projects(&self) -> Result<Vec<ProjectSummary>, ToolError> {
        let summary = |project: &Project| {
            let remote = project.remote.as_ref().and_then(Option::as_ref);
            let paths = AgentPaths::for_project(&project.path, remote, Platform::current());
            ProjectSummary {
                id: project.id.clone(),
                name: project.name.clone(),
                location: paths.location(),
                path: paths.project_folder,
                shell_folder: paths.host_id.is_some().then_some(paths.shell_folder),
                host_id: paths.host_id,
                last_opened: project.last_opened.clone(),
                is_active: project.id == self.default_project_id,
            }
        };
        Ok(self.load_projects()?.iter().map(summary).collect())
    }

    /// `listProjectsRaw`
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn load_projects(&self) -> Result<Arc<Vec<Project>>, ToolError> {
        let mut projects = self.projects.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(projects) = &*projects {
            return Ok(Arc::clone(projects));
        }
        let loaded = Arc::new(self.app.projects()?);
        *projects = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    /// A project for a question that must not be read as one about another project of its name.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn in_question(&self, resolved: &ResolvedProject) -> Result<ProjectInQuestion, ToolError> {
        let projects = self.load_projects()?;
        let own = projects
            .iter()
            .find(|project| project.id == resolved.project_id);
        let shares_its_name = own.filter(|project| is_name_shared(project, &projects));
        let folder = shares_its_name.map(|project| {
            let remote = project.remote.as_ref().and_then(Option::as_ref);
            AgentPaths::for_project(&project.path, remote, Platform::current()).project_folder
        });
        Ok(ProjectInQuestion {
            name: resolved.project_name.clone(),
            folder_if_name_shared: folder,
        })
    }

    /// Adds a project, and lets go of the list this request holds, so that it finds the new one.
    ///
    /// # Errors
    /// When the folder cannot become a project. The agent reads why.
    pub async fn register_project(
        &self,
        registrations: &Registrations,
        input: RegisterProjectInput,
    ) -> Result<RegisterProjectOutcome, ToolError> {
        let registering = registrations.register(&self.default_project_id, input, &self.reports);
        self.change_places(registering).await
    }

    /// Does something to the projects, their groups or their boards, and lets go of the list this request holds.
    pub(crate) async fn change_places<Answer>(
        &self,
        change: impl Future<Output = Answer>,
    ) -> Answer {
        let answer = change.await;
        *self.projects.lock().unwrap_or_else(PoisonError::into_inner) = None;
        answer
    }

    pub(crate) fn reports(&self) -> &ToolReports {
        &self.reports
    }

    /// Whether the app keeps an index to search. A setting that cannot be read counts as on.
    #[must_use]
    pub fn is_memory_indexing_enabled(&self) -> bool {
        self.app.config().map_or(true, |config| {
            config
                .knowledge_graph
                .is_none_or(|graph| graph.indexing_enabled != Some(false))
        })
    }

    /// What turns a question into vectors, or `None` when a search goes by words alone.
    #[must_use]
    pub fn memory_embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.app.embedder()
    }

    /// The task with this number or id in a project of this request.
    ///
    /// # Errors
    /// When the board cannot be read.
    pub(crate) fn task_of_project(
        &self,
        project_id: &str,
        reference: &str,
    ) -> Result<Option<Task>, ToolError> {
        if project_id == self.default_project_id {
            return self.default_context.task(reference);
        }
        match self.app.command_context(project_id)? {
            Some(context) => context.task(reference),
            None => Ok(None),
        }
    }

    /// # Errors
    /// When the projects cannot be read.
    pub fn project_default_agent(&self, project_id: &str) -> Result<Option<String>, ToolError> {
        let projects = self.load_projects()?;
        let project = projects.iter().find(|project| project.id == project_id);
        Ok(project.map(|project| project.default_agent.clone()))
    }

    #[must_use]
    pub fn agent_validation_config(&self) -> AgentValidationConfig {
        self.app.config().map_or_else(
            |_| AgentValidationConfig::default(),
            |config| AgentValidationConfig {
                cli_path_overrides: config.agent.cli_paths,
                discovered_models_by_agent: config.discovered_models_by_agent,
            },
        )
    }

    /// The branch a worktree started from: its task's, else the project's.
    #[must_use]
    pub fn worktree_base_ref(&self, input: &WorktreeBaseRefInput) -> Option<String> {
        self.read_worktree_base_ref(input).ok().flatten()
    }

    fn read_worktree_base_ref(
        &self,
        input: &WorktreeBaseRefInput,
    ) -> Result<Option<String>, ToolError> {
        if !input.is_main_checkout {
            let base = self.task_of_worktree(input)?.and_then(|task| {
                filled(task.base_branch).or_else(|| filled(task.resolved_base_branch))
            });
            if base.is_some() {
                return Ok(base);
            }
        }
        self.app.default_base_branch(&input.project_path).map(Some)
    }

    fn task_of_worktree(&self, input: &WorktreeBaseRefInput) -> Result<Option<Task>, ToolError> {
        let cached = self
            .tasks_by_project
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&input.project_id)
            .cloned();
        let mut answer = Ok(None);
        self.app
            .with_project_database(&input.project_id, &mut |connection| {
                answer = (|| {
                    let repository = TaskRepository::new(connection, &SystemStamps);
                    let tasks = match &cached {
                        Some(tasks) => Arc::clone(tasks),
                        None => {
                            let tasks = Arc::new(repository.list(None)?);
                            self.tasks_by_project
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .insert(input.project_id.clone(), Arc::clone(&tasks));
                            tasks
                        }
                    };
                    let by_path = tasks.iter().find(|task| {
                        task.worktree_path.as_deref().is_some_and(|path| {
                            is_same_path(path, &input.worktree_path, Platform::current())
                        })
                    });
                    if let Some(task) = by_path {
                        return Ok(Some(task.clone()));
                    }
                    match input.branch.as_deref().filter(|branch| !branch.is_empty()) {
                        Some(branch) => Ok(repository.get_by_branch_name(branch)?),
                        None => Ok(None),
                    }
                })();
            })?;
        answer
    }
}
