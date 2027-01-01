//! One artifact of every kind of file the Artifacts view draws, on a task.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_app_access::PartError;
use kangentic_artifacts::error::Result as ArtifactResult;
use kangentic_artifacts::files::source_files::read_local_source;
use kangentic_artifacts::originals::brought::{FileTransfer, original_from_path};
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::outside::TaskLocks;
use kangentic_artifacts::publish::wiring::AnnounceTask;
use kangentic_artifacts::service::{LocalArtifacts, TaskArtifactIndex};
use kangentic_artifacts::store::{LocalArtifactStore, SaveOriginalInput, SaveVersionInput};
use kangentic_db_repositories::TaskRepository;
use kangentic_remote_hosts::disk::Disk;
use kangentic_shared_content::artifacts::local_artifacts::version_of_folder;
use kangentic_shared_types::{
    DevSeedArtifactsResult, LocalArtifactSummary, LocalArtifactsChangedEvent,
};

use super::{SeedError, refused};
use crate::app_data::AppData;
use crate::blocking;

/// What the seed is built from.
pub struct ArtifactSeeds {
    pub data: AppData,
    pub locks: Arc<dyn TaskLocks>,
    /// `ArtifactLinks::announce_changed`, with a project and a task.
    pub announce: AnnounceTask,
    pub artifacts: LocalArtifacts,
    pub conversions: Arc<FileConversions>,
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    /// The worktree the preview runs from. Its samples are in `tests/fixtures/artifact-samples`.
    pub worktree: String,
}

/// The index of a task's artifacts in the database of its project.
struct Index {
    data: AppData,
    project_id: String,
}

impl TaskArtifactIndex for Index {
    fn set_local_artifacts(
        &self,
        task_id: &str,
        summaries: &[LocalArtifactSummary],
    ) -> ArtifactResult<bool> {
        let written = self.with_tasks(|tasks| Ok(tasks.set_local_artifacts(task_id, summaries)?));
        written.map_err(|error| PartError::Failed(Caught::named("Error", &error.to_string())))
    }
}

impl Index {
    fn with_tasks<T>(
        &self,
        act: impl FnOnce(&TaskRepository<'_>) -> Result<T, SeedError>,
    ) -> Result<T, SeedError> {
        let database = self.data.databases.project(&self.project_id)?;
        act(&TaskRepository::new(&database, &*self.data.stamps))
    }
}

/// The names of the samples, in the order they are seeded.
#[derive(Default)]
struct Samples {
    files: Vec<String>,
    folders: Vec<String>,
}

impl ArtifactSeeds {
    /// `seedArtifacts(context, worktreePath, projectId, taskId)`
    ///
    /// # Errors
    /// When the project or the task is not there, or a sample cannot be read or saved.
    pub async fn seed(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<DevSeedArtifactsResult, SeedError> {
        let index = Index {
            data: self.data.clone(),
            project_id: project_id.to_owned(),
        };
        let (index, asked) = (Arc::new(index), task_id.to_owned());
        let looked_up = Arc::clone(&index);
        let project = blocking(move || {
            let project = looked_up
                .data
                .with_projects(|projects| projects.get_by_id(&looked_up.project_id))?
                .ok_or_else(|| refused("The project is not registered"))?;
            match looked_up.with_tasks(|tasks| Ok(tasks.get_by_id(&asked)?))? {
                Some(_) => Ok(project),
                None => Err(refused("The task is not on the board")),
            }
        })
        .await?;
        let store = self
            .artifacts
            .store(&self.artifacts.place(&project.path)?)?;
        let folder = self
            .platform
            .join(&[&self.worktree, "tests", "fixtures", "artifact-samples"]);
        let samples = self.samples(&folder).await?;

        let _lock = self.locks.lock(task_id).await;
        for name in &samples.files {
            let path = self.platform.join(&[&folder, name]);
            let transfer = FileTransfer::default();
            let original = original_from_path(
                &self.conversions,
                &self.disk,
                Some(name),
                Some(&path),
                transfer,
            )
            .await?;
            let staged = store
                .stage_original(SaveOriginalInput {
                    task_id: task_id.to_owned(),
                    name: original.name,
                    kind: original.kind,
                    url: original.url,
                    files: original.files,
                    readable: original.readable,
                    captured: original.captured,
                    provisional: original.provisional,
                })
                .await?;
            store.commit_original(staged).await?;
        }
        for name in samples.folders {
            let versions = self.platform.join(&[&folder, &name]);
            self.seed_versions(&store, task_id, name, &versions).await?;
        }

        let index = index as Arc<dyn TaskArtifactIndex>;
        let held = self
            .artifacts
            .refresh_index(&store, &index, task_id)
            .await?;
        (self.announce)(project_id, task_id);
        for artifact in &held.artifacts {
            self.artifacts.changed().emit(&LocalArtifactsChangedEvent {
                project_id: project_id.to_owned(),
                task_id: task_id.to_owned(),
                artifact_id: Some(artifact.id.clone()),
                version: None,
                closes: None,
                opens: None,
                shows: None,
            });
        }
        Ok(DevSeedArtifactsResult {
            artifacts: held.artifacts.len().into(),
        })
    }

    /// Both from Z to A. The overview shows the newest first, so it lists the folders, and then the files from A
    /// to Z.
    async fn samples(&self, folder: &str) -> Result<Samples, SeedError> {
        let (disk, platform, folder) = (Arc::clone(&self.disk), self.platform, folder.to_owned());
        blocking(move || {
            let mut names = disk.names_in(&folder)?;
            names.sort_by(|left, right| kangentic_i18n::compare_text(right, left));
            let mut samples = Samples::default();
            for name in names {
                match disk.link_stat(&platform.join(&[&folder, &name]))?.kind {
                    EntryKind::File => samples.files.push(name),
                    EntryKind::Directory => samples.folders.push(name),
                    _ => {}
                }
            }
            Ok(samples)
        })
        .await
    }

    /// `seedVersions(store, taskId, samples, name)`: a folder is one artifact, and each `v<N>` in it a version.
    async fn seed_versions(
        &self,
        store: &LocalArtifactStore,
        task_id: &str,
        name: String,
        folder: &str,
    ) -> Result<(), SeedError> {
        let (disk, listed) = (Arc::clone(&self.disk), folder.to_owned());
        let names = blocking(move || disk.names_in(&listed)).await?;
        let mut numbers: Vec<_> = names
            .iter()
            .filter_map(|name| version_of_folder(name))
            .collect();
        numbers.sort_unstable();
        let mut artifact_id = None;
        for number in numbers {
            let source = self.platform.join(&[folder, &format!("v{number}")]);
            let files = read_local_source(&self.disk, &self.conversions, &source).await?;
            let saved = store
                .save_version(&SaveVersionInput {
                    task_id: task_id.to_owned(),
                    artifact_id,
                    name: Some(name.clone()),
                    files,
                    ..SaveVersionInput::default()
                })
                .await?;
            artifact_id = Some(saved.artifact.id);
        }
        Ok(())
    }
}
