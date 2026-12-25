//! Checks a project id a phone sent.

use kangentic_workflow_core::WorkflowError;
use kangentic_workflow_core::app::Projects;

/// A project this app has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownProject {
    pub project_id: String,
    pub project_path: String,
}

/// `resolveKnownProject`. An id nobody knows is `None`, and never reaches the code that opens a project's
/// database, because that makes one for any id.
///
/// # Errors
/// When the global database cannot be read.
pub fn resolve_known_project(
    projects: &dyn Projects,
    project_id: &str,
) -> Result<Option<KnownProject>, WorkflowError> {
    if project_id.is_empty() {
        return Ok(None);
    }
    let project = projects.get(project_id)?;
    Ok(project.map(|project| KnownProject {
        project_id: project.id,
        project_path: project.path,
    }))
}
