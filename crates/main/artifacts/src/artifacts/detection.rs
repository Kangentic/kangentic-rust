//! Finds the links to artifacts in what an agent published, said or printed.
//!
//! The app calls an [`ArtifactDetection`] for each event of its sessions. The original's
//! `registerArtifactDetection` also starts `registerArtifactPublishing` and `registerArtifactAnswerTurns`,
//! which belong to the artifact store. The app starts those itself.

use std::sync::Arc;

use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_shared_content::artifacts::platforms::{
    ArtifactDetection as PlatformDetection, artifact_platform_of, find_named_artifact_links,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::expose_hyperlink_targets;
use kangentic_shared_types::{Task, TaskArtifactInput, TaskArtifactSource};
use serde::Deserialize;

use super::linking::{ArtifactLinks, LinkArtifacts};
use super::outside::Agents;
use kangentic_app_traits::{PartError, Sessions};

/// The links of one publish.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PublishedArtifactLinks {
    pub urls: Vec<String>,
    pub title: Option<String>,
    pub source: TaskArtifactSource,
}

/// How much of a terminal is read when a turn ends.
const TERMINAL_SCAN_TAIL_CHARACTERS: usize = 256 * 1024;

/// `publishedArtifacts(published)`: the links to a site that keeps artifacts. The title is the name of the
/// link when there is only one.
#[must_use]
pub fn published_artifacts(urls: &[String], title: Option<&str>) -> Vec<TaskArtifactInput> {
    let is_recognised = |url: &&String| {
        artifact_platform_of(url)
            .is_some_and(|platform| platform.detection != PlatformDetection::Manual)
    };
    let recognised: Vec<&String> = urls.iter().filter(is_recognised).collect();
    let name = title.filter(|_| recognised.len() == 1);
    let input = |url: &String| TaskArtifactInput {
        url: url.clone(),
        name: Some(name.map(str::to_owned)),
        name_from: None,
        account_id: None,
    };
    recognised.into_iter().map(input).collect()
}

/// Links what it finds, and never fails the event it follows.
pub struct ArtifactDetection {
    links: Arc<ArtifactLinks>,
    sessions: Arc<dyn Sessions>,
    agents: Arc<dyn Agents>,
    reporter: ChokepointReporter,
}

impl ArtifactDetection {
    #[must_use]
    pub fn new(
        links: Arc<ArtifactLinks>,
        sessions: Arc<dyn Sessions>,
        agents: Arc<dyn Agents>,
        reports: Arc<dyn ErrorReports>,
    ) -> Self {
        Self {
            links,
            sessions,
            agents,
            reporter: ChokepointReporter::new("artifact_detection", reports),
        }
    }

    fn guarded(&self, label: &str, linked: Result<Option<Task>, PartError>) {
        let Err(error) = linked else { return };
        tracing::error!("[artifacts] {label} failed: {error}");
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), "detect".to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.reporter.report(&error.caught(), details);
    }

    /// `artifact-links` of the session manager: an agent published a page.
    pub fn published(&self, session_id: &str, published: &PublishedArtifactLinks) {
        let linked = self.links.link(LinkArtifacts {
            task_id: None,
            session_id: Some(session_id.to_owned()),
            project_id: None,
            artifacts: published_artifacts(&published.urls, published.title.as_deref()),
            source: published.source,
        });
        self.guarded("linking a published artifact", linked);
    }

    /// `artifact-links` of the message trail: an agent named links in a message.
    pub fn named_in_message(
        &self,
        session_id: &str,
        links: Vec<TaskArtifactInput>,
        project_id: &str,
    ) {
        let linked = self.links.link(LinkArtifacts {
            task_id: None,
            session_id: Some(session_id.to_owned()),
            project_id: Some(project_id.to_owned()),
            artifacts: links,
            source: TaskArtifactSource::Detected,
        });
        self.guarded("linking an artifact from a message", linked);
    }

    /// `turn-ended`: reads the terminal of an agent whose messages the app cannot read from a file.
    pub async fn turn_ended(&self, session_id: &str, task_id: &str, project_id: &str) {
        let session = self.sessions.get(session_id);
        if session.is_none_or(|session| session.transient == Some(true)) {
            return;
        }
        let agent = self.sessions.agent_name(session_id).unwrap_or_default();
        let agent = self.agents.get(&agent);
        if agent.is_none_or(|agent| agent.reads_transcripts()) {
            return;
        }
        let scrollback = self
            .sessions
            .raw_scrollback(session_id, Some(TERMINAL_SCAN_TAIL_CHARACTERS));
        // Kept from the original: output that cannot be read is no failure.
        let Ok(scrollback) = scrollback.await else {
            return;
        };
        let text =
            expose_hyperlink_targets(js::last_units(&scrollback, TERMINAL_SCAN_TAIL_CHARACTERS));
        let linked = self.links.link(LinkArtifacts {
            task_id: Some(task_id.to_owned()),
            session_id: None,
            project_id: Some(project_id.to_owned()),
            artifacts: find_named_artifact_links(&text, false),
            source: TaskArtifactSource::Detected,
        });
        self.guarded("linking an artifact from the terminal", linked);
    }
}
