//! The one report that a failed Publish sends. Nobody can test here what an agent's publish tool answers, so a change
//! to it shows in these reports first. They name no link, no title and no text of the agent's.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_diagnostics::artifacts::domain_report::MessageReports;
use kangentic_shared_types::ArtifactPublishFailure;

use crate::lock;

/// What the session's publish tool did while the Publish waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PublishToolOutcome {
    /// It ran a publish, and its result had no link.
    NoLink,
    /// Its result had links, and none to a platform the app knows.
    UnrecognisedLink,
    /// It made a page, and did not upload all of it.
    Unfinished,
    /// No result of a publish came.
    NotSeen,
}

impl PublishToolOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoLink => "no_link",
            Self::UnrecognisedLink => "unrecognised_link",
            Self::Unfinished => "unfinished",
            Self::NotSeen => "not_seen",
        }
    }
}

/// Reports each kind of failure once in a run.
pub struct PublishReports {
    reports: Arc<dyn MessageReports>,
    sent: Mutex<HashSet<[String; 3]>>,
}

impl PublishReports {
    #[must_use]
    pub fn new(reports: Arc<dyn MessageReports>) -> Self {
        Self {
            reports,
            sent: Mutex::default(),
        }
    }

    /// `reportPublishWithoutLink(report)`. `agent` is the name of the adapter, or `unknown` once the session is
    /// gone. One that did not go out is tried again.
    pub fn without_link(
        &self,
        failure: ArtifactPublishFailure,
        agent: &str,
        publish_tool: PublishToolOutcome,
    ) {
        let kind = [failure.as_str(), agent, publish_tool.as_str()].map(str::to_owned);
        if lock(&self.sent).contains(&kind) {
            return;
        }
        let names = ["publish_failure", "agent", "publish_tool"].map(str::to_owned);
        let tags: Tags = names.into_iter().zip(kind.clone()).collect();
        let mut fingerprint = vec!["artifact-publish-no-link".to_owned()];
        fingerprint.extend(kind.clone());
        let message = "Artifact publish ended with no link";
        if self.reports.report_message(message, tags, fingerprint) {
            lock(&self.sent).insert(kind);
        }
    }
}
