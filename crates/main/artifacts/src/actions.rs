//! What the Artifacts view and an agent's tools both do to an artifact: serve it for a picture, and delete it or some
//! of its versions.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_shared_content::artifacts::local_artifacts::versions_before;
use kangentic_shared_types::Number;

use crate::error::{Result, refused};
use crate::files::{ArtifactFileHash, ArtifactReadHandle};
use crate::outside::{Machine, TaskLocks};
use crate::pictures::ViewerUrl;
use crate::server::request::Served;
use crate::server::site::ServedArtifact;
use crate::server::{ArtifactServer, ArtifactServers, artifact_server_key};
use crate::service::{ArtifactPlace, LocalArtifacts};
use crate::store::{Content, LocalArtifactStore};
use kangentic_app_traits::PartError;

/// Which task's artifacts, and where they are.
#[derive(Clone)]
pub struct ArtifactScope {
    pub project_id: String,
    pub task_id: String,
    pub place: ArtifactPlace,
}

/// An artifact of a task, as the server reads it. The store is made for each read, so a host that came back is
/// reached again.
struct StoredArtifact {
    artifacts: LocalArtifacts,
    scope: ArtifactScope,
    artifact_id: String,
}

impl StoredArtifact {
    fn store(&self) -> Result<LocalArtifactStore> {
        self.artifacts.store(&self.scope.place)
    }
}

fn content_of(served: Served) -> Content {
    match served {
        Served::Original => Content::Original,
        Served::Version(number) => Content::Version(Number::from(number)),
    }
}

#[async_trait]
impl ServedArtifact for StoredArtifact {
    async fn read(&self, content: Served, file: &str) -> Result<Option<Vec<u8>>> {
        let store = self.store()?;
        store
            .read_file(
                &self.scope.task_id,
                &self.artifact_id,
                content_of(content),
                file,
            )
            .await
    }

    fn opens_files(&self) -> bool {
        true
    }

    async fn open(
        &self,
        content: Served,
        file: &str,
    ) -> Result<Option<Arc<dyn ArtifactReadHandle>>> {
        let store = self.store()?;
        store
            .open_file(
                &self.scope.task_id,
                &self.artifact_id,
                content_of(content),
                file,
            )
            .await
    }

    async fn list(&self, version: u32) -> Result<Option<Vec<ArtifactFileHash>>> {
        let listing = async {
            let store = self.store()?;
            store
                .version_listing(
                    &self.scope.task_id,
                    &self.artifact_id,
                    Number::from(version),
                )
                .await
        };
        match listing.await {
            Ok(files) => Ok(Some(files)),
            // A version that was deleted since the view asked has no files to list, nor has a store that refuses.
            Err(PartError::Refused(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Reads one file of what [`ArtifactActions::with_one_off_viewer_url`] serves.
#[async_trait]
pub trait OneOffFiles: Send + Sync {
    /// `None` for a file that is not there.
    ///
    /// # Errors
    /// When the file cannot be read.
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>>;
}

struct OneOff(Arc<dyn OneOffFiles>);

#[async_trait]
impl ServedArtifact for OneOff {
    async fn read(&self, _content: Served, file: &str) -> Result<Option<Vec<u8>>> {
        self.0.read(file).await
    }
}

/// Takes files off the server again, also when the work on them is dropped.
struct Registered {
    server: Arc<ArtifactServer>,
    key: String,
}

impl Drop for Registered {
    fn drop(&mut self) {
        self.server.unregister(&self.key);
    }
}

/// What a delete takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArtifactRemoval {
    Artifact,
    Version(Number),
    /// Every version before this one.
    Before(Number),
}

/// What a delete took. No version means nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum ArtifactRemoved {
    Artifact,
    Versions(Vec<Number>),
}

/// Serves and deletes artifacts.
#[derive(Clone)]
pub struct ArtifactActions {
    pub artifacts: LocalArtifacts,
    pub servers: Arc<ArtifactServers>,
    pub locks: Arc<dyn TaskLocks>,
    pub machine: Machine,
}

/// `query => server.viewerUrl({ ...first, ...query })`. No query names what is already there.
fn viewer_url(server: Arc<ArtifactServer>, first: Vec<(&'static str, String)>) -> ViewerUrl {
    Arc::new(move |query| {
        let first = first.iter().map(|(name, value)| (*name, value.as_str()));
        let all: Vec<(&str, &str)> = first.chain(query.iter().copied()).collect();
        server.viewer_url(&all)
    })
}

impl ArtifactActions {
    /// `servedViewerUrl(scope, artifactId)`: puts an artifact on the server, and says where its viewer page is.
    ///
    /// # Errors
    /// When the server does not start.
    pub async fn served_viewer_url(
        &self,
        scope: &ArtifactScope,
        artifact_id: &str,
    ) -> Result<ViewerUrl> {
        let server = self.servers.get().await?;
        let key = artifact_server_key(&scope.project_id, &scope.task_id, artifact_id);
        let artifact = StoredArtifact {
            artifacts: self.artifacts.clone(),
            scope: scope.clone(),
            artifact_id: artifact_id.to_owned(),
        };
        let token = server.register(&key, Arc::new(artifact))?;
        // `keep` tells the viewer that this server answers for a version's digest.
        Ok(viewer_url(
            server,
            vec![("a", token), ("keep", "1".to_owned())],
        ))
    }

    /// `withOneOffViewerUrl(read, work)`: serves files that no artifact holds for as long as the work runs.
    ///
    /// # Errors
    /// When the server does not start, or the work fails.
    pub async fn with_one_off_viewer_url<Output, Work>(
        &self,
        files: Arc<dyn OneOffFiles>,
        work: impl FnOnce(ViewerUrl) -> Work + Send,
    ) -> Result<Output>
    where
        Work: Future<Output = Result<Output>> + Send,
    {
        let server = self.servers.get().await?;
        let key = format!("one-off:{}", self.machine.random_hex::<12>()?);
        let token = server.register(&key, Arc::new(OneOff(files)))?;
        let _registered = Registered {
            server: Arc::clone(&server),
            key,
        };
        work(viewer_url(server, vec![("a", token)])).await
    }

    /// `removeArtifactParts(scope, store, artifactId, removal, after)`: deletes in the task's lock, and takes what it
    /// deleted off the server. `after` runs in the same lock once something went.
    ///
    /// # Errors
    /// When the artifact does not hold what is to go, or the delete or `after` fails.
    pub async fn remove_parts(
        &self,
        scope: &ArtifactScope,
        store: &LocalArtifactStore,
        artifact_id: &str,
        removal: ArtifactRemoval,
        after: impl Future<Output = Result<()>> + Send,
    ) -> Result<ArtifactRemoved> {
        let task_id = &scope.task_id;
        let key = artifact_server_key(&scope.project_id, task_id, artifact_id);
        let _lock = self.locks.lock(task_id).await;
        let (version, only_that) = match removal {
            ArtifactRemoval::Artifact => {
                store.delete_artifact(task_id, artifact_id).await?;
                if let Some(server) = self.servers.running() {
                    server.unregister(&key);
                }
                after.await?;
                return Ok(ArtifactRemoved::Artifact);
            }
            ArtifactRemoval::Version(version) => (version, true),
            ArtifactRemoval::Before(version) => (version, false),
        };
        let Some(artifact) = store.get(task_id, artifact_id).await? else {
            return refused("That artifact is gone.");
        };
        // Also for the versions before one, because a number past the newest would take them all.
        if !artifact
            .versions
            .iter()
            .any(|entry| entry.number == version)
        {
            return refused("That version is gone.");
        }
        let numbers: Vec<Number> = if only_that {
            vec![version]
        } else {
            let before = versions_before(&artifact, version);
            before.into_iter().map(|entry| entry.number).collect()
        };
        if numbers.is_empty() {
            return Ok(ArtifactRemoved::Versions(numbers));
        }
        store
            .delete_versions(task_id, artifact_id, &numbers)
            .await?;
        if let Some(server) = self.servers.running() {
            let numbers = numbers.iter().filter_map(|number| number.as_i64());
            for number in numbers.filter_map(|number| u32::try_from(number).ok()) {
                server.forget_version(&key, number);
            }
        }
        after.await?;
        Ok(ArtifactRemoved::Versions(numbers))
    }
}
