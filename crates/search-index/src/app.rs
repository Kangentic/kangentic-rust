//! What this crate asks of the app around it (`IpcContext`).

use std::path::Path;
use std::sync::Arc;

use kangentic_agent_common::files::Files;
use kangentic_app_config::config::{ConfigManager, app_config};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AppConfig, Project};

/// What went wrong in a part of the app, as the original would catch it.
pub type Caught = Box<CaughtError>;

/// The settings.
pub trait SearchSettings: Send + Sync {
    /// The app's own.
    fn app(&self) -> AppConfig;
    /// Those that count for the project in this folder.
    fn of_project(&self, project_path: &str) -> AppConfig;
}

impl SearchSettings for ConfigManager {
    fn app(&self) -> AppConfig {
        app_config(&self.load())
    }

    fn of_project(&self, project_path: &str) -> AppConfig {
        app_config(&self.effective_config(Some(Path::new(project_path))))
    }
}

/// The projects the app knows (`projectRepo`), and the one that is open (`currentProjectId`).
pub trait KnownProjects: Send + Sync {
    /// # Errors
    /// When the app's database cannot be read.
    fn list(&self) -> Result<Vec<Project>, Caught>;

    /// # Errors
    /// When the app's database cannot be read.
    fn get(&self, project_id: &str) -> Result<Option<Project>, Caught>;

    fn open_project_id(&self) -> Option<String>;
}

/// `fs.existsSync(path)`, off the threads that run tasks. False also when the runtime ends first.
pub(crate) async fn path_exists(files: &Arc<dyn Files>, path: String) -> bool {
    let files = Arc::clone(files);
    let look = tokio::task::spawn_blocking(move || files.exists(&path));
    look.await.unwrap_or(false)
}
