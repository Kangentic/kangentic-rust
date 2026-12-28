//! Says whether the owner asked for a change of the design guide, in a Command Terminal.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_agent_launch::running_work::{
    APPROVAL_READ_INTERVAL, APPROVAL_READ_WAIT, ConversationFacts, ConversationSessions,
    conversation_facts_of,
};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::Session;
use tokio::time::Instant;

use super::ArtifactError;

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

/// The conversation of a terminal, read from the agent's own files.
#[async_trait]
pub trait TerminalConversations: ConversationSessions + Send + Sync {
    /// `retrievalClient.call('transcript.latestTurnMessages', { facts, remoteTargets }, { timeoutMs })`: what
    /// was typed in the newest turn, or `None` with no turn.
    async fn latest_turn_messages(
        &self,
        facts: &ConversationFacts<Self::CliTarget>,
    ) -> Result<Option<Vec<String>>, ArtifactError>;

    /// `ownersMessageCheck(session, database)` for each message, with the project's database if it is open.
    /// `None` when what the app typed is not all known.
    fn are_owners(
        &self,
        session: &Session,
        messages: &[String],
    ) -> Result<Option<Vec<bool>>, ArtifactError>;
}

pub struct DesignGuideSources<Conversations> {
    conversations: Arc<Conversations>,
    reporter: ChokepointReporter,
}

impl<Conversations: TerminalConversations> DesignGuideSources<Conversations> {
    #[must_use]
    pub fn new(conversations: Arc<Conversations>, reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            conversations,
            reporter: ChokepointReporter::new("design_guide_source", reports),
        }
    }

    /// `designGuideSourceOf(sessions, sessionId)`
    pub async fn source_of(&self, session_id: &str) -> DesignGuideSource {
        let session = self.conversations.session(session_id);
        if !session.is_some_and(|session| is_command_terminal_session(&session)) {
            return DesignGuideSource::NotTerminal;
        }
        let Some(facts) = conversation_facts_of(&*self.conversations, session_id) else {
            return DesignGuideSource::Unreadable;
        };
        let deadline = Instant::now() + APPROVAL_READ_WAIT;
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
            tokio::time::sleep(APPROVAL_READ_INTERVAL).await;
        }
    }

    async fn read(
        &self,
        session_id: &str,
        facts: &ConversationFacts<Conversations::CliTarget>,
    ) -> Result<DesignGuideSource, ArtifactError> {
        let messages = self.conversations.latest_turn_messages(facts).await?;
        let (Some(messages), Some(session)) = (messages, self.conversations.session(session_id))
        else {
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
