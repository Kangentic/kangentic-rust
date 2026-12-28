//! Reports a Design agent that could not go on with its conversation, once for each agent, cause and place.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::run_state::Tags;

use super::domain_report::MessageReports;
use crate::lock;

/// How a resume failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DesignAgentResumeCause {
    /// The agent ended as it started.
    Exited,
    /// The agent said it has no such conversation.
    NoConversation,
}

impl DesignAgentResumeCause {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exited => "exited",
            Self::NoConversation => "no_conversation",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DesignAgentResumeRejected {
    pub agent: String,
    pub cause: DesignAgentResumeCause,
    /// `local`, or the kind of the place the agent runs in.
    pub place: String,
}

pub struct DesignAgentResumeReports {
    reports: Arc<dyn MessageReports>,
    sent: Mutex<HashSet<DesignAgentResumeRejected>>,
}

impl DesignAgentResumeReports {
    #[must_use]
    pub fn new(reports: Arc<dyn MessageReports>) -> Self {
        Self {
            reports,
            sent: Mutex::default(),
        }
    }

    /// `reportDesignAgentResumeRejected(report)`: one that could not be sent is tried again the next time.
    pub fn report(&self, rejected: &DesignAgentResumeRejected) {
        let mut all_sent = lock(&self.sent);
        if all_sent.contains(rejected) {
            return;
        }
        let DesignAgentResumeRejected {
            agent,
            cause,
            place,
        } = rejected;
        let tags = Tags::from([
            ("agent".to_owned(), agent.clone()),
            ("resume_cause".to_owned(), cause.as_str().to_owned()),
            ("cli_place".to_owned(), place.clone()),
        ]);
        let fingerprint = vec![
            "design-agent-resume-rejected".to_owned(),
            agent.clone(),
            cause.as_str().to_owned(),
            place.clone(),
        ];
        let sent = self
            .reports
            .report_message("Design agent resume rejected", tags, fingerprint);
        if sent {
            all_sent.insert(rejected.clone());
        }
    }

    /// `resetDesignAgentResumeReports()`
    pub fn reset(&self) {
        lock(&self.sent).clear();
    }
}
