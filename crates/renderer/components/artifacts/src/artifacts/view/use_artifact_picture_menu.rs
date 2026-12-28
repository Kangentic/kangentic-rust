//! The right-click menu that copies a board as an image.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Number, ViewerRect, ViewerVersionRef};
use kangentic_ui_stores::Running;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::messages::CopyPicture;

/// A board of a version, or a part of one: what goes on the clipboard.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactPictureTarget {
    pub artifact_id: String,
    pub version: ViewerVersionRef,
    pub board: Number,
    /// The part to copy, when it is not the whole board.
    pub crop: Option<ViewerRect>,
    /// The artifact and its version for the toast, translated.
    pub label: String,
}

/// Where the menu is, and what it copies.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactPictureMenuState {
    pub x: f64,
    pub y: f64,
    pub target: ArtifactPictureTarget,
}

/// Copies the picture. Nobody sees the clipboard change, so a toast says it.
pub fn copy_artifact_picture(
    app: &ArtifactsApp,
    project_id: &str,
    task_id: &str,
    target: ArtifactPictureTarget,
) -> Running<()> {
    let failure_title = t!("Couldn't copy image");
    let copied = app.ask(CopyPicture {
        task_id: task_id.to_owned(),
        artifact_id: target.artifact_id,
        project_id: project_id.to_owned(),
        version: target.version,
        board: target.board,
        crop: target.crop,
    });
    let (this, label) = (app.clone(), target.label);
    app.start(async move {
        let toast = match copied.await {
            Ok(true) => NewToast::timed(ToastVariant::Info, t!("Image copied"), label),
            Ok(false) => NewToast::timed(
                ToastVariant::Warning,
                failure_title,
                t!("The page did not finish drawing."),
            ),
            Err(error) => {
                this.toast_failure(ToastVariant::Warning, failure_title, &error);
                return;
            }
        };
        this.toasts.add_toast(toast);
    })
}

/// The menu of one task's artifacts.
#[derive(Clone, PartialEq)]
pub struct ArtifactPictureMenuHandle {
    app: ArtifactsApp,
    project_id: String,
    task_id: String,
    menu: Signal<Option<ArtifactPictureMenuState>>,
}

impl ArtifactPictureMenuHandle {
    /// The open menu.
    #[must_use]
    pub fn menu(&self) -> Option<ArtifactPictureMenuState> {
        self.menu.read().clone()
    }

    pub fn open(&self, x: f64, y: f64, target: ArtifactPictureTarget) {
        let mut menu = self.menu;
        menu.set(Some(ArtifactPictureMenuState { x, y, target }));
    }

    pub fn close(&self) {
        let mut menu = self.menu;
        menu.set(None);
    }

    pub fn copy(&self) {
        let mut menu = self.menu;
        let open = menu.write().take();
        if let Some(open) = open {
            drop(copy_artifact_picture(
                &self.app,
                &self.project_id,
                &self.task_id,
                open.target,
            ));
        }
    }
}

#[must_use]
pub fn use_artifact_picture_menu(project_id: &str, task_id: &str) -> ArtifactPictureMenuHandle {
    ArtifactPictureMenuHandle {
        app: use_artifacts_app(),
        project_id: project_id.to_owned(),
        task_id: task_id.to_owned(),
        menu: use_signal(|| None),
    }
}
