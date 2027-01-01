//! Where a project's artifacts are, the index of them on each task, and what a deleted or done task leaves.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::artifacts::drawing_folder::{
    DRAWINGS_FOLDER, PUBLISH_FOLDER_SUFFIX, agent_run_folder_for,
};
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_remote_hosts::files::host_transfer::{HostAccess, HostAccessLookup, ProjectHosts};
use kangentic_shared_content::artifacts::local_artifacts::summarize_local_artifact;
use kangentic_shared_types::{
    LocalArtifact, LocalArtifactSummary, LocalArtifactsChangedEvent, Project, Task,
};

use crate::design_kit::kit_folders::DESIGN_KIT_FOLDER;
use crate::error::{Result, failed, host_failed};
use crate::files::ArtifactFs;
use crate::files::host::HostArtifactFs;
use crate::files::local::{LocalArtifactFs, LocalDisk};
use crate::listeners::Listeners;
use crate::lock;
use crate::store::{LocalArtifactStore, WriteTurns};
use kangentic_app_access::PartError;

/// Where the files of a project are.
#[derive(Clone)]
pub struct ArtifactPlace {
    pub project_path: String,
    pub agent_paths: AgentPaths,
    access: HostAccessLookup,
}

impl ArtifactPlace {
    /// The way to the project's host. `None` for a project on this computer, or a host that is not set up.
    #[must_use]
    pub fn host_access(&self) -> Option<Arc<dyn HostAccess>> {
        (self.access)(self.agent_paths.host_id.as_deref()?)
    }

    /// The way to the project's host, or `None` for a project on this computer.
    fn host_or_refusal(&self) -> Result<Option<Arc<dyn HostAccess>>> {
        if self.agent_paths.host_id.is_none() {
            return Ok(None);
        }
        self.host_access()
            .ok_or_else(host_unavailable_refusal)
            .map(Some)
    }
}

#[must_use]
pub fn host_unavailable_refusal() -> PartError {
    PartError::Refused(
        "This project's host is not available, so its artifacts cannot be reached. Try again once it reconnects."
            .to_owned(),
    )
}

/// The artifact index of a task, which the board shows: `TaskRepository.setLocalArtifacts`.
pub trait TaskArtifactIndex: Send + Sync {
    /// Whether it changed the task.
    ///
    /// # Errors
    /// When the database fails.
    fn set_local_artifacts(
        &self,
        task_id: &str,
        summaries: &[LocalArtifactSummary],
    ) -> Result<bool>;
}

/// A task's folder for drawings, and the file system it is in.
pub struct TaskDrawings {
    pub drawings: Arc<dyn ArtifactFs>,
    pub folder: String,
}

/// What a task holds after a look at its folder, and whether that changed its index.
#[derive(Debug, Clone)]
pub struct RefreshedIndex {
    pub artifacts: Vec<LocalArtifact>,
    pub changed: bool,
}

type TaskLock = Arc<tokio::sync::Mutex<()>>;

/// The artifacts of every project. The app has one, and a clone is the same one.
#[derive(Clone)]
pub struct LocalArtifacts {
    hosts: ProjectHosts,
    local: LocalDisk,
    turns: Arc<WriteTurns>,
    refreshes: Arc<Mutex<HashMap<String, TaskLock>>>,
    changed: Listeners<LocalArtifactsChangedEvent>,
    reporter: Arc<ChokepointReporter>,
}

impl LocalArtifacts {
    #[must_use]
    pub fn new(hosts: ProjectHosts, local: LocalDisk, reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            hosts,
            local,
            turns: Arc::default(),
            refreshes: Arc::default(),
            changed: Listeners::default(),
            reporter: Arc::new(ChokepointReporter::new("local_artifacts", reports)),
        }
    }

    /// `localArtifactEvents`
    #[must_use]
    pub const fn changed(&self) -> &Listeners<LocalArtifactsChangedEvent> {
        &self.changed
    }

    /// # Errors
    /// When the list of projects cannot be read.
    pub fn place(&self, project_path: &str) -> Result<ArtifactPlace> {
        let agent_paths = self
            .hosts
            .paths_of(project_path)
            .map_err(|error| host_failed(&error))?;
        Ok(self.place_with(project_path, agent_paths))
    }

    /// `artifactPlaceFor(project.path, agentPathsForProject(project))`
    #[must_use]
    pub fn place_of(&self, project: &Project) -> ArtifactPlace {
        let remote = project.remote.as_ref().and_then(Option::as_ref);
        let agent_paths = AgentPaths::for_project(&project.path, remote, self.hosts.platform);
        self.place_with(&project.path, agent_paths)
    }

    pub(crate) const fn platform(&self) -> Platform {
        self.hosts.platform
    }

    /// The place of a project whose paths are known.
    #[must_use]
    pub fn place_with(&self, project_path: &str, agent_paths: AgentPaths) -> ArtifactPlace {
        ArtifactPlace {
            project_path: project_path.to_owned(),
            agent_paths,
            access: self.hosts.access.clone(),
        }
    }

    fn files(&self, place: &ArtifactPlace, folder: Option<&str>) -> Result<Arc<dyn ArtifactFs>> {
        Ok(match place.host_or_refusal()? {
            Some(access) => self.on_host(access, &place.agent_paths.project_folder, folder),
            None => Arc::new(LocalArtifactFs::new(
                self.local.clone(),
                &place.project_path,
                folder,
            )),
        })
    }

    fn on_host(
        &self,
        access: Arc<dyn HostAccess>,
        project_folder: &str,
        folder: Option<&str>,
    ) -> Arc<dyn ArtifactFs> {
        Arc::new(HostArtifactFs::new(
            access,
            self.local.disk.clone(),
            project_folder,
            folder,
        ))
    }

    /// The drawings beside where an agent runs.
    ///
    /// # Errors
    /// When the project's host is not available.
    pub fn drawings(
        &self,
        place: &ArtifactPlace,
        agent_run_folder: &str,
    ) -> Result<Arc<dyn ArtifactFs>> {
        Ok(match place.host_or_refusal()? {
            Some(access) => {
                let folder = place.agent_paths.to_agent(agent_run_folder);
                self.on_host(access, &folder, Some(DRAWINGS_FOLDER))
            }
            None => Arc::new(LocalArtifactFs::new(
                self.local.clone(),
                agent_run_folder,
                Some(DRAWINGS_FOLDER),
            )),
        })
    }

    /// # Errors
    /// When the project's host is not available.
    pub fn task_drawings(&self, place: &ArtifactPlace, task: &Task) -> Result<TaskDrawings> {
        let run_folder = agent_run_folder_for(task.worktree_path.as_deref(), &place.project_path);
        let drawings = self.drawings(place, run_folder)?;
        let folder = drawings.join(&[drawings.root(), &task.id]);
        Ok(TaskDrawings { drawings, folder })
    }

    /// # Errors
    /// When the project's host is not available.
    pub fn design_kit(&self, place: &ArtifactPlace) -> Result<Arc<dyn ArtifactFs>> {
        self.files(place, Some(DESIGN_KIT_FOLDER))
    }

    /// # Errors
    /// When the project's host is not available.
    pub fn store(&self, place: &ArtifactPlace) -> Result<LocalArtifactStore> {
        Ok(LocalArtifactStore::new(
            self.files(place, None)?,
            self.turns.clone(),
            self.local.machine.clone(),
        ))
    }

    /// Brings a task's index up to its folder. One task's refreshes run one after another, so the newest look
    /// writes last.
    ///
    /// # Errors
    /// When the folder cannot be read, or the database fails.
    pub async fn refresh_index(
        &self,
        store: &LocalArtifactStore,
        tasks: &Arc<dyn TaskArtifactIndex>,
        task_id: &str,
    ) -> Result<RefreshedIndex> {
        let turn = {
            let mut refreshes = lock(&self.refreshes);
            refreshes.retain(|_, turn| Arc::strong_count(turn) > 1);
            refreshes.entry(task_id.to_owned()).or_default().clone()
        };
        let _turn = turn.lock().await;
        let artifacts = store.list(task_id).await?;
        let summaries: Vec<_> = artifacts.iter().map(summarize_local_artifact).collect();
        let (tasks, task_id) = (tasks.clone(), task_id.to_owned());
        let write = move || tasks.set_local_artifacts(&task_id, &summaries);
        let changed = tokio::task::spawn_blocking(write)
            .await
            .map_err(|error| failed(&error.to_string()))??;
        Ok(RefreshedIndex { artifacts, changed })
    }

    fn report(&self, error: &PartError, stage: &str) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.reporter.report(&error.caught(), details);
    }

    async fn delete_task_folders(
        &self,
        project_path: &str,
        task_id: &str,
    ) -> Result<LocalArtifactStore> {
        let place = self.place(project_path)?;
        let store = self.store(&place)?;
        store.delete_task(task_id).await?;
        let drawings = self.files(&place, Some(DRAWINGS_FOLDER))?;
        let publishing = format!("{task_id}{PUBLISH_FOLDER_SUFFIX}");
        for folder in [task_id, &publishing] {
            let folder = drawings.join(&[drawings.root(), folder]);
            drawings.remove_tree(&folder).await?;
        }
        Ok(store)
    }

    /// Removes what a deleted task saved and drew. A failure is reported and holds nothing up.
    pub async fn remove_task_artifacts(&self, project_path: Option<&str>, task_id: &str) {
        let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
            return;
        };
        if let Err(error) = self.delete_task_folders(project_path, task_id).await {
            self.report(&error, "task_delete");
        }
    }

    /// Removes what a task that is done saved and drew, and empties its index.
    pub async fn remove_task_artifacts_on_done(
        &self,
        project_id: &str,
        project_path: Option<&str>,
        tasks: &Arc<dyn TaskArtifactIndex>,
        task_id: &str,
    ) {
        let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
            return;
        };
        let store = match self.delete_task_folders(project_path, task_id).await {
            Ok(store) => store,
            Err(error) => return self.report(&error, "done_delete"),
        };
        match self.refresh_index(&store, tasks, task_id).await {
            Ok(RefreshedIndex { changed: true, .. }) => {
                self.changed.emit(&LocalArtifactsChangedEvent {
                    project_id: project_id.to_owned(),
                    task_id: task_id.to_owned(),
                    artifact_id: None,
                    version: None,
                    closes: None,
                    opens: None,
                    shows: None,
                });
            }
            Ok(_) => {}
            Err(error) => self.report(&error, "done_index"),
        }
    }
}
