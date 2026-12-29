//! The disk, the databases and the main window, as the browser's parts see them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::renderer_classification::BROWSER_GUEST_RENDERER_NAME;
use kangentic_browser_pane::{PopupRequest, ProcessFailure};
use kangentic_browser_pane_link::window_of_page;
use kangentic_browser_sessions::annotation_drafts::AnnotationDrafts;
use kangentic_browser_sessions::downloads::DownloadDisk;
use kangentic_browser_sessions::jar_sweep::{JarOwners, read_task_ids};
use kangentic_browser_sessions::pane_pages::{HiddenPageHost, HiddenPlace};
use kangentic_browser_sessions::state_files::StateFiles;
use kangentic_ipc_handlers::main_thread::MainThread;
use kangentic_ipc_helpers::app::Failure;
use kangentic_ipc_helpers::task_cleanup::outside::DraftRemoval;
use kangentic_startup::files::{JsonFiles, WriteOptions};
use serde_json::Value;

use super::popups::Popups;
use crate::core::pushes::Pushes;
use crate::core::shared::AppProjects;
use crate::core::window_link::WindowLink;

/// The small files of the browser in a project's folder.
pub struct BrowserFiles(pub Arc<JsonFiles>);

impl StateFiles for BrowserFiles {
    fn read(&self, file: &Path) -> Option<String> {
        std::fs::read_to_string(file).ok()
    }

    fn write_json(&self, file: &Path, value: &Value, source: &'static str) {
        // It says itself what goes wrong.
        self.0.write(file, value, source, WriteOptions::default());
    }
}

/// The unsent annotations of the panes, for a task that goes. The panes keep them, so that a pane's late save finds
/// that the task has gone.
pub struct DraftsOfPanes(pub Arc<AnnotationDrafts>);

impl DraftRemoval for DraftsOfPanes {
    fn discard(
        &self,
        project_path: &str,
        task_id: &str,
        retire: bool,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        DraftRemoval::discard(&*self.0, project_path, task_id, retire)
    }
}

/// The user's Downloads folder.
pub struct Downloads;

impl DownloadDisk for Downloads {
    fn downloads_folder(&self) -> Option<PathBuf> {
        dirs::download_dir()
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }
}

/// Which projects and tasks still have browser data. It has no part of the desk, because it is asked on another thread.
pub struct OwnersOfJars(pub AppProjects);

impl JarOwners for OwnersOfJars {
    fn projects(&self) -> Result<Vec<String>, String> {
        let projects = self.0.rows(|projects| projects.list_including_hidden());
        let projects = projects.map_err(|error| error.to_string())?;
        Ok(projects.into_iter().map(|project| project.id).collect())
    }

    fn task_ids(&self, project: &str) -> Option<Vec<String>> {
        read_task_ids(&self.0.databases.paths().project_database(project))
    }
}

/// Hidden pages are hidden panes of the main window.
pub struct HiddenInMain {
    pub link: WindowLink,
    pub pushes: Pushes,
    pub popups: OnceLock<MainThread<Popups>>,
}

impl HiddenPageHost for HiddenInMain {
    fn place(&self) -> Option<HiddenPlace> {
        let standing = self.link.standing(None)?;
        Some(HiddenPlace {
            window: window_of_page(None),
            scale_factor: standing.scale,
        })
    }

    fn popup(&self, request: PopupRequest) {
        if let Some(popups) = self.popups.get() {
            popups.tell(move |popups| popups.open_outside(request.url.clone()));
        }
    }

    fn page_failed(&self, failure: &ProcessFailure, url: &str) {
        self.pushes
            .page_failed(BROWSER_GUEST_RENDERER_NAME, failure, url);
    }
}
