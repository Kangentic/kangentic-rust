//! Adds the links an agent made, or that were found in its words, to its task.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::{
    OrUnknown, Task, TaskArtifact, TaskArtifactChanges, TaskArtifactInput, TaskArtifactSource, ipc,
};
use rusqlite::Connection;

use super::ArtifactError;
use super::domain_report::ArtifactDomainReports;
use super::outside::{Announcements, ProjectDatabases, Projects, Sessions};

/// `LinkArtifactsOptions`: the task is named, or found by the session.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkArtifacts {
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub artifacts: Vec<TaskArtifactInput>,
    pub source: TaskArtifactSource,
}

/// Whether a link of a session is the page one of the task's own artifacts is being published to:
/// `isArtifactPublishLink(sessionId, url)`.
pub type IsPublishLink = Box<dyn Fn(&str, &str) -> bool + Send + Sync>;

/// What a write left.
struct Linked {
    /// Read again after the write. A failure counts only once the board has heard of the write.
    task: Result<Option<Task>, ArtifactError>,
    task_id: String,
    added: Vec<TaskArtifact>,
}

/// Where a write goes, and what goes in.
struct Target {
    task_id: Option<String>,
    session_id: Option<String>,
    account_id: Option<String>,
    source: TaskArtifactSource,
}

impl Target {
    fn write(
        &self,
        connection: &Connection,
        offered: &[TaskArtifactInput],
    ) -> Result<Option<Linked>, ArtifactError> {
        let tasks = TaskRepository::new(connection, &SystemStamps);
        let by_session = || {
            let session_id = self.session_id.as_deref();
            let found = session_id.map(|session_id| tasks.get_by_session_id(session_id));
            Ok::<_, ArtifactError>(found.transpose()?.flatten().map(|task| task.id))
        };
        let task_id = match &self.task_id {
            Some(task_id) => Some(task_id.clone()),
            None => by_session()?,
        };
        let Some(task_id) = task_id.filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        let task = tasks.get_by_id(&task_id)?;
        let summaries = task
            .iter()
            .flat_map(|task| task.local_artifacts.iter().flatten());
        let local_pages: HashSet<&str> = summaries
            .filter_map(|summary| Some(summary.published.as_ref()?.url.as_str()))
            .collect();
        let mut kept: Vec<TaskArtifactInput> = offered
            .iter()
            .filter(|artifact| !local_pages.contains(artifact.url.as_str()))
            .cloned()
            .collect();
        if kept.is_empty() {
            return Ok(None);
        }
        if let Some(account_id) = &self.account_id {
            for artifact in &mut kept {
                artifact.account_id = Some(account_id.clone());
            }
        }
        let changes = TaskArtifactChanges {
            add: Some(kept),
            source: Some(OrUnknown::Known(self.source)),
            remove: None,
            rename: None,
        };
        let result = tasks.apply_artifact_changes(&task_id, &changes)?;
        let Some(result) = result.filter(|result| result.changed) else {
            return Ok(None);
        };
        Ok(Some(Linked {
            task: tasks.get_by_id(&task_id).map_err(Into::into),
            task_id,
            added: result.added,
        }))
    }
}

/// What [`ArtifactLinks`] is made of.
pub struct ArtifactLinksParts {
    pub databases: Arc<dyn ProjectDatabases>,
    pub projects: Arc<dyn Projects>,
    pub sessions: Arc<dyn Sessions>,
    pub announcements: Arc<dyn Announcements>,
    pub domain_reports: Arc<ArtifactDomainReports>,
    pub is_publish_link: IsPublishLink,
    pub reports: Arc<dyn ErrorReports>,
}

pub struct ArtifactLinks {
    parts: ArtifactLinksParts,
    reporter: ChokepointReporter,
}

impl ArtifactLinks {
    #[must_use]
    pub fn new(parts: ArtifactLinksParts) -> Self {
        let reporter = ChokepointReporter::new("artifact_link", Arc::clone(&parts.reports));
        Self { parts, reporter }
    }

    /// `linkArtifacts(context, options)`: the task as it is now, or `None` when nothing was added.
    ///
    /// # Errors
    ///
    /// When the task cannot be read or written. A database that does not open is reported instead, and
    /// answers `None`.
    pub fn link(&self, options: LinkArtifacts) -> Result<Option<Task>, ArtifactError> {
        let LinkArtifacts {
            task_id,
            session_id,
            project_id,
            mut artifacts,
            source,
        } = options;
        let sessions = &self.parts.sessions;
        let session_id = session_id.filter(|id| !id.is_empty());
        let session = session_id.as_deref();
        if let Some(session_id) = session {
            artifacts.retain(|artifact| !(self.parts.is_publish_link)(session_id, &artifact.url));
        }
        if artifacts.is_empty() {
            return Ok(None);
        }
        let row = session.and_then(|id| sessions.get(id));
        let designed_task = session.and_then(|id| sessions.design_agent_for(id));
        let is_transient = row.as_ref().is_some_and(|row| row.transient == Some(true));
        if is_transient && designed_task.as_deref().unwrap_or_default().is_empty() {
            return Ok(None);
        }
        let project_id = project_id
            .or_else(|| sessions.project_id(session?))
            .or_else(|| self.parts.projects.current());
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        let is_publish = source == TaskArtifactSource::Publish;
        let account_id = row.and_then(|row| row.account_id);
        let target = Target {
            task_id: task_id
                .or(designed_task)
                .or_else(|| sessions.task_id(session?)),
            account_id: account_id.filter(|id| is_publish && !id.is_empty()),
            session_id,
            source,
        };
        let mut written = Ok(None);
        let opened = self
            .parts
            .databases
            .with_existing(&project_id, &mut |connection| {
                written = target.write(connection, &artifacts);
            });
        if let Err(error) = opened {
            let details = ChokepointDetails {
                tags: [("link_source".to_owned(), source.as_str().to_owned())].into(),
                ..ChokepointDetails::default()
            };
            self.reporter.report(&error.caught(), details);
            return Ok(None);
        }
        let Some(linked) = written? else {
            return Ok(None);
        };
        let added = linked.added.iter().map(|artifact| artifact.url.as_str());
        self.parts.domain_reports.report(added, source);
        self.announce_changed(&project_id, &linked.task_id);
        linked.task
    }

    /// `announceArtifactsChanged(context, projectId, taskId)`: the board reads the task again.
    pub fn announce_changed(&self, project_id: &str, task_id: &str) {
        let announcements = &self.parts.announcements;
        announcements.send_to_renderer(ipc::TASK_PR_LINK_CHANGED, &[project_id.into()]);
        announcements.board_changed(BoardChanged {
            project_id: project_id.to_owned(),
            change: BoardChange::TaskUpdated,
            ids: vec![task_id.to_owned()],
        });
    }
}
