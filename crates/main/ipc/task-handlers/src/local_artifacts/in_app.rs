//! The artifacts of the running app. Everything here passes a call on.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_artifacts::actions::{ArtifactActions, ArtifactRemoval, ArtifactScope};
use kangentic_artifacts::artifacts::design_agent::{DesignAgentStarter, DesignAgents};
use kangentic_artifacts::artifacts::outside::ProjectDatabases;
use kangentic_artifacts::delivery::{
    ArtifactDeliveries, DeliveryScope, DesignSession, DrawingFolder,
};
use kangentic_artifacts::error::{ArtifactError, Result};
use kangentic_artifacts::originals::brought::{
    FileTransfer, OriginalInput, original_from_file, original_from_path,
};
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::originals::link::{LinkOriginal, LinkOriginals, LinkRequest};
use kangentic_artifacts::outside::ProjectArtifactIndex;
use kangentic_artifacts::picture_size::PictureCrop;
use kangentic_artifacts::pictures::talk::PictureTarget;
use kangentic_artifacts::pictures::{
    ArtifactPictures, DrawError, DrawnPicture, PictureFor, PicturePngs, PicturePurpose,
};
use kangentic_artifacts::publish::build::{PublishBuild, PublishBuildInput, PublishBuilder};
use kangentic_artifacts::publish::publisher::{ArtifactPublisher, PublishRequest};
use kangentic_artifacts::server::artifact_server_key;
use kangentic_artifacts::service::{RefreshedIndex, TaskArtifactIndex};
use kangentic_artifacts::store::{
    ArtifactFileInput, LocalArtifactStore, RetakenOriginal, SaveOriginalInput, SaveVersionInput,
    StagedOriginal,
};
use kangentic_remote_hosts::disk::Disk;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ArtifactNoteSender, ArtifactPublishing as PublishingNow, ArtifactSendResult, LocalArtifact,
    Project, ViewerVersionRef,
};
use serde_json::Value;

use super::{ArtifactWork, PublishAsk, PublishFiles, StagedCopy, TaskArtifacts, TaskDesigner};

/// The parts that keep, draw and publish the artifacts of every project. A clone is the same ones.
#[derive(Clone)]
pub struct AppArtifacts {
    pub actions: ArtifactActions,
    pub databases: Arc<dyn ProjectDatabases>,
    pub pictures: Arc<ArtifactPictures>,
    pub pngs: Arc<PicturePngs>,
    pub deliveries: Arc<ArtifactDeliveries>,
    pub publisher: Arc<ArtifactPublisher>,
    pub builder: PublishBuilder,
    pub links: Arc<LinkOriginals>,
    pub conversions: Arc<FileConversions>,
    pub disk: Arc<dyn Disk>,
}

struct OpenTask {
    app: AppArtifacts,
    scope: ArtifactScope,
    store: LocalArtifactStore,
    /// The artifact index on the task.
    index: Arc<dyn TaskArtifactIndex>,
}

struct Staged {
    store: LocalArtifactStore,
    original: StagedOriginal,
}

/// The error as the original throws it.
fn not_drawn(error: DrawError) -> ArtifactError {
    match error {
        DrawError::Other(error) => error,
        DrawError::Capture(ref cause) => {
            let facts = Facts {
                error: CaughtError {
                    name: Some("PictureCaptureFailed".to_owned()),
                    message: error.to_string(),
                    ..CaughtError::default()
                },
                ..Facts::default()
            };
            Caught::new(facts, Some(cause.caught())).into()
        }
        DrawError::Step(_) | DrawError::Selector(_) => ArtifactError::Refused(error.to_string()),
    }
}

#[async_trait]
impl StagedCopy for Staged {
    async fn commit(self: Box<Self>) -> Result<LocalArtifact> {
        self.store.commit_original(self.original).await
    }

    async fn discard(self: Box<Self>) {
        self.store.discard_original(self.original).await;
    }
}

#[async_trait]
impl TaskArtifacts for OpenTask {
    async fn list(&self) -> Result<Vec<LocalArtifact>> {
        self.store.list(&self.scope.task_id).await
    }

    async fn get(&self, artifact_id: &str) -> Result<Option<LocalArtifact>> {
        self.store.get(&self.scope.task_id, artifact_id).await
    }

    async fn refresh_index(&self) -> Result<RefreshedIndex> {
        let artifacts = &self.app.actions.artifacts;
        artifacts
            .refresh_index(&self.store, &self.index, &self.scope.task_id)
            .await
    }

    async fn save_new(&self, name: &str, files: Vec<ArtifactFileInput>) -> Result<LocalArtifact> {
        let input = SaveVersionInput {
            task_id: self.scope.task_id.clone(),
            name: Some(name.to_owned()),
            files,
            ..SaveVersionInput::default()
        };
        Ok(self.store.save_version(&input).await?.artifact)
    }

    async fn stage_original(&self, original: OriginalInput) -> Result<Box<dyn StagedCopy>> {
        let OriginalInput {
            name,
            kind,
            url,
            files,
            readable,
            captured,
            provisional,
        } = original;
        let input = SaveOriginalInput {
            task_id: self.scope.task_id.clone(),
            name,
            kind,
            url,
            files,
            readable,
            captured,
            provisional,
        };
        Ok(Box::new(Staged {
            original: self.store.stage_original(input).await?,
            store: self.store.clone(),
        }))
    }

    async fn retake_original(
        &self,
        artifact_id: &str,
        original: &OriginalInput,
        name: &str,
    ) -> Result<RetakenOriginal> {
        let OriginalInput {
            files, provisional, ..
        } = original;
        let task_id = &self.scope.task_id;
        self.store
            .retake_original(task_id, artifact_id, files, Some(name), *provisional)
            .await
    }

    async fn remove(
        &self,
        artifact_id: &str,
        removal: ArtifactRemoval,
        after: BoxFuture<'_, Result<()>>,
    ) -> Result<()> {
        let actions = &self.app.actions;
        actions
            .remove_parts(&self.scope, &self.store, artifact_id, removal, after)
            .await
            .map(drop)
    }

    async fn viewer_url(&self, artifact_id: &str) -> Result<String> {
        let viewer_url = self
            .app
            .actions
            .served_viewer_url(&self.scope, artifact_id)
            .await?;
        Ok(viewer_url(&[]))
    }

    async fn still(
        &self,
        artifact: &LocalArtifact,
        version: Option<&ViewerVersionRef>,
    ) -> Result<Option<Arc<str>>> {
        let ArtifactScope {
            project_id,
            task_id,
            ..
        } = &self.scope;
        let key = artifact_server_key(project_id, task_id, &artifact.id);
        let (actions, scope, id) = (
            self.app.actions.clone(),
            self.scope.clone(),
            artifact.id.clone(),
        );
        let viewer_url = async move { actions.served_viewer_url(&scope, &id).await };
        let still = self.app.pictures.still(&key, artifact, viewer_url, version);
        still.await.map_err(not_drawn)
    }

    async fn picture(
        &self,
        artifact: &LocalArtifact,
        version: &ViewerVersionRef,
        board: u32,
        crop: Option<PictureCrop>,
    ) -> Result<Option<DrawnPicture>> {
        let viewer_url = self
            .app
            .actions
            .served_viewer_url(&self.scope, &artifact.id);
        let target = crop.map(PictureTarget::Crop);
        let pictures = &self.app.pictures;
        pictures
            .picture(
                artifact,
                viewer_url,
                version,
                board,
                PictureFor::Copy,
                target.as_ref(),
                None,
            )
            .await
            .map_err(not_drawn)
    }

    async fn send(
        &self,
        design_session: DesignSession,
        drawing_folder: DrawingFolder,
        input: Value,
    ) -> Result<ArtifactSendResult> {
        let scope = DeliveryScope {
            project_id: self.scope.project_id.clone(),
            project_path: self.scope.place.project_path.clone(),
            task_id: self.scope.task_id.clone(),
            store: self.store.clone(),
            design_session,
            drawing_folder,
        };
        let deliveries = &self.app.deliveries;
        deliveries
            .send(scope, input, ArtifactNoteSender::Owner)
            .await
    }

    async fn publish(&self, ask: PublishAsk) -> Result<()> {
        let request = PublishRequest {
            project_id: self.scope.project_id.clone(),
            task_id: self.scope.task_id.clone(),
            artifact_id: ask.artifact_id,
            version: ask.version,
            store: self.store.clone(),
            build: ask.build,
            design_agent_session: ask.design_session,
        };
        self.app.publisher.publish(request).await
    }

    async fn build_publish(&self, files: PublishFiles) -> Result<PublishBuild> {
        let artifacts = &self.app.actions.artifacts;
        let drawings = artifacts.drawings(&self.scope.place, &files.run_folder)?;
        let input = PublishBuildInput {
            artifact: &files.artifact,
            version: files.version,
            store: &self.store,
            publishing: &*files.publishing,
            drawings: &*drawings,
            unfinished: files.unfinished.as_ref(),
        };
        let artifact_id = &files.artifact.id;
        let viewer_url = self.app.actions.served_viewer_url(&self.scope, artifact_id);
        self.app.builder.build(&input, viewer_url).await
    }
}

#[async_trait]
impl ArtifactWork for AppArtifacts {
    fn of_task(&self, project: &Project, task_id: &str) -> Result<Arc<dyn TaskArtifacts>> {
        let place = self.actions.artifacts.place_of(project);
        Ok(Arc::new(OpenTask {
            app: self.clone(),
            store: self.actions.artifacts.store(&place)?,
            index: Arc::new(ProjectArtifactIndex {
                databases: self.databases.clone(),
                project_id: project.id.clone(),
            }),
            scope: ArtifactScope {
                project_id: project.id.clone(),
                task_id: task_id.to_owned(),
                place,
            },
        }))
    }

    fn publishing(&self, project_id: &str, task_id: &str) -> Vec<PublishingNow> {
        self.publisher.publishing(project_id, task_id)
    }

    async fn png(&self, picture: &DrawnPicture) -> Result<Vec<u8>> {
        self.pngs.png(&picture.image, PicturePurpose::Copy).await
    }

    async fn original_from_path(
        &self,
        file_name: &str,
        source_path: &str,
        transfer: FileTransfer,
    ) -> Result<OriginalInput> {
        let (conversions, disk) = (&self.conversions, &self.disk);
        original_from_path(
            conversions,
            disk,
            Some(file_name),
            Some(source_path),
            transfer,
        )
        .await
    }

    async fn original_from_file(
        &self,
        file_name: &str,
        data_base64: &str,
    ) -> Result<OriginalInput> {
        original_from_file(&self.conversions, Some(file_name), Some(data_base64)).await
    }

    async fn original_from_link(&self, link: &LinkRequest) -> Result<LinkOriginal> {
        self.links.original_from_link(link).await
    }
}

#[async_trait]
impl TaskDesigner for Arc<DesignAgents> {
    fn publishing(&self, project_id: &str) -> Result<Option<Arc<dyn ArtifactPublishing>>> {
        DesignAgents::publishing(self, project_id)
    }

    async fn session_for(&self, project_id: &str, task_id: &str) -> Result<Option<String>> {
        // The original's default, which only names the start in the log.
        DesignAgents::session_for(self, project_id, task_id, DesignAgentStarter::View).await
    }

    fn warm(&self, project_id: &str, task_id: &str) -> Result<()> {
        DesignAgents::warm(self, project_id, task_id)
    }
}

impl fmt::Debug for AppArtifacts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppArtifacts")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
