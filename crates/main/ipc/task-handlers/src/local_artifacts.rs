//! `local-artifacts.ts`: the Artifacts view of a task.
//!
//! The parts that keep, draw and publish artifacts run on every thread, so what is asked of them here is `Send`, and
//! an error is theirs: [`PartError::Refused`] is the original's `RefusalError`.
//!
//! Registering the original's handlers also connects the Design agent and its guide to the app's events. Those are
//! methods of `DesignAgents` and `DesignGuideDeliveries`, which the app calls. `IPC.ARTIFACTS_SAVE_DESIGN_GUIDE` goes
//! to `DesignGuideStore::save_edited` as it is.

use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_common::clock::Clock;
use kangentic_app_traits::{Announcements, PartError, ProjectDatabases, Projects};
use kangentic_artifacts::actions::ArtifactRemoval;
use kangentic_artifacts::artifacts::drawing_folder::{agent_run_folder_for, drawing_folder_for};
use kangentic_artifacts::canvas::blank_canvas::{BLANK_CANVAS_NAME, blank_canvas_files};
use kangentic_artifacts::canvas::board_pick::{PickInput, ViewerPages, pick_board_element};
use kangentic_artifacts::delivery::delivery_order::DeliveryOrder;
use kangentic_artifacts::delivery::{DesignSession, DrawingFolder};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::{CopyProgress, CopyStop};
use kangentic_artifacts::listeners::{Listeners, Listening};
use kangentic_artifacts::originals::brought::{FileTransfer, OriginalInput};
use kangentic_artifacts::originals::link::{LinkOriginal, LinkRequest, link_kind};
use kangentic_artifacts::outside::{TaskLocks, ViewWindows};
use kangentic_artifacts::page::live_link_guests::LiveLinkGuests;
use kangentic_artifacts::pictures::DrawnPicture;
use kangentic_artifacts::pictures::picture_size::PictureCrop;
use kangentic_artifacts::publish::build::{PublishBuild, UnfinishedPage};
use kangentic_artifacts::publish::buttons::PublishButtonsShown;
use kangentic_artifacts::publish::publisher::WritePublish;
use kangentic_artifacts::service::RefreshedIndex;
use kangentic_artifacts::store::{ArtifactFileInput, RetakenOriginal};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_ipc_task_lifecycle::files::clipboard_image::Clipboard;
use kangentic_shared_content::artifacts::local_artifacts::{
    clean_artifact_name, is_artifact_task_id, is_local_artifact_id, link_key, never_copied,
};
use kangentic_shared_types::{
    ArtifactImportFileInput, ArtifactImportProgress, ArtifactLinkCopy, ArtifactPickedElement,
    ArtifactPublishing as PublishingNow, ArtifactSendResult, LocalArtifact, LocalArtifactUrls,
    LocalArtifactsChangedEvent, Number, Project, Task, ViewerVersionRef, ipc,
};
use serde_json::Value;

use crate::app::{Background, PageEvent, RaisedWindow, raise};

mod in_app;

pub use in_app::AppArtifacts;

/// `IMPORT_PROGRESS_INTERVAL_MS`: at most this often, and once more at the end.
const IMPORT_PROGRESS_INTERVAL_MS: i64 = 250;

const ARTIFACT_GONE: &str = "That artifact is gone.";
const VERSION_GONE: &str = "That version is gone.";

/// An Original whose files are written, and which no list shows yet.
#[async_trait]
pub trait StagedCopy: Send {
    /// `commitOriginal`
    async fn commit(self: Box<Self>) -> Result<LocalArtifact>;

    /// `discardOriginal`
    async fn discard(self: Box<Self>);
}

/// The files of a Publish that are to be written: what `buildPublish` is asked with.
pub struct PublishFiles {
    pub artifact: LocalArtifact,
    pub version: Number,
    pub unfinished: Option<UnfinishedPage>,
    pub publishing: Arc<dyn ArtifactPublishing>,
    /// `agentRunFolderFor`: the drawings are beside it.
    pub run_folder: String,
}

/// What a Publish is asked with.
pub struct PublishAsk {
    pub artifact_id: String,
    pub version: Number,
    /// `None` when the project's Design agent cannot publish, or there is none.
    pub build: Option<WritePublish>,
    pub design_session: BoxFuture<'static, Result<Option<String>>>,
}

/// The artifacts of one task: `artifactStoreFor(place)`, with what is done to them.
#[async_trait]
pub trait TaskArtifacts: Send + Sync {
    /// `store.list(taskId)`
    async fn list(&self) -> Result<Vec<LocalArtifact>>;

    /// `store.get(taskId, artifactId)`
    async fn get(&self, artifact_id: &str) -> Result<Option<LocalArtifact>>;

    /// `refreshLocalArtifactIndex(store, tasks, taskId)`
    async fn refresh_index(&self) -> Result<RefreshedIndex>;

    /// `store.saveVersion({ taskId, name, files })`, as a new artifact.
    async fn save_new(&self, name: &str, files: Vec<ArtifactFileInput>) -> Result<LocalArtifact>;

    /// `store.stageOriginal({ taskId, ...original })`
    async fn stage_original(&self, original: OriginalInput) -> Result<Box<dyn StagedCopy>>;

    /// `store.retakeOriginal(taskId, artifactId, original.files, name, original.provisional)`
    async fn retake_original(
        &self,
        artifact_id: &str,
        original: &OriginalInput,
        name: &str,
    ) -> Result<RetakenOriginal>;

    /// `removeArtifactParts(scope, store, artifactId, removal, after)`, which takes the task's lock itself.
    async fn remove(
        &self,
        artifact_id: &str,
        removal: ArtifactRemoval,
        after: BoxFuture<'_, Result<()>>,
    ) -> Result<()>;

    /// `(await servedViewerUrl(scope, artifactId))({})`
    async fn viewer_url(&self, artifact_id: &str) -> Result<String>;

    /// `artifactStill(serverKey(..), artifact, () => servedViewerUrl(..), version)`
    async fn still(
        &self,
        artifact: &LocalArtifact,
        version: Option<&ViewerVersionRef>,
    ) -> Result<Option<Arc<str>>>;

    /// `artifactPicture(artifact, () => servedViewerUrl(..), version, board, 'copy', crop)`
    async fn picture(
        &self,
        artifact: &LocalArtifact,
        version: &ViewerVersionRef,
        board: u32,
        crop: Option<PictureCrop>,
    ) -> Result<Option<DrawnPicture>>;

    /// `sendArtifactMessage(context, scope, input)`
    async fn send(
        &self,
        design_session: DesignSession,
        drawing_folder: DrawingFolder,
        input: Value,
    ) -> Result<ArtifactSendResult>;

    /// `activeArtifactPublisher().publish(..)`
    async fn publish(&self, ask: PublishAsk) -> Result<()>;

    /// `buildPublish(..)`
    async fn build_publish(&self, files: PublishFiles) -> Result<PublishBuild>;
}

/// The artifacts of every project.
#[async_trait]
pub trait ArtifactWork: Send + Sync {
    /// `artifactStoreFor(artifactPlaceFor(project.path, agentPathsForProject(project)))`
    ///
    /// # Errors
    /// A refusal while the project's host is not available.
    fn of_task(&self, project: &Project, task_id: &str) -> Result<Arc<dyn TaskArtifacts>>;

    /// `activeArtifactPublisher().publishing(projectId, taskId)`
    fn publishing(&self, project_id: &str, task_id: &str) -> Vec<PublishingNow>;

    /// `imagePng(image, 'copy')`
    async fn png(&self, picture: &DrawnPicture) -> Result<Vec<u8>>;

    /// `originalFromPath(fileName, sourcePath, transfer)`
    async fn original_from_path(
        &self,
        file_name: &str,
        source_path: &str,
        transfer: FileTransfer,
    ) -> Result<OriginalInput>;

    /// `originalFromFile(fileName, dataBase64)`
    async fn original_from_file(&self, file_name: &str, data_base64: &str)
    -> Result<OriginalInput>;

    /// `originalFromAnyLink(link)`
    async fn original_from_link(&self, link: &LinkRequest) -> Result<LinkOriginal>;
}

/// The Design agent of a task.
#[async_trait]
pub trait TaskDesigner: Send + Sync {
    /// `designAgentPublishing(context, projectId)`
    ///
    /// # Errors
    /// When the project cannot be read.
    fn publishing(&self, project_id: &str) -> Result<Option<Arc<dyn ArtifactPublishing>>>;

    /// `designAgentSessionFor(context, projectId, taskId)`
    async fn session_for(&self, project_id: &str, task_id: &str) -> Result<Option<String>>;

    /// `warmDesignAgent(context, projectId, taskId)`
    ///
    /// # Errors
    /// When the project or the task cannot be read.
    fn warm(&self, project_id: &str, task_id: &str) -> Result<()>;
}

/// The pages that send messages.
pub trait SenderPages: Send + Sync {
    /// `event.sender.isDestroyed()`
    fn is_gone(&self, page_id: u32) -> bool;

    /// `event.sender.send(ARTIFACTS_IMPORT_PROGRESS, progress)`
    fn import_progress(&self, page_id: u32, progress: &ArtifactImportProgress);
}

/// `announceArtifactsChanged(context, projectId, taskId)`: `ArtifactLinks::announce_changed`.
pub type Announce = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// The parts of the app that work on artifacts, on any thread.
#[derive(Clone)]
pub struct ArtifactParts {
    pub work: Arc<dyn ArtifactWork>,
    pub designer: Arc<dyn TaskDesigner>,
    /// The one that deliveries and the publisher wait in too.
    pub order: DeliveryOrder,
    pub projects: Arc<dyn Projects>,
    pub databases: Arc<dyn ProjectDatabases>,
    pub locks: Arc<dyn TaskLocks>,
    pub pages: Arc<dyn SenderPages>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// `localArtifactEvents`
    pub changed: Listeners<LocalArtifactsChangedEvent>,
    pub announce: Announce,
}

/// The parts that are about the app's windows.
pub struct ArtifactWindows {
    pub views: Arc<dyn ViewWindows>,
    pub viewers: Arc<dyn ViewerPages>,
    pub guests: Arc<LiveLinkGuests>,
    pub buttons: Arc<PublishButtonsShown>,
    pub clipboard: Rc<dyn Clipboard>,
    pub main_window: Rc<dyn RaisedWindow>,
    pub announcements: Arc<dyn Announcements>,
    pub background: Rc<dyn Background>,
}

type LinkCopying = Shared<BoxFuture<'static, Result<ArtifactLinkCopy>>>;

struct Shelf {
    parts: ArtifactParts,
    /// `copiesInFlight`: the links that are copied now, by project, task and link.
    copies: Mutex<HashMap<String, LinkCopying>>,
    /// `importsInFlight`: the dropped files that are copied now, by project and import.
    imports: Mutex<HashMap<String, CopyStop>>,
}

/// A task whose artifacts are meant.
#[derive(Clone)]
struct Scope {
    shelf: Arc<Shelf>,
    project: Project,
    task_id: String,
    artifacts: Arc<dyn TaskArtifacts>,
}

/// `registerLocalArtifactHandlers`
pub struct LocalArtifactMessages {
    shelf: Arc<Shelf>,
    windows: ArtifactWindows,
    _tells_windows: Listening,
}

/// `new RefusalError(message)`
fn refused<T>(message: &str) -> Result<T> {
    Err(PartError::Refused(message.to_owned()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn check_artifact_id(artifact_id: &str) -> Result<()> {
    if is_local_artifact_id(artifact_id) {
        Ok(())
    } else {
        refused(ARTIFACT_GONE)
    }
}

/// `versionOf`
fn check_version(version: Number) -> Result<()> {
    if version.get().fract() == 0.0 && version.get() >= 1.0 {
        Ok(())
    } else {
        refused(VERSION_GONE)
    }
}

/// `cropOf`
fn check_crop(crop: Option<PictureCrop>) -> Result<()> {
    let Some(PictureCrop {
        x,
        y,
        width,
        height,
    }) = crop
    else {
        return Ok(());
    };
    let is_finite = [x, y, width, height].into_iter().all(f64::is_finite);
    if is_finite && x >= 0.0 && y >= 0.0 && width > 0.0 && height > 0.0 {
        Ok(())
    } else {
        refused("That selection is not on the board.")
    }
}

/// `IMPORT_ID_PATTERN`: the screen names an import with a UUID.
fn is_import_id(id: &str) -> bool {
    let is_known = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    (8..=64).contains(&id.len()) && id.bytes().all(is_known)
}

impl Shelf {
    /// `getProjectDb(projectId)` and `tasks.getById(taskId)`
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>> {
        let mut read = Ok(None);
        self.parts
            .databases
            .with_project(project_id, &mut |connection| {
                read = TaskRepository::new(connection, &SystemStamps).get_by_id(task_id);
            })?;
        Ok(read?)
    }

    /// `scopeOf`
    fn scope(self: &Arc<Self>, project_id: &str, task_id: &str) -> Result<Scope> {
        if !is_artifact_task_id(task_id) {
            return refused("That task is not on a board.");
        }
        let Some(project) = self.parts.projects.get(project_id)? else {
            return refused("That project is no longer open.");
        };
        if self.task(project_id, task_id)?.is_none() {
            return refused("That task is no longer on the board.");
        }
        Ok(Scope {
            shelf: self.clone(),
            artifacts: self.parts.work.of_task(&project, task_id)?,
            project,
            task_id: task_id.to_owned(),
        })
    }

    /// `progressTo`: how much of a file is there, for the page that brought it.
    fn progress_to(&self, page_id: u32, import_id: &str) -> CopyProgress {
        let (clock, pages) = (self.parts.clock.clone(), self.parts.pages.clone());
        let (import_id, last_push) = (import_id.to_owned(), AtomicI64::new(0));
        #[expect(
            clippy::cast_precision_loss,
            reason = "the original counts in the same numbers"
        )]
        let count = |bytes: u64| Number::new(bytes as f64);
        Arc::new(move |sent, total| {
            let now = clock.now_ms();
            if sent < total && now - last_push.load(Ordering::Relaxed) < IMPORT_PROGRESS_INTERVAL_MS
            {
                return;
            }
            last_push.store(now, Ordering::Relaxed);
            if pages.is_gone(page_id) {
                return;
            }
            let progress = ArtifactImportProgress {
                import_id: import_id.clone(),
                sent_bytes: count(sent),
                total_bytes: count(total),
            };
            pages.import_progress(page_id, &progress);
        })
    }
}

impl Scope {
    fn parts(&self) -> &ArtifactParts {
        &self.shelf.parts
    }

    fn task(&self) -> Result<Option<Task>> {
        self.shelf.task(&self.project.id, &self.task_id)
    }

    /// `recordedArtifact`
    async fn recorded(&self, artifact_id: &str, version: Option<Number>) -> Result<LocalArtifact> {
        let Some(artifact) = self.artifacts.get(artifact_id).await? else {
            return refused(ARTIFACT_GONE);
        };
        let has = |version| {
            artifact
                .versions
                .iter()
                .any(|entry| entry.number == version)
        };
        if version.is_some_and(|version| !has(version)) {
            return refused(VERSION_GONE);
        }
        Ok(artifact)
    }

    /// Brings the task's index up to its folder, and tells the board when that changed it.
    async fn refresh(&self) -> Result<Vec<LocalArtifact>> {
        let RefreshedIndex { artifacts, changed } = self.artifacts.refresh_index().await?;
        if changed {
            (self.parts().announce)(&self.project.id, &self.task_id);
        }
        Ok(artifacts)
    }

    /// Tells the views that an artifact changed.
    fn tell_changed(&self, artifact_id: &str) {
        self.parts().changed.emit(&LocalArtifactsChangedEvent {
            project_id: self.project.id.clone(),
            task_id: self.task_id.clone(),
            artifact_id: Some(artifact_id.to_owned()),
            version: None,
            closes: None,
            opens: None,
            shows: None,
        });
    }

    /// `afterChange`
    async fn after_change(&self, artifact_id: &str) -> Result<()> {
        self.refresh().await?;
        self.tell_changed(artifact_id);
        Ok(())
    }

    /// `saveOriginalOf`: a new artifact from what the person brought. The copy runs before the task's lock is taken,
    /// because a large file can take minutes.
    async fn save_original(
        &self,
        original: OriginalInput,
        stop: Option<&CopyStop>,
    ) -> Result<LocalArtifact> {
        let staged = self.artifacts.stage_original(original).await?;
        let _held = self.parts().locks.lock(&self.task_id).await;
        // It was called off after the last piece.
        if let Some(reason) = stop.and_then(CopyStop::reason) {
            staged.discard().await;
            return Err(reason);
        }
        let artifact = staged.commit().await?;
        self.after_change(&artifact.id).await?;
        Ok(artifact)
    }

    /// `retakeOriginalOf`: a link's copy in the place of the one an artifact holds.
    async fn retake_original(
        &self,
        artifact_id: &str,
        original: &OriginalInput,
        name: &str,
    ) -> Result<LocalArtifact> {
        let _held = self.parts().locks.lock(&self.task_id).await;
        let RetakenOriginal {
            artifact,
            retaken,
            renamed,
        } = self
            .artifacts
            .retake_original(artifact_id, original, name)
            .await?;
        if renamed {
            self.after_change(artifact_id).await?;
        } else if retaken {
            self.tell_changed(artifact_id);
        }
        Ok(artifact)
    }

    /// `copyOfLink`: the newest copy of a link the task holds.
    async fn copy_of_link(&self, key: &str) -> Result<Option<LocalArtifact>> {
        let is_copy = |artifact: &LocalArtifact| {
            let url = artifact
                .original
                .as_ref()
                .and_then(|original| original.url.as_deref());
            url.is_some_and(|url| link_key(url) == key)
        };
        let copies = self.artifacts.list().await?.into_iter().filter(is_copy);
        // The first one of those that are as new.
        Ok(copies.reduce(|newest, copy| {
            if copy.created_at > newest.created_at {
                copy
            } else {
                newest
            }
        }))
    }

    /// `linkNameOnTask`: the name the task gives a link.
    fn link_name(&self, url: &str) -> Result<Option<String>> {
        let key = link_key(url);
        let links = self.task()?.map(|task| task.artifacts).unwrap_or_default();
        let link = links.into_iter().find(|link| link_key(&link.url) == key);
        Ok(link.and_then(|link| clean_artifact_name(&link.name?)))
    }

    /// The copy that `IPC.ARTIFACTS_SNAPSHOT_ORIGINAL` starts.
    async fn copy_link(self, link: LinkRequest) -> Result<ArtifactLinkCopy> {
        let url = link.url.as_str();
        let key = link_key(url);
        let existing = self.copy_of_link(&key).await?;
        let is_stand_in = existing.as_ref().is_some_and(never_copied);
        if let Some(artifact) = existing.filter(|_| !is_stand_in) {
            return Ok(ArtifactLinkCopy::Saved { artifact });
        }
        // The page takes seconds to load, so nothing holds the task meanwhile.
        let LinkOriginal::Opened(original) = self.parts().work.original_from_link(&link).await?
        else {
            return Ok(ArtifactLinkCopy::Unopened);
        };
        let name = self
            .link_name(url)?
            .unwrap_or_else(|| original.name.clone());
        // Asked again, because of those seconds.
        let held = if is_stand_in {
            self.copy_of_link(&key).await?
        } else {
            None
        };
        let artifact = match held {
            Some(held) => self.retake_original(&held.id, &original, &name).await?,
            None => {
                self.save_original(OriginalInput { name, ..original }, None)
                    .await?
            }
        };
        Ok(ArtifactLinkCopy::Saved { artifact })
    }

    /// Writes the files of a Publish for the Design agent.
    fn publish_writer(
        &self,
        version: Number,
        publishing: Arc<dyn ArtifactPublishing>,
    ) -> WritePublish {
        let scope = self.clone();
        Box::new(move |artifact, unfinished| {
            Box::pin(async move {
                let project = scope.parts().projects.get(&scope.project.id)?;
                let (Some(task), Some(project)) = (scope.task()?, project) else {
                    return refused("That task is no longer on the board.");
                };
                let run_folder = agent_run_folder_for(task.worktree_path.as_deref(), &project.path);
                let files = PublishFiles {
                    artifact,
                    version,
                    unfinished,
                    publishing,
                    run_folder: run_folder.to_owned(),
                };
                scope.artifacts.build_publish(files).await
            })
        })
    }

    async fn remove(&self, artifact_id: &str, removal: ArtifactRemoval) -> Result<()> {
        let after = Box::pin(self.after_change(artifact_id));
        self.artifacts.remove(artifact_id, removal, after).await
    }
}

impl LocalArtifactMessages {
    /// The windows hear of each change from here on, as long as this is kept.
    #[must_use]
    pub fn new(parts: ArtifactParts, windows: ArtifactWindows) -> Self {
        let views = windows.views.clone();
        let tells_windows = parts
            .changed
            .listen(move |event| match serde_json::to_value(event) {
                Ok(event) => views.broadcast(ipc::ARTIFACTS_CHANGED, event),
                Err(error) => tracing::error!("[artifacts] A change has no JSON form: {error}"),
            });
        Self {
            shelf: Arc::new(Shelf {
                parts,
                copies: Mutex::default(),
                imports: Mutex::default(),
            }),
            windows,
            _tells_windows: tells_windows,
        }
    }

    fn scope(&self, project_id: &str, task_id: &str) -> Result<Scope> {
        self.shelf.scope(project_id, task_id)
    }

    /// `IPC.ARTIFACTS_LIST`. The folder is the truth, and the task's index follows it.
    ///
    /// # Errors
    /// A refusal when the task or its project is gone, or its host is not there. Otherwise why the folder or the
    /// database cannot be read. That holds for the others too.
    pub async fn list(&self, task_id: &str, project_id: &str) -> Result<Vec<LocalArtifact>> {
        self.scope(project_id, task_id)?.refresh().await
    }

    /// `IPC.ARTIFACTS_URLS`
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub async fn urls(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
    ) -> Result<LocalArtifactUrls> {
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        let viewer_url = scope.artifacts.viewer_url(artifact_id).await?;
        Ok(LocalArtifactUrls { viewer_url })
    }

    /// `IPC.ARTIFACTS_STILL`: the picture of a card, or of one version at the size of its board.
    ///
    /// # Errors
    /// See [`list`](Self::list), and when the browser fails.
    pub async fn still(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
        version: Option<&ViewerVersionRef>,
    ) -> Result<Option<Arc<str>>> {
        if let Some(ViewerVersionRef::Number(version)) = version {
            check_version(*version)?;
        }
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        let artifact = scope.recorded(artifact_id, None).await?;
        scope.artifacts.still(&artifact, version).await
    }

    /// `IPC.ARTIFACTS_COPY_PICTURE`: a board, or a part of it, for the clipboard. False when there is no picture. A
    /// clipboard that refuses the picture is only logged.
    ///
    /// # Errors
    /// See [`list`](Self::list), and when the browser fails.
    pub async fn copy_picture(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
        version: &ViewerVersionRef,
        board: Number,
        crop: Option<PictureCrop>,
    ) -> Result<bool> {
        let number = match version {
            ViewerVersionRef::Number(number) => Some(*number),
            ViewerVersionRef::Original(_) => None,
        };
        number.map_or(Ok(()), check_version)?;
        if board.get().fract() != 0.0 || board.get() < 0.0 {
            return refused("That board is gone.");
        }
        let board = board.as_i64().and_then(|board| u32::try_from(board).ok());
        check_crop(crop)?;
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        let artifact = scope.recorded(artifact_id, number).await?;
        // No canvas has that many boards.
        let board = board.unwrap_or(u32::MAX);
        let Some(picture) = scope
            .artifacts
            .picture(&artifact, version, board, crop)
            .await?
        else {
            return Ok(false);
        };
        if picture.image.width > 0 && picture.image.height > 0 {
            let copied = match self.shelf.parts.work.png(&picture).await {
                Ok(png) => self.windows.clipboard.write_png(png).await,
                Err(error) => Err(error.into()),
            };
            if let Err(error) = copied {
                tracing::error!("[clipboard] Copy Image failed: {error}");
            }
        }
        Ok(true)
    }

    /// `IPC.ARTIFACTS_NEW_CANVAS`: a blank board to sketch on.
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub async fn new_canvas(&self, task_id: &str, project_id: &str) -> Result<LocalArtifact> {
        let scope = self.scope(project_id, task_id)?;
        let _held = scope.parts().locks.lock(task_id).await;
        let saved = scope
            .artifacts
            .save_new(BLANK_CANVAS_NAME, blank_canvas_files());
        let artifact = saved.await?;
        scope.after_change(&artifact.id).await?;
        Ok(artifact)
    }

    /// `IPC.ARTIFACTS_DELETE_VERSION`
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub async fn delete_version(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Result<()> {
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        check_version(version)?;
        scope
            .remove(artifact_id, ArtifactRemoval::Version(version))
            .await
    }

    /// `IPC.ARTIFACTS_DELETE_PREVIOUS_VERSIONS`
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub async fn delete_previous_versions(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Result<()> {
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        check_version(version)?;
        scope
            .remove(artifact_id, ArtifactRemoval::Before(version))
            .await
    }

    /// `IPC.ARTIFACTS_DELETE`
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub async fn delete(&self, task_id: &str, artifact_id: &str, project_id: &str) -> Result<()> {
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        scope.remove(artifact_id, ArtifactRemoval::Artifact).await
    }

    /// `IPC.ARTIFACTS_SEND`: the owner's notes, for the Design agent.
    ///
    /// # Errors
    /// See [`list`](Self::list), and when the message is not one or does not go in.
    pub async fn send(
        &self,
        task_id: &str,
        input: Value,
        project_id: &str,
    ) -> Result<ArtifactSendResult> {
        let scope = self.scope(project_id, task_id)?;
        let session_scope = scope.clone();
        let design_session: DesignSession = Box::new(move || {
            Box::pin(async move {
                let Scope {
                    project, task_id, ..
                } = &session_scope;
                let designer = &session_scope.parts().designer;
                designer.session_for(&project.id, task_id).await
            })
        });
        let folder_scope = scope.clone();
        let drawing_folder: DrawingFolder = Box::new(move || {
            let platform = folder_scope.parts().platform;
            let task = folder_scope.task()?;
            Ok(task.map(|task| {
                let project_path = &folder_scope.project.path;
                drawing_folder_for(
                    platform,
                    &task.id,
                    task.worktree_path.as_deref(),
                    project_path,
                )
            }))
        });
        scope
            .artifacts
            .send(design_session, drawing_folder, input)
            .await
    }

    /// `IPC.ARTIFACTS_PUBLISH`: over once the request is in the Design agent's terminal. The start of the agent takes
    /// its turn behind what was sent before.
    ///
    /// # Errors
    /// See [`list`](Self::list), and when nothing can be published now.
    pub async fn publish(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Result<()> {
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        check_version(version)?;
        let publishing = scope.parts().designer.publishing(project_id)?;
        let session_scope = scope.clone();
        let ask = PublishAsk {
            artifact_id: artifact_id.to_owned(),
            version,
            build: publishing.map(|publishing| scope.publish_writer(version, publishing)),
            // Its place in the line is taken when the publisher asks for the session.
            design_session: Box::pin(async move {
                let Scope {
                    project, task_id, ..
                } = &session_scope;
                let parts = session_scope.parts();
                let session = parts.designer.session_for(&project.id, task_id);
                parts.order.run(&project.id, task_id, session).await
            }),
        };
        scope.artifacts.publish(ask).await
    }

    /// `IPC.ARTIFACTS_PUBLISHING`
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub fn publishing(&self, task_id: &str, project_id: &str) -> Result<Vec<PublishingNow>> {
        let scope = self.scope(project_id, task_id)?;
        Ok(scope.parts().work.publishing(project_id, task_id))
    }

    /// `IPC.ARTIFACTS_WARM_AGENT`
    ///
    /// # Errors
    /// See [`list`](Self::list).
    pub fn warm_agent(&self, task_id: &str, project_id: &str) -> Result<()> {
        let scope = self.scope(project_id, task_id)?;
        scope.parts().designer.warm(project_id, task_id)
    }

    /// `IPC.ARTIFACTS_IMPORT_FILE`: a file that was dropped on the view, from page `page_id`.
    ///
    /// # Errors
    /// See [`list`](Self::list), when the file cannot be read, and with the reason when it was called off.
    pub async fn import_file(
        &self,
        page_id: u32,
        task_id: &str,
        input: &ArtifactImportFileInput,
        project_id: &str,
    ) -> Result<LocalArtifact> {
        let scope = self.scope(project_id, task_id)?;
        let work = &scope.parts().work;
        let (file_name, source_path, import_id) = match input {
            ArtifactImportFileInput::DataBase64 {
                file_name,
                data_base64,
            } => {
                let original = work.original_from_file(file_name, data_base64).await?;
                return scope.save_original(original, None).await;
            }
            ArtifactImportFileInput::SourcePath {
                file_name,
                source_path,
                import_id,
            } => (file_name, source_path, import_id.as_deref()),
        };
        let import_id = import_id.filter(|id| is_import_id(id));
        let key = import_id.map(|id| format!("{project_id}:{id}"));
        let stop = CopyStop::default();
        if let Some(key) = &key {
            lock(&self.shelf.imports).insert(key.clone(), stop.clone());
        }
        let transfer = FileTransfer {
            stop: Some(stop.clone()),
            on_progress: import_id.map(|id| self.shelf.progress_to(page_id, id)),
        };
        let saved = async {
            let original = work
                .original_from_path(file_name, source_path, transfer)
                .await?;
            scope.save_original(original, Some(&stop)).await
        };
        let saved = saved.await;
        if let Some(key) = &key {
            lock(&self.shelf.imports).remove(key);
        }
        saved
    }

    /// `IPC.ARTIFACTS_CANCEL_IMPORT`: a file that is copied now stops at its next piece. One that is saved stays.
    pub fn cancel_import(&self, import_id: &str, project_id: &str) {
        let key = format!("{project_id}:{import_id}");
        if let Some(stop) = lock(&self.shelf.imports).get(&key) {
            stop.stop(PartError::Refused(
                "Bringing the file in was canceled.".to_owned(),
            ));
        }
    }

    /// `IPC.ARTIFACTS_SNAPSHOT_ORIGINAL`: a copy of a link. Who asks for one that is being copied waits for that
    /// copy, and one the task holds is answered as it is.
    ///
    /// # Errors
    /// See [`list`](Self::list), and when the page cannot be copied.
    pub async fn snapshot_original(
        &self,
        task_id: &str,
        url: &str,
        project_id: &str,
    ) -> Result<ArtifactLinkCopy> {
        let scope = self.scope(project_id, task_id)?;
        let (url, kind) = link_kind(url)?;
        let key = format!("{project_id}:{task_id}:{}", link_key(url.as_str()));
        let copying = {
            let mut copies = lock(&self.shelf.copies);
            let begin = || {
                let (shelf, key) = (self.shelf.clone(), key.clone());
                let link = LinkRequest {
                    project_id: project_id.to_owned(),
                    task_id: task_id.to_owned(),
                    url,
                    kind,
                };
                let copying = async move {
                    let copy = scope.copy_link(link).await;
                    lock(&shelf.copies).remove(&key);
                    copy
                };
                let copying = copying.boxed().shared();
                // It goes on when nobody waits for it any more.
                let kept = copying.clone().map(drop);
                self.windows.background.spawn(Box::pin(kept));
                copying
            };
            copies.entry(key.clone()).or_insert_with(begin).clone()
        };
        copying.await
    }

    /// `IPC.ARTIFACTS_RETAKE_ORIGINAL`: takes the copy of a link again, while no version was made of it.
    ///
    /// # Errors
    /// See [`list`](Self::list), and when the page cannot be copied.
    pub async fn retake_original(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
    ) -> Result<LocalArtifact> {
        let scope = self.scope(project_id, task_id)?;
        check_artifact_id(artifact_id)?;
        let artifact = scope.recorded(artifact_id, None).await?;
        let source = artifact.original.as_ref();
        let source =
            source.filter(|source| source.captured != Some(true) && artifact.versions.is_empty());
        let source = source.and_then(|source| source.url.as_deref());
        let Some(source) = source.filter(|url| !url.is_empty()) else {
            return Ok(artifact);
        };
        let (url, kind) = link_kind(source)?;
        let link = LinkRequest {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            url,
            kind,
        };
        let LinkOriginal::Opened(original) = scope.parts().work.original_from_link(&link).await?
        else {
            // The copy that was taken while the link opened stays.
            return Ok(artifact);
        };
        let name = scope.link_name(source)?;
        let name = name.as_deref().unwrap_or(&original.name);
        scope.retake_original(artifact_id, &original, name).await
    }

    /// `IPC.ARTIFACTS_LIVE_LINK_GUEST`: page `guest_id`, in the window of page `page_id`, shows a link live.
    ///
    /// # Errors
    /// A refusal for a page that window does not show.
    pub fn live_link_guest(&self, page_id: u32, guest_id: u32) -> Result<()> {
        if self
            .windows
            .viewers
            .shown_in(page_id, guest_id.into())
            .is_none()
        {
            return refused("That page is not in this window.");
        }
        self.windows.guests.mark(guest_id);
        Ok(())
    }

    /// `IPC.ARTIFACTS_PICK_ELEMENT`: what is under a click, or in a box, on a board that page `page_id` shows.
    ///
    /// # Errors
    /// See [`pick_board_element`].
    pub async fn pick_element(
        &self,
        page_id: u32,
        input: &PickInput,
    ) -> Result<Option<ArtifactPickedElement>> {
        pick_board_element(&*self.windows.viewers, page_id, input).await
    }

    /// `IPC.ARTIFACTS_SHOW_PUBLISH_BUTTONS`: all the Publish buttons that page `page_id` shows.
    pub fn show_publish_buttons(&self, page_id: u32, keys: Vec<String>) {
        self.windows.buttons.sync(page_id, keys);
    }

    /// `IPC.ARTIFACTS_OPEN_SETTINGS`: the main window comes forward, and opens the settings of artifacts.
    pub fn open_settings(&self) {
        let window = &*self.windows.main_window;
        if window.is_destroyed() {
            return;
        }
        raise(window);
        let announcements = &self.windows.announcements;
        announcements.send_to_renderer(ipc::ARTIFACTS_SETTINGS_REQUESTED, &[]);
    }

    /// `watchWindowEnd`: a page that reloads, crashes or closes shows no buttons any more.
    pub fn page_event(&self, page_id: u32, event: PageEvent) {
        if event.ends_page() {
            self.windows.buttons.sync(page_id, Vec::new());
        }
    }
}

impl fmt::Debug for LocalArtifactMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LocalArtifactMessages")
            .finish_non_exhaustive()
    }
}
