//! Checks a project id a phone sent.

use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Projects;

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

#[cfg(test)]
mod tests {
    use kangentic_shared_types::Project;

    use super::*;

    /// Any question about an empty id could make a database for it.
    struct NeverAsked;

    impl Projects for NeverAsked {
        fn list(&self) -> Result<Vec<Project>, WorkflowError> {
            unreachable!("nobody asks")
        }

        fn list_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
            unreachable!("nobody asks")
        }

        fn get(&self, _project_id: &str) -> Result<Option<Project>, WorkflowError> {
            unreachable!("nobody asks")
        }

        fn is_hidden(&self, _project_id: &str) -> Result<bool, WorkflowError> {
            unreachable!("nobody asks")
        }

        fn list_including_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
            unreachable!("nobody asks")
        }

        fn context_path(&self, _project_id: &str) -> Result<Option<String>, WorkflowError> {
            unreachable!("nobody asks")
        }
    }

    #[test]
    fn an_empty_project_id_from_a_phone_is_nobodys() {
        assert!(matches!(resolve_known_project(&NeverAsked, ""), Ok(None)));
    }
}
