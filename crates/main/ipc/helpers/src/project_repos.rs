//! `project-repos.ts`: a project's tables, and its folder.

use std::fmt;
use std::rc::Rc;

use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AttachmentFiles, AttachmentRepository, AutomationRepository, AutomationRunRepository,
    BackgroundCallRepository, FailureLog, RepositoryError, SessionRepository, SwimlaneRepository,
    TaskLinkRepository, TaskMoveRepository, TaskRepository, WorkflowRepository,
};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases, Projects};
use rusqlite::Connection;

use crate::app::{Failure, OpenProject};

/// The projects of the app, and the databases their tables are in.
#[derive(Clone)]
pub struct ProjectRepos {
    pub open: Rc<dyn OpenProject>,
    pub projects: Rc<dyn Projects>,
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub failure_log: Rc<dyn FailureLog>,
    pub attachment_files: Rc<dyn AttachmentFiles>,
}

/// The tables of one project. It holds the project's database, so it is let go of before every `.await`.
pub struct Repos<'a> {
    database: Database,
    parts: &'a ProjectRepos,
}

/// `resolveProjectContext`: a project and its folder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectContext {
    pub project_id: Option<String>,
    pub project_path: Option<String>,
}

impl ProjectRepos {
    /// The project that is meant: the one given, and the open one without it.
    pub(crate) fn meant(&self, project_id: Option<&str>) -> Option<String> {
        let meant = project_id.map(str::to_owned).or_else(|| self.open.id());
        meant.filter(|id| !id.is_empty())
    }

    /// `getProjectRepos`
    ///
    /// # Errors
    /// A refusal when no project is meant. Otherwise why the database does not open.
    pub fn of(&self, project_id: Option<&str>) -> Result<Repos<'_>, Failure> {
        let project_id = self
            .meant(project_id)
            .ok_or_else(|| RefusalError::new("No project is currently open"))?;
        Ok(Repos {
            database: self.databases.get(&project_id)?,
            parts: self,
        })
    }

    /// The tables that the original keeps from before a wait. A project that was removed meanwhile has none, and
    /// [`ProjectRepos::of`] would make it a new database.
    ///
    /// # Errors
    /// When the project's database was closed since.
    pub(crate) fn kept(&self, project_id: &str) -> Result<Repos<'_>, Failure> {
        Ok(self
            .when_open(project_id)
            .ok_or(WorkflowError::DatabaseClosed)?)
    }

    /// The tables of a project whose database is open: `getOpenProjectDb`.
    pub(crate) fn when_open(&self, project_id: &str) -> Option<Repos<'_>> {
        Some(Repos {
            database: self.databases.open(project_id)?,
            parts: self,
        })
    }

    /// The rows of a project whose database is open, for `kangentic-transition-engine`. They never open it, as with
    /// [`ProjectRepos::kept`].
    #[must_use]
    pub fn rows(&self, project_id: &str) -> Rc<dyn ProjectRows> {
        Rc::new(RowsOf {
            repos: self.clone(),
            project_id: project_id.to_owned(),
        })
    }

    /// `resolveProjectContext`
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn context(&self, project_id: Option<&str>) -> Result<ProjectContext, Failure> {
        let Some(project_id) = self.meant(project_id) else {
            return Ok(ProjectContext::default());
        };
        let project_path = if self.open.id().as_ref() == Some(&project_id) {
            self.open.path()
        } else {
            self.projects.get(&project_id)?.map(|project| project.path)
        };
        Ok(ProjectContext {
            project_id: Some(project_id),
            project_path,
        })
    }
}

struct RowsOf {
    repos: ProjectRepos,
    project_id: String,
}

impl ProjectRows for RowsOf {
    fn with(
        &self,
        work: &mut dyn FnMut(&Connection, &dyn Stamps) -> Result<(), RepositoryError>,
    ) -> Result<(), RepositoryError> {
        let database = self.repos.databases.open(&self.project_id);
        let database = database.ok_or(WorkflowError::DatabaseClosed);
        let database = database.map_err(|error| RepositoryError::Failed(error.to_string()))?;
        work(&database, &*self.repos.stamps)
    }
}

impl Repos<'_> {
    /// For the tables that `getProjectRepos` has no repository for.
    pub(crate) fn database(&self) -> &Connection {
        &self.database
    }

    #[must_use]
    pub fn tasks(&self) -> TaskRepository<'_> {
        TaskRepository::new(&self.database, &*self.parts.stamps)
    }

    #[must_use]
    pub fn swimlanes(&self) -> SwimlaneRepository<'_> {
        SwimlaneRepository::new(&self.database, &*self.parts.stamps)
    }

    /// `new SessionRepository(getProjectDb(projectId))`
    #[must_use]
    pub fn sessions(&self) -> SessionRepository<'_> {
        SessionRepository::new(&self.database, &*self.parts.stamps)
    }

    #[must_use]
    pub fn automations(&self) -> AutomationRepository<'_> {
        AutomationRepository::new(
            &self.database,
            &*self.parts.stamps,
            &*self.parts.failure_log,
        )
    }

    #[must_use]
    pub fn automation_runs(&self) -> AutomationRunRepository<'_> {
        AutomationRunRepository::new(&self.database, &*self.parts.stamps)
    }

    #[must_use]
    pub fn attachments(&self) -> AttachmentRepository<'_> {
        AttachmentRepository::new(
            &self.database,
            &*self.parts.stamps,
            &*self.parts.attachment_files,
        )
    }

    #[must_use]
    pub fn task_moves(&self) -> TaskMoveRepository<'_> {
        TaskMoveRepository::new(&self.database)
    }

    #[must_use]
    pub fn workflows(&self) -> WorkflowRepository<'_> {
        WorkflowRepository::new(
            &self.database,
            &*self.parts.stamps,
            &*self.parts.failure_log,
        )
    }

    #[must_use]
    pub fn task_links(&self) -> TaskLinkRepository<'_> {
        TaskLinkRepository::new(&self.database, &*self.parts.stamps)
    }

    #[must_use]
    pub fn background_calls(&self) -> BackgroundCallRepository<'_> {
        BackgroundCallRepository::new(&self.database)
    }
}

impl fmt::Debug for ProjectRepos {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectRepos")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Repos<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Repos").finish_non_exhaustive()
    }
}
