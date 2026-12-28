//! The owner's words about a saved version, which the task's own agent hands on with `kangentic_artifact_notes`.
//! They go the way the Artifacts view sends notes. The tool itself decides who may hand them on.

use std::sync::Arc;

use crate::artifacts::design_agent::send::DesignAgentGateway;
use crate::artifacts::design_agent::{DesignAgentStarter, DesignAgents};
use crate::artifacts::drawing_folder::drawing_folder_for;
use crate::artifacts::outside::{ProjectDatabases, Projects};
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_types::{ArtifactNoteSender, Number, Task};
use serde_json::json;

use crate::delivery::{ArtifactDeliveries, DeliveryScope};
use crate::error::{ArtifactError, Result, refused};
use crate::outside::in_project;
use crate::service::LocalArtifacts;

/// The owner's words, as one note on one version.
#[derive(Debug, Clone, PartialEq)]
pub struct RelayedNotes {
    pub artifact_id: String,
    pub version: Number,
    pub notes: String,
}

/// Whether the Design agent has the words now, or gets them once it has started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayOutcome {
    Sent,
    Starting,
}

/// The Design agent of a task, as a relay reaches it.
pub trait RelayDesigner: Send + Sync {
    /// `gateway.refusal(projectId, taskId)`: why it cannot take a message now, in words for the agent.
    ///
    /// # Errors
    /// When the project or the task cannot be read.
    fn refusal(&self, project_id: &str, task_id: &str) -> Result<Option<String>>;

    /// `gateway.isUp(taskId)`
    fn is_up(&self, task_id: &str) -> bool;

    /// `designAgentSessionFor(context, projectId, taskId, 'send')`
    fn session(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> BoxFuture<'static, Result<Option<String>>>;
}

/// The Design agents of the running app.
pub struct AppDesigner {
    pub agents: Arc<DesignAgents>,
    pub gateway: DesignAgentGateway,
}

impl RelayDesigner for AppDesigner {
    fn refusal(&self, project_id: &str, task_id: &str) -> Result<Option<String>> {
        let refusal = self.gateway.refusal(project_id, task_id)?;
        Ok(refusal.map(|refusal| refusal.to_string()))
    }

    fn is_up(&self, task_id: &str) -> bool {
        self.gateway.is_up(task_id)
    }

    fn session(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        let agents = Arc::clone(&self.agents);
        let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
        async move {
            let session = agents.session_for(&project_id, &task_id, DesignAgentStarter::Send);
            session.await
        }
        .boxed()
    }
}

/// Hands the owner's words on to Design agents.
pub struct NotesRelay {
    pub designer: Arc<dyn RelayDesigner>,
    pub projects: Arc<dyn Projects>,
    pub databases: Arc<dyn ProjectDatabases>,
    pub artifacts: LocalArtifacts,
    pub deliveries: Arc<ArtifactDeliveries>,
    pub reporter: Arc<ChokepointReporter>,
}

/// `artifactNotesRelayReporter`: the app makes one, because it reports a failure that repeats only once.
#[must_use]
pub fn relay_reporter(reports: Arc<dyn ErrorReports>) -> Arc<ChokepointReporter> {
    Arc::new(ChokepointReporter::new("artifact_notes_relay", reports))
}

impl NotesRelay {
    /// `relayArtifactNotes(context, projectId, task, input)`. A Design agent that is not up is started, and the note
    /// goes once it takes input, so the agent that asks does not wait for the start.
    ///
    /// # Errors
    /// When the Design agent cannot take it, or one that is up did not.
    pub async fn relay(
        &self,
        project_id: &str,
        task: &Task,
        input: RelayedNotes,
    ) -> Result<RelayOutcome> {
        if let Some(refusal) = self.designer.refusal(project_id, &task.id)? {
            return Err(ArtifactError::Refused(refusal));
        }
        let Some(project) = self.projects.get(project_id)? else {
            return refused("That project is no longer open.");
        };
        let place = self.artifacts.place_of(&project);
        let scope = DeliveryScope {
            project_id: project_id.to_owned(),
            project_path: project.path.clone(),
            task_id: task.id.clone(),
            store: self.artifacts.store(&place)?,
            design_session: {
                let designer = Arc::clone(&self.designer);
                let (project_id, task_id) = (project_id.to_owned(), task.id.clone());
                Box::new(move || designer.session(&project_id, &task_id))
            },
            drawing_folder: {
                let databases = Arc::clone(&self.databases);
                let platform = self.artifacts.platform();
                let (project_id, task_id) = (project_id.to_owned(), task.id.clone());
                Box::new(move || {
                    let task = in_project(&*databases, &project_id, |connection| {
                        Ok(TaskRepository::new(connection, &SystemStamps).get_by_id(&task_id)?)
                    })?;
                    Ok(task.map(|task| {
                        drawing_folder_for(
                            platform,
                            &task.id,
                            task.worktree_path.as_deref(),
                            &project.path,
                        )
                    }))
                })
            },
        };
        let message = json!({
            "kind": "notes",
            "artifactId": input.artifact_id,
            "version": input.version,
            "notes": [{ "number": 1, "board": null, "text": input.notes }],
        });
        let sending = self
            .deliveries
            .send(scope, message, ArtifactNoteSender::TaskAgent);
        if self.designer.is_up(&task.id) {
            sending.await?;
            return Ok(RelayOutcome::Sent);
        }
        let reporter = Arc::clone(&self.reporter);
        let display_id = task.display_id;
        tokio::spawn(async move {
            // The agent was told that the Design agent starts. A start that fails takes the notes back, and the
            // owner sees no new version.
            if let Err(error) = sending.await {
                let details = ChokepointDetails {
                    tags: [("stage".to_owned(), "deliver_after_start".to_owned())].into(),
                    ..ChokepointDetails::default()
                };
                reporter.report(&error.caught(), details);
                tracing::warn!(task = %display_id, "relayed notes were not delivered");
            }
        });
        Ok(RelayOutcome::Starting)
    }
}
