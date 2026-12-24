//! The app's databases, for the tools that add projects and fill boards.

use std::sync::Arc;

use kangentic_app_config::databases::Databases;
use kangentic_database::Stamps;
use kangentic_db_repositories::{DevPortListeners, FailureLog, ProjectRepository, ProjectRoots};

/// The parts of `IpcContext` that reach the databases. Every call blocks.
#[derive(Clone)]
pub struct AppData {
    pub databases: Arc<Databases>,
    pub stamps: Arc<dyn Stamps + Send + Sync>,
    pub dev_ports: Arc<DevPortListeners>,
    pub roots: Arc<dyn ProjectRoots + Send + Sync>,
    pub log: Arc<dyn FailureLog + Send + Sync>,
}

impl AppData {
    /// `context.projectRepo`
    pub fn with_projects<T>(&self, act: impl FnOnce(&ProjectRepository<'_>) -> T) -> T {
        let database = self.databases.global_when_needed();
        act(&ProjectRepository::new(
            &database,
            &*self.stamps,
            &self.dev_ports,
            &*self.roots,
            &*self.log,
        ))
    }
}
