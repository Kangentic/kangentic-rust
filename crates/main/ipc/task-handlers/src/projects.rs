//! `projects.ts`: the projects in the sidebar, and how one is opened, brought back and deleted.

mod delete;
mod delete_for_agents;
pub mod directory_move;
mod open;
mod outside;
mod parts_in_app;
mod passes_in_app;
pub mod project_paused_tasks;
pub mod project_relocate;
mod recover;
mod recover_in_app;

// The tests share stand-ins with this crate, which look for it here.
#[cfg(test)]
pub(crate) use kangentic_ipc_task_lifecycle::projects::project_repos;

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_automations::held_messages::HeldMessages;
use kangentic_automations::turn_end::turn_app::InjectionVerifiers;
use kangentic_config::config::Translate;
use kangentic_config::databases::{SoftDatabase, SoftlyOptions};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::process::git_checks::EnsureGitRepoResult;
use kangentic_ipc_task_lifecycle::projects::hide_project::{ProjectWork, PullRequestRefresh};
use kangentic_ipc_task_lifecycle::projects::pending_conversation_expired::PendingConversationExpired;
use kangentic_ipc_task_lifecycle::projects::project_create::{
    ProjectCreation, ProjectMcpConfig, find_project_at_path,
};
use kangentic_ipc_task_lifecycle::projects::project_entry_search::ProjectEntrySearch;
use kangentic_ipc_task_lifecycle::projects::project_folder_removal::{
    ProjectDeletions, ProjectFolderRemover, SentReports,
};
use kangentic_ipc_task_lifecycle::tasks::task_windows::TaskWindows;
use kangentic_shared_types::{
    Project, ProjectCreateInput, ProjectEnsureGitResult, ProjectGroup, ProjectPathProbe,
    ProjectRelocateOptions, ProjectRelocateResult, ProjectSearchEntriesInput,
    ProjectSearchEntriesResult,
};

use crate::app::{AppState, Background, Failure, ProjectRepos, Reports, TaskWriteAnnouncer};
use crate::projects::project_relocate::ProjectRelocation;
use crate::sessions::launches::OwedToAgents;

pub use delete::FolderRemoval;
pub use delete_for_agents::AppProjectDeletes;
pub use outside::{
    AppProjectBoard, AppProjectGit, BoardSnapshot, DeletedProjectParts, FirstAgentStarter,
    HostSnapshots, HostedTerminal, HostedTerminals, OpenedProjectParts, OpenedProjects,
    OwnedSweeps, ProjectAgents, ProjectAutoSpawn, ProjectBoard, ProjectGit, ProjectHosts,
    ProjectResume, ProjectRows, ProjectSessions, ProjectWindow, ProjectWorktreeRemoval,
    RecoveryPasses, ResumeListener, ShownProject, Standing, TerminalRestores,
};
pub use parts_in_app::{AppHosts, AppOpenedParts, BootWork};
pub use passes_in_app::{
    AgentPasses, AppAgentPasses, AppDeletedParts, AppRecovery, IssueTitles, ProjectSweeps,
    ToolBreakdownReplays,
};
pub use recover::SessionsByProject;
pub use recover_in_app::{AppStartup, HostAdopter};

/// What [`ProjectMessages`] is made of.
pub struct ProjectParts {
    pub platform: Platform,
    pub files: Arc<dyn Files>,
    pub rows: Rc<dyn ProjectRows>,
    pub shown: Rc<dyn ShownProject>,
    pub window: Rc<dyn ProjectWindow>,
    pub sessions: Rc<dyn ProjectSessions>,
    pub repos: ProjectRepos,
    pub soft: Arc<SoftDatabase>,
    pub creation: ProjectCreation,
    pub relocation: ProjectRelocation,
    pub deletions: ProjectDeletions,
    pub remover: ProjectFolderRemover,
    pub search: ProjectEntrySearch,
    pub mcp: ProjectMcpConfig,
    pub git: Rc<dyn ProjectGit>,
    pub board: Rc<dyn ProjectBoard>,
    pub agents: Rc<dyn ProjectAgents>,
    pub work: Rc<dyn ProjectWork>,
    pub pull_requests: Rc<dyn PullRequestRefresh>,
    pub deleted: Rc<dyn DeletedProjectParts>,
    pub started: Rc<dyn OpenedProjectParts>,
    pub opened: OpenedProjects,
    pub passes: Rc<dyn RecoveryPasses>,
    pub terminals: Rc<dyn TerminalRestores>,
    pub hosted_terminals: Rc<dyn HostedTerminals>,
    /// `None` when this app has no hosts.
    pub hosts: Option<Rc<dyn ProjectHosts>>,
    pub held: Rc<HeldMessages>,
    pub owed: Rc<dyn OwedToAgents>,
    pub verifiers: Rc<dyn InjectionVerifiers>,
    pub windows: TaskWindows,
    pub expired: Rc<PendingConversationExpired>,
    pub announcer: Rc<TaskWriteAnnouncer>,
    pub app: Rc<dyn AppState>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
    pub sent_reports: Rc<dyn SentReports>,
    pub translate: Translate,
}

/// What goes on now, so that it does not begin twice.
#[derive(Default)]
struct InFlight {
    /// `hostsSweeping`
    sweeping: Marks,
    /// `hostsRevealing`
    revealing: Marks,
    /// `toolBreakdownRepairsInFlight`
    repairs: Marks,
}

/// A set of ids, each for as long as its [`Mark`] is there.
#[derive(Clone, Default)]
struct Marks(Rc<RefCell<HashSet<String>>>);

struct Mark {
    marks: Marks,
    id: String,
}

impl Marks {
    /// `None` when the id is in it already.
    fn mark(&self, id: &str) -> Option<Mark> {
        let is_new = self.0.borrow_mut().insert(id.to_owned());
        is_new.then(|| Mark {
            marks: self.clone(),
            id: id.to_owned(),
        })
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        self.marks.0.borrow_mut().remove(&self.id);
    }
}

/// The messages about projects. The app has one, and a clone is the same one.
#[derive(Clone)]
pub struct ProjectMessages {
    parts: Rc<ProjectParts>,
    in_flight: Rc<InFlight>,
}

const TOLD: SoftlyOptions = SoftlyOptions {
    note: None,
    tag: None,
    expected: false,
    notify: true,
};

fn host_of(project: &Project) -> Option<&str> {
    let remote = project.remote.as_ref()?.as_ref()?;
    Some(&remote.host_id)
}

impl ProjectMessages {
    #[must_use]
    pub fn new(parts: ProjectParts) -> Self {
        Self {
            parts: Rc::new(parts),
            in_flight: Rc::default(),
        }
    }

    /// `PROJECT_LIST`. None at all when they cannot be read, and the user is told.
    #[must_use]
    pub fn list(&self) -> Vec<Project> {
        let parts = &self.parts;
        parts
            .soft
            .softly("project:list", Vec::new(), || parts.rows.list(), TOLD)
    }

    /// `PROJECT_CREATE`
    ///
    /// # Errors
    /// See [`ProjectCreation::create`].
    pub async fn create(&self, requested: &ProjectCreateInput) -> Result<Project, Failure> {
        self.parts.creation.create(requested).await
    }

    /// `PROJECT_GET_CURRENT`
    #[must_use]
    pub fn current(&self) -> Option<Project> {
        let parts = &self.parts;
        let project_id = parts.shown.id().filter(|id| !id.is_empty())?;
        let read = || parts.rows.get(&project_id);
        parts
            .soft
            .softly("project:getCurrent", None, read, SoftlyOptions::default())
    }

    /// `getLastOpenedProject`
    ///
    /// # Errors
    /// Like the messages below, when the global database cannot be read or written.
    pub fn last_opened(&self) -> Result<Option<Project>, Failure> {
        Ok(self.parts.rows.last_opened()?)
    }

    /// `PROJECT_REORDER`
    pub fn reorder(&self, project_ids: &[String]) -> Result<(), Failure> {
        Ok(self.parts.rows.reorder(project_ids)?)
    }

    /// `PROJECT_SET_GROUP`
    pub fn set_group(&self, project_id: &str, group_id: Option<&str>) -> Result<(), Failure> {
        Ok(self.parts.rows.set_group(project_id, group_id)?)
    }

    /// `PROJECT_RENAME`
    pub fn rename(&self, project_id: &str, name: &str) -> Result<Project, Failure> {
        Ok(self.parts.rows.rename(project_id, name)?)
    }

    /// `PROJECT_RELOCATE`
    ///
    /// # Errors
    /// See [`ProjectRelocation::relocate`].
    pub async fn relocate(
        &self,
        project_id: &str,
        new_path: &str,
        options: ProjectRelocateOptions,
    ) -> Result<ProjectRelocateResult, Failure> {
        self.parts
            .relocation
            .relocate(project_id, new_path, options)
            .await
    }

    /// `PROJECT_SET_DEFAULT_AGENT`
    ///
    /// # Errors
    /// A refusal for an agent the app does not know.
    pub fn set_default_agent(&self, project_id: &str, agent: &str) -> Result<Project, Failure> {
        if !self.parts.agents.has(agent) {
            return Err(RefusalError::new(format!("Unknown agent: \"{agent}\"")).into());
        }
        Ok(self.parts.rows.set_default_agent(project_id, agent)?)
    }

    /// `PROJECT_SET_DEFAULT_MODEL`
    pub fn set_default_model(
        &self,
        project_id: &str,
        model: Option<&str>,
    ) -> Result<Project, Failure> {
        Ok(self.parts.rows.set_default_model(project_id, model)?)
    }

    /// `PROJECT_SET_DEFAULT_EFFORT`
    pub fn set_default_effort(
        &self,
        project_id: &str,
        effort: Option<&str>,
    ) -> Result<Project, Failure> {
        Ok(self.parts.rows.set_default_effort(project_id, effort)?)
    }

    /// `PROJECT_PROBE_PATH`: what a folder is, before it becomes a project.
    ///
    /// # Errors
    /// When the projects cannot be read, or the folder's host cannot be asked.
    pub async fn probe_path(&self, folder: &str) -> Result<ProjectPathProbe, Failure> {
        let ProjectParts {
            platform,
            files,
            git,
            ..
        } = &*self.parts;
        let folder = platform.resolve(&[folder]);
        let projects = self.parts.rows.list()?;
        let registered = find_project_at_path(&projects, &folder, *platform);
        let registered = registered.map(|project| project.id.clone());
        let suggested_name = platform.basename(&folder).to_owned();
        if let Some(probe) = git.probe_on_host(&folder) {
            let on_host = probe.await?;
            return Ok(ProjectPathProbe {
                exists: true,
                is_directory: true,
                is_git_repo: on_host.is_git_repo,
                is_inside_worktree: on_host.is_inside_worktree,
                has_commits: on_host.has_commits,
                current_branch: on_host.current_branch,
                suggested_name,
                already_registered_project_id: registered,
            });
        }
        let exists = files.exists(&folder);
        let is_directory = exists && files.stat(&folder)?.kind == EntryKind::Directory;
        let is_git_repo = is_directory && git.is_git_repo(&folder).await;
        let is_inside_worktree = is_directory && git.is_inside_worktree(&folder).await;
        let current_branch = if is_git_repo {
            git.branch(&folder).await
        } else {
            None
        };
        let has_commits = is_git_repo && git.has_commits(&folder).await;
        Ok(ProjectPathProbe {
            exists,
            is_directory,
            is_git_repo,
            is_inside_worktree,
            has_commits,
            current_branch,
            suggested_name,
            already_registered_project_id: registered,
        })
    }

    /// `PROJECT_ENSURE_GIT`
    pub async fn ensure_git(&self, folder: &str) -> ProjectEnsureGitResult {
        let folder = self.parts.platform.resolve(&[folder]);
        let EnsureGitRepoResult { ok, created, error } = self.parts.git.ensure(&folder).await;
        ProjectEnsureGitResult { ok, created, error }
    }

    /// `PROJECT_SEARCH_ENTRIES`
    ///
    /// # Errors
    /// A refusal when the folder is not there, or cannot be read.
    pub async fn search_entries(
        &self,
        input: &ProjectSearchEntriesInput,
    ) -> Result<ProjectSearchEntriesResult, Failure> {
        let folder = self.parts.platform.resolve(&[&input.cwd]);
        if !self.parts.git.is_folder(&folder).await {
            let why = format!("Project search path is not a directory: {folder}");
            return Err(RefusalError::new(why).into());
        }
        let input = ProjectSearchEntriesInput {
            cwd: folder,
            ..input.clone()
        };
        Ok(self.parts.search.search(&input).await?)
    }

    /// `PROJECT_GROUP_LIST`. None at all when they cannot be read, and the user is told.
    #[must_use]
    pub fn groups(&self) -> Vec<ProjectGroup> {
        let parts = &self.parts;
        let read = || parts.rows.groups();
        parts
            .soft
            .softly("projectGroup:list", Vec::new(), read, TOLD)
    }

    /// `PROJECT_GROUP_CREATE`
    pub fn create_group(&self, name: &str) -> Result<ProjectGroup, Failure> {
        Ok(self.parts.rows.create_group(name)?)
    }

    /// `PROJECT_GROUP_UPDATE`
    pub fn update_group(&self, group_id: &str, name: &str) -> Result<ProjectGroup, Failure> {
        Ok(self.parts.rows.update_group(group_id, name)?)
    }

    /// `PROJECT_GROUP_DELETE`
    pub fn delete_group(&self, group_id: &str) -> Result<(), Failure> {
        Ok(self.parts.rows.delete_group(group_id)?)
    }

    /// `PROJECT_GROUP_REORDER`
    pub fn reorder_groups(&self, group_ids: &[String]) -> Result<(), Failure> {
        Ok(self.parts.rows.reorder_groups(group_ids)?)
    }

    /// `PROJECT_GROUP_SET_COLLAPSED`
    pub fn set_group_collapsed(&self, group_id: &str, is_collapsed: bool) -> Result<(), Failure> {
        Ok(self
            .parts
            .rows
            .set_group_collapsed(group_id, is_collapsed)?)
    }
}

impl fmt::Debug for ProjectMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectMessages")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectParts")
            .finish_non_exhaustive()
    }
}
