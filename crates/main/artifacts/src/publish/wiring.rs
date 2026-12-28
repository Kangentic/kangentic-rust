//! Connects the publisher to the app: `registerArtifactPublishing(context)`.
//!
//! Whoever starts the app passes on what the sessions say: `artifact-links` to
//! [`on_links`](super::publisher::ArtifactPublisher::on_links), `artifact-publish-no-link` to
//! [`on_publish_without_link`](super::publisher::ArtifactPublisher::on_publish_without_link),
//! `transient-turn-ended` to [`on_turn_ended`](super::publisher::ArtifactPublisher::on_turn_ended), and both `exit`,
//! with `agentDiedUnasked`, and `session-removed`, with false, to
//! [`on_session_gone`](super::publisher::ArtifactPublisher::on_session_gone). The Design agent's session is
//! transient, so `turn-ended` never names it.

use std::sync::Arc;

use crate::artifacts::design_agent_prompt::DesignAgentBriefs;
use crate::artifacts::domain_report::MessageReports;
use crate::artifacts::outside::{ProjectDatabases, Sessions};
use async_trait::async_trait;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_content::artifacts::local_artifacts::publish_button_key;
use kangentic_shared_types::{
    ArtifactPublishEndedEvent, ArtifactPublishFailure, LocalArtifactPublished,
    LocalArtifactsChangedEvent, Number, OrUnknown, ipc,
};

use super::buttons::PublishButtonsShown;
use super::publisher::{BoundPublish, PublishHost};
use super::report::{PublishReports, PublishToolOutcome};
use crate::error::{ArtifactError, Result, refused};
use crate::outside::{
    AgentPaste, AgentTerminals, Machine, ProjectArtifactIndex, ViewWindows, in_project,
    paste_failed,
};
use crate::service::{LocalArtifacts, TaskArtifactIndex};

/// Says that a task's artifacts changed, by its project and its id: `ArtifactLinks::announce_changed`. The links ask
/// the publisher in turn whether a link is its own.
pub type AnnounceTask = Box<dyn Fn(&str, &str) + Send + Sync>;

/// The parts of the app that a Publish uses.
pub struct AppPublishParts {
    pub sessions: Arc<dyn Sessions>,
    pub databases: Arc<dyn ProjectDatabases>,
    pub terminals: Arc<dyn AgentTerminals>,
    pub windows: Arc<dyn ViewWindows>,
    /// The one the windows report to.
    pub buttons: Arc<PublishButtonsShown>,
    pub briefs: Arc<DesignAgentBriefs>,
    pub artifacts: LocalArtifacts,
    pub announce: AnnounceTask,
    pub machine: Machine,
    pub reports: Arc<dyn ErrorReports>,
    pub messages: Arc<dyn MessageReports>,
}

/// A Publish in the running app.
pub struct AppPublishHost {
    parts: AppPublishParts,
    reporter: ChokepointReporter,
    no_link: PublishReports,
}

impl AppPublishHost {
    #[must_use]
    pub fn new(parts: AppPublishParts) -> Self {
        Self {
            reporter: ChokepointReporter::new("artifact_publish", Arc::clone(&parts.reports)),
            no_link: PublishReports::new(Arc::clone(&parts.messages)),
            parts,
        }
    }
}

#[async_trait]
impl PublishHost for AppPublishHost {
    fn now_ms(&self) -> i64 {
        self.parts.machine.now_ms()
    }

    async fn submit(&self, session_id: &str, message: String) -> Result<()> {
        let paste = AgentPaste {
            session_id: session_id.to_owned(),
            text: message,
            source: "artifact-publish",
            is_from_person: false,
            on_entered: None,
        };
        self.parts
            .terminals
            .paste(paste)
            .await
            .map_err(paste_failed)
    }

    fn brief_for(&self, session_id: &str) -> &'static str {
        self.parts.briefs.brief(session_id)
    }

    fn briefed(&self, session_id: &str) {
        self.parts.briefs.forget(session_id);
    }

    fn account_of(&self, session_id: &str) -> Option<String> {
        self.parts.sessions.get(session_id)?.account_id
    }

    fn task_title_of(&self, project_id: &str, task_id: &str) -> Result<Option<String>> {
        let task = in_project(&*self.parts.databases, project_id, |connection| {
            Ok(TaskRepository::new(connection, &SystemStamps).get_by_id(task_id)?)
        })?;
        Ok(task.map(|task| task.title))
    }

    fn button_shown(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> bool {
        let key = publish_button_key(project_id, task_id, artifact_id, version);
        let windows = self.parts.buttons.windows_showing(&key);
        windows
            .into_iter()
            .any(|window_id| self.parts.windows.is_on_screen(window_id))
    }

    async fn bind(&self, publish: BoundPublish) -> Result<()> {
        let BoundPublish {
            project_id,
            task_id,
            artifact_id,
            version,
            store,
            url,
            form,
            files,
            account_id,
        } = publish;
        let published = LocalArtifactPublished {
            url,
            version,
            form: Some(OrUnknown::Known(form)),
            files: Some(files),
            account_id: account_id.filter(|id| !id.is_empty()),
            published_at: self.parts.machine.now(),
        };
        let artifact = store
            .set_published(&task_id, &artifact_id, published)
            .await?;
        if artifact.is_none() {
            return refused("That artifact is gone.");
        }
        let tasks: Arc<dyn TaskArtifactIndex> = Arc::new(ProjectArtifactIndex {
            databases: Arc::clone(&self.parts.databases),
            project_id: project_id.clone(),
        });
        let artifacts = &self.parts.artifacts;
        let refreshed = artifacts.refresh_index(&store, &tasks, &task_id).await?;
        if refreshed.changed {
            (self.parts.announce)(&project_id, &task_id);
        }
        artifacts.changed().emit(&LocalArtifactsChangedEvent {
            project_id,
            task_id,
            artifact_id: Some(artifact_id),
            version: None,
            closes: None,
            opens: None,
            shows: None,
        });
        Ok(())
    }

    fn ended(&self, event: ArtifactPublishEndedEvent) {
        match serde_json::to_value(event) {
            Ok(event) => self
                .parts
                .windows
                .broadcast(ipc::ARTIFACTS_PUBLISH_ENDED, event),
            Err(error) => self.report(&crate::error::failed(&error.to_string()), "ended"),
        }
    }

    fn report(&self, error: &ArtifactError, stage: &str) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.reporter.report(&error.caught(), details);
    }

    fn report_no_link(
        &self,
        session_id: &str,
        failure: ArtifactPublishFailure,
        publish_tool: PublishToolOutcome,
    ) {
        let agent = self.parts.sessions.agent_name(session_id);
        let agent = agent.as_deref().unwrap_or("unknown");
        self.no_link.without_link(failure, agent, publish_tool);
    }
}
