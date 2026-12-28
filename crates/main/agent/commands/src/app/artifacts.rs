//! What the commands about artifacts and the design guide ask of the rest of the app.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_artifacts::actions::{ArtifactActions, ArtifactScope, OneOffFiles};
use kangentic_artifacts::artifacts::design_guide_source::{
    DesignGuideSource, DesignGuideSources, TerminalConversations,
};
use kangentic_artifacts::artifacts::design_guide_store::DesignGuideStore;
use kangentic_artifacts::builds::ArtifactBuilds;
use kangentic_artifacts::design_kit::KitLocks;
use kangentic_artifacts::error::ArtifactError;
use kangentic_artifacts::motion_steps::MotionStep;
use kangentic_artifacts::notes_relay::{NotesRelay, RelayOutcome, RelayedNotes};
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::picture::RgbaPicture;
use kangentic_artifacts::pictures::talk::PictureTarget;
use kangentic_artifacts::pictures::{
    ArtifactPictures, DrawError, DrawnPicture, LabeledFrame, PictureFor, PicturePngs,
    PicturePurpose, ShownPicture, motion_strip, shown_picture,
};
use kangentic_artifacts::server::artifact_server_key;
use kangentic_artifacts::service::TaskArtifactIndex;
use kangentic_design_serve::{DesignServes, ServedBuild};
use kangentic_remote_hosts::disk::Disk;
use kangentic_shared_types::{
    DesignGuideChange, LocalArtifact, Task, ValueLocation, ViewerVersionRef,
};

use crate::error::CommandError;

/// The saved artifacts of the app. The members that hold something are the ones the rest of the app uses.
#[derive(Clone)]
pub struct ArtifactTools {
    pub actions: Arc<ArtifactActions>,
    /// Which version each agent's turn is building.
    pub builds: Arc<ArtifactBuilds>,
    pub kit_locks: Arc<KitLocks>,
    pub conversions: Arc<FileConversions>,
    pub disk: Arc<dyn Disk>,
    /// The index on the tasks of the project.
    pub index: Arc<dyn TaskArtifactIndex>,
    pub pictures: Rc<dyn Pictures>,
    pub served_builds: Rc<dyn ServedBuilds>,
    pub notes_relay: Rc<dyn NoteRelay>,
}

/// What is drawn of a board.
#[derive(Debug, Clone, Copy)]
pub struct Shot<'a> {
    /// The board's place on the canvas, from 0.
    pub board: u32,
    pub target: Option<&'a PictureTarget>,
    pub steps: Option<&'a [MotionStep]>,
}

/// The pictures of artifacts.
pub trait Pictures {
    /// `artifactPicture`: a board of a saved version. `None` for what has no picture.
    ///
    /// # Errors
    /// When it was not drawn.
    fn saved<'a>(
        &'a self,
        scope: &'a ArtifactScope,
        artifact: &'a LocalArtifact,
        version: &'a ViewerVersionRef,
        shot: Shot<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<DrawnPicture>, DrawError>>;

    /// `withOneOffViewerUrl` and `draftPicture`: a board of files that no artifact holds.
    ///
    /// # Errors
    /// When it was not drawn.
    fn draft<'a>(
        &'a self,
        files: Arc<dyn OneOffFiles>,
        shot: Shot<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<DrawnPicture>, DrawError>>;

    /// `imagePng`
    ///
    /// # Errors
    /// When the PNG cannot be made.
    fn png<'a>(
        &'a self,
        picture: &'a Arc<RgbaPicture>,
        purpose: PicturePurpose,
    ) -> LocalBoxFuture<'a, Result<Vec<u8>, ArtifactError>>;

    /// `shownPicture`: the picture as an answer holds it. `png` is that of the whole picture.
    ///
    /// # Errors
    /// When it cannot be made smaller.
    fn shown<'a>(
        &'a self,
        picture: &'a Arc<RgbaPicture>,
        png: &'a [u8],
        over_link: bool,
    ) -> LocalBoxFuture<'a, Result<Option<ShownPicture>, ArtifactError>>;

    /// The same for `motionStrip`: the pictures of a motion check side by side.
    ///
    /// # Errors
    /// When it cannot be made.
    fn shown_strip<'a>(
        &'a self,
        frames: &'a [LabeledFrame],
        over_link: bool,
    ) -> LocalBoxFuture<'a, Result<Option<ShownPicture>, ArtifactError>>;

    /// `runningArtifactServer()?.forgetVersion`: the files of a version are others now.
    fn forget_version(&self, project_id: &str, task_id: &str, artifact_id: &str, version: u32);
}

/// Pictures of the artifact viewer.
#[derive(Clone)]
pub struct ViewerPictures {
    pub actions: Arc<ArtifactActions>,
    pub pictures: Arc<ArtifactPictures>,
    pub pngs: Arc<PicturePngs>,
}

impl Pictures for ViewerPictures {
    fn saved<'a>(
        &'a self,
        scope: &'a ArtifactScope,
        artifact: &'a LocalArtifact,
        version: &'a ViewerVersionRef,
        shot: Shot<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<DrawnPicture>, DrawError>> {
        let url = self.actions.served_viewer_url(scope, &artifact.id);
        let Shot {
            board,
            target,
            steps,
        } = shot;
        Box::pin(self.pictures.picture(
            artifact,
            url,
            version,
            board,
            PictureFor::Agent,
            target,
            steps,
        ))
    }

    fn draft<'a>(
        &'a self,
        files: Arc<dyn OneOffFiles>,
        shot: Shot<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<DrawnPicture>, DrawError>> {
        Box::pin(async move {
            let Shot {
                board,
                target,
                steps,
            } = shot;
            let draw = move |url| async move {
                let drawn = self
                    .pictures
                    .draft_picture(&url, board, target, steps)
                    .await;
                Ok(drawn)
            };
            self.actions.with_one_off_viewer_url(files, draw).await?
        })
    }

    fn png<'a>(
        &'a self,
        picture: &'a Arc<RgbaPicture>,
        purpose: PicturePurpose,
    ) -> LocalBoxFuture<'a, Result<Vec<u8>, ArtifactError>> {
        Box::pin(self.pngs.png(picture, purpose))
    }

    fn shown<'a>(
        &'a self,
        picture: &'a Arc<RgbaPicture>,
        png: &'a [u8],
        over_link: bool,
    ) -> LocalBoxFuture<'a, Result<Option<ShownPicture>, ArtifactError>> {
        let full = || async { Ok(png.to_vec()) };
        let sized =
            move |sized| async move { self.pngs.png(&sized, PicturePurpose::AgentSized).await };
        Box::pin(shown_picture(picture, full, over_link, sized))
    }

    fn shown_strip<'a>(
        &'a self,
        frames: &'a [LabeledFrame],
        over_link: bool,
    ) -> LocalBoxFuture<'a, Result<Option<ShownPicture>, ArtifactError>> {
        Box::pin(async move {
            let frames = frames.to_vec();
            let strip = tokio::task::spawn_blocking(move || motion_strip(&frames)).await;
            // A strip that cannot be made is left out, as one of no picture is.
            let Some(strip) = strip.ok().flatten().map(Arc::new) else {
                return Ok(None);
            };
            let full = || self.pngs.png(&strip, PicturePurpose::MotionStrip);
            let sized =
                move |sized| async move { self.pngs.png(&sized, PicturePurpose::AgentSized).await };
            shown_picture(&strip, full, over_link, sized).await
        })
    }

    fn forget_version(&self, project_id: &str, task_id: &str, artifact_id: &str, version: u32) {
        if let Some(server) = self.actions.servers.running() {
            server.forget_version(
                &artifact_server_key(project_id, task_id, artifact_id),
                version,
            );
        }
    }
}

/// The builds of the app that Kangentic serves, one for each task that draws.
pub trait ServedBuilds {
    /// `servedBuildFor`
    fn of_task(&self, task_id: &str) -> Option<ServedBuild>;

    /// `servedBuilds`: every one that did not fail.
    fn all(&self) -> Vec<ServedBuild>;

    /// `hasServeCommand`
    fn has_serve_command(&self, project_path: &str) -> bool;
}

impl ServedBuilds for DesignServes {
    fn of_task(&self, task_id: &str) -> Option<ServedBuild> {
        self.served_build_for(task_id)
    }

    fn all(&self) -> Vec<ServedBuild> {
        self.served_builds()
    }

    fn has_serve_command(&self, project_path: &str) -> bool {
        Self::has_serve_command(self, project_path)
    }
}

/// The way of an owner's notes to the Design agent of a task.
pub trait NoteRelay {
    /// `relayArtifactNotes`
    ///
    /// # Errors
    /// When the Design agent does not get them.
    fn relay<'a>(
        &'a self,
        project_id: &'a str,
        task: &'a Task,
        notes: RelayedNotes,
    ) -> LocalBoxFuture<'a, Result<RelayOutcome, ArtifactError>>;
}

impl NoteRelay for NotesRelay {
    fn relay<'a>(
        &'a self,
        project_id: &'a str,
        task: &'a Task,
        notes: RelayedNotes,
    ) -> LocalBoxFuture<'a, Result<RelayOutcome, ArtifactError>> {
        Box::pin(Self::relay(self, project_id, task, notes))
    }
}

/// A picture that was saved to a file: `DeliveredCapture`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveredPicture {
    /// The path where the agent works.
    pub file_path: String,
    pub location: ValueLocation,
    /// The file on this computer, when the agent works on another one.
    pub local_file_path: Option<String>,
    pub bytes: u64,
}

/// Where the pictures for the agent that calls go.
pub trait PictureFolder {
    /// `savePicture`
    ///
    /// # Errors
    /// When the file cannot be written. The agent reads the original's message when it did not reach the host, so
    /// that one has to be [`CommandError::Declined`]. An `ArtifactError` becomes one by itself.
    fn save(&self, png: Vec<u8>) -> LocalBoxFuture<'_, Result<DeliveredPicture, CommandError>>;
}

/// Makes a new list of the owner's changes from the one there is. It can say no.
pub type GuideEdit<'a> =
    &'a dyn Fn(&[DesignGuideChange]) -> Result<Vec<DesignGuideChange>, CommandError>;

/// The design guide in the app's settings.
pub trait DesignGuide {
    /// The owner's changes to it.
    fn changes(&self) -> Vec<DesignGuideChange>;

    /// `saveAgentGuideChange`: saves what `edit` makes of them, and shows the owner `summary`. Whether it reached
    /// the disk.
    ///
    /// # Errors
    /// What `edit` says. Nothing was saved or shown then.
    fn save(&self, summary: &str, edit: GuideEdit<'_>) -> Result<bool, CommandError>;

    /// `designGuideSourceOf`: who asked for a change in this conversation.
    fn source_of<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, DesignGuideSource>;
}

/// The guide, and the conversations of the Command Terminal that can change it.
pub struct SavedDesignGuide<Conversations> {
    pub store: Arc<DesignGuideStore>,
    pub sources: DesignGuideSources<Conversations>,
}

impl<Conversations: TerminalConversations> DesignGuide for SavedDesignGuide<Conversations> {
    fn changes(&self) -> Vec<DesignGuideChange> {
        self.store.stored()
    }

    fn save(&self, summary: &str, edit: GuideEdit<'_>) -> Result<bool, CommandError> {
        edit(&self.store.stored())?;
        // Settings can save an edit of its own right here, and it can leave no place for this one. What is there
        // stays then, and the agent hears why.
        let mut refusal = None;
        let is_saved = self
            .store
            .save_agent_change(summary, |current| match edit(&current) {
                Ok(changed) => changed,
                Err(error) => {
                    refusal = Some(error);
                    current
                }
            });
        refusal.map_or(Ok(is_saved), Err)
    }

    fn source_of<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, DesignGuideSource> {
        Box::pin(self.sources.source_of(session_id))
    }
}
