//! Says whether the owner asked for a change of the design guide, in a Command Terminal.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::Session;
use tokio::time::Instant;

use super::ArtifactError;
use super::outside::Sessions;

/// Who typed the messages of the newest turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignGuideSource {
    /// The session is no Command Terminal.
    NotTerminal,
    /// The owner typed one of them.
    Owner,
    /// The app typed them all.
    NotOwner,
    /// The conversation could not be read.
    Unreadable,
}

/// `APPROVAL_READ_WAIT_MS`: how long to wait for an agent that has not written the message down yet.
pub const READ_WAIT: Duration = Duration::from_secs(3);
/// `APPROVAL_READ_INTERVAL_MS`
pub const READ_INTERVAL: Duration = Duration::from_millis(500);

/// The conversation of a terminal, read from the agent's own files.
#[async_trait]
pub trait TerminalConversations: Send + Sync {
    /// `MessageTrailReadFacts`: where to read a conversation.
    type Facts: Send + Sync;

    /// `conversationFactsOf(sessions, sessionId)`: `None` for a session whose agent has named no
    /// conversation, or whose messages cannot be read.
    fn facts_of(&self, session_id: &str) -> Option<Self::Facts>;

    /// `retrievalClient.call('transcript.latestTurnMessages', { facts, remoteTargets }, { timeoutMs })`: what
    /// was typed in the newest turn, or `None` with no turn.
    async fn latest_turn_messages(&self, facts: &Self::Facts) -> Result<Option<Vec<String>>, ArtifactError>;

    /// `ownersMessageCheck(session, database)` for each message, with the project's database if it is open.
    /// `None` when what the app typed is not all known.
    fn are_owners(&self, session: &Session, messages: &[String]) -> Result<Option<Vec<bool>>, ArtifactError>;
}

pub struct DesignGuideSources<Conversations> {
    sessions: Arc<dyn Sessions>,
    conversations: Arc<Conversations>,
    reporter: ChokepointReporter,
}

impl<Conversations: TerminalConversations> DesignGuideSources<Conversations> {
    #[must_use]
    pub fn new(
        sessions: Arc<dyn Sessions>,
        conversations: Arc<Conversations>,
        reports: Arc<dyn ErrorReports>,
    ) -> Self {
        Self {
            sessions,
            conversations,
            reporter: ChokepointReporter::new("design_guide_source", reports),
        }
    }

    /// `designGuideSourceOf(sessions, sessionId)`
    pub async fn source_of(&self, session_id: &str) -> DesignGuideSource {
        let session = self.sessions.get(session_id);
        if !session.is_some_and(|session| is_command_terminal_session(&session)) {
            return DesignGuideSource::NotTerminal;
        }
        let Some(facts) = self.conversations.facts_of(session_id) else {
            return DesignGuideSource::Unreadable;
        };
        let deadline = Instant::now() + READ_WAIT;
        loop {
            let read = self.read(session_id, &facts).await;
            let source = read.unwrap_or_else(|error| {
                self.reporter
                    .report(&error.caught(), ChokepointDetails::default());
                DesignGuideSource::Unreadable
            });
            if source == DesignGuideSource::Owner || Instant::now() >= deadline {
                return source;
            }
            tokio::time::sleep(READ_INTERVAL).await;
        }
    }

    async fn read(
        &self,
        session_id: &str,
        facts: &Conversations::Facts,
    ) -> Result<DesignGuideSource, ArtifactError> {
        let messages = self.conversations.latest_turn_messages(facts).await?;
        let (Some(messages), Some(session)) = (messages, self.sessions.get(session_id)) else {
            return Ok(DesignGuideSource::Unreadable);
        };
        let owners = self.conversations.are_owners(&session, &messages)?;
        Ok(match owners {
            None => DesignGuideSource::Unreadable,
            Some(owners) if owners.contains(&true) => DesignGuideSource::Owner,
            Some(_) => DesignGuideSource::NotOwner,
        })
    }
}
