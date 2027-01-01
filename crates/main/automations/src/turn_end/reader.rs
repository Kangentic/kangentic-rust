//! `turn-end/final-reply-reader.ts`: what the agent and the user said in a turn, read from the conversation.

use std::fmt;
use std::rc::Rc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_agent_common::agent::prompt::agent_reply::{AgentReply, TurnUserMessages};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_database::Stamps;
use kangentic_db_repositories::SessionRepository;
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_workflows::app::Databases;
use kangentic_workflows::turn::turn_app::EndedTaskTurn;

use super::{TypedMessages, short};
use crate::app::Failure;
use crate::runner::errors::database_not_open;
use crate::runner::started::sleep;
use crate::turn_end::turn_app::{TurnQuery, TurnTranscripts};

/// `AGENT_REPLY_TIMEOUT_MS`
pub const AGENT_REPLY_TIMEOUT_MS: f64 = 15_000.0;
/// How long after a reader that was not there it is asked again.
const RETRY_DELAY_MS: f64 = 1_500.0;

/// Whose turn is read, and where it began.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnOfSession {
    pub project_id: String,
    pub session_id: String,
    /// The conversation, when the session's record does not name one.
    pub agent_session_id: Option<String>,
    pub transcript_anchor: Option<TranscriptAnchor>,
}

impl From<&EndedTaskTurn> for TurnOfSession {
    fn from(turn: &EndedTaskTurn) -> Self {
        Self {
            project_id: turn.project_id.clone(),
            session_id: turn.session_id.clone(),
            agent_session_id: turn.agent_session_id.clone(),
            transcript_anchor: turn.transcript_anchor.clone(),
        }
    }
}

/// The agent's last message could not be read, which is not the same as none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnreadableReply;

/// Reads turns. A project whose database is not open has none that can be read.
pub struct TurnReader {
    pub(crate) databases: Rc<dyn Databases>,
    pub(crate) stamps: Rc<dyn Stamps>,
    transcripts: Rc<dyn TurnTranscripts>,
    typed: Rc<TypedMessages>,
    timers: Rc<Timers>,
}

enum Asked {
    Reply(Option<AgentReply>),
    UserMessages(Option<TurnUserMessages>),
}

#[derive(Clone, Copy)]
enum Question {
    Reply,
    UserMessages,
}

impl TurnReader {
    #[must_use]
    pub fn new(
        databases: Rc<dyn Databases>,
        stamps: Rc<dyn Stamps>,
        transcripts: Rc<dyn TurnTranscripts>,
        typed: Rc<TypedMessages>,
        timers: Rc<Timers>,
    ) -> Rc<Self> {
        Rc::new(Self {
            databases,
            stamps,
            transcripts,
            typed,
            timers,
        })
    }

    async fn ask(
        &self,
        question: Question,
        query: TurnQuery,
        timeout_ms: f64,
    ) -> Result<Asked, CallError> {
        match question {
            Question::Reply => {
                let reply = self.transcripts.final_reply(query, timeout_ms).await?;
                Ok(Asked::Reply(reply))
            }
            Question::UserMessages => {
                let messages = self.transcripts.user_messages(query, timeout_ms).await?;
                Ok(Asked::UserMessages(messages))
            }
        }
    }

    /// `callSessionTranscript`: the id of the session's record, and the answer. `None` for a session with no
    /// record, or no conversation.
    async fn call(
        &self,
        question: Question,
        turn: &TurnOfSession,
        timeout_ms: f64,
    ) -> Result<Option<(String, Asked)>, Failure> {
        let record = {
            let Some(connection) = self.databases.open(&turn.project_id) else {
                return Err(database_not_open());
            };
            SessionRepository::new(&connection, &*self.stamps).find_by_any_id(&turn.session_id)?
        };
        let Some(record) = record else {
            return Ok(None);
        };
        let conversation = record
            .agent_session_id
            .as_ref()
            .or(turn.agent_session_id.as_ref())
            .filter(|id| !id.is_empty());
        let Some(agent_session_id) = conversation.cloned() else {
            return Ok(None);
        };
        let query = TurnQuery {
            session_type: record.session_type,
            agent_session_id,
            cwd: record.cwd,
            cli_target: parse_stored_cli_target(record.cli_target.as_deref()),
            transcript_path: record.transcript_path,
            since: turn.transcript_anchor.clone(),
        };
        let answer = match self.ask(question, query.clone(), timeout_ms).await {
            Err(CallError::Unavailable(_)) => {
                sleep(&self.timers, RETRY_DELAY_MS).await;
                self.ask(question, query, timeout_ms).await?
            }
            answer => answer?,
        };
        Ok(Some((record.id, answer)))
    }

    /// `tryReadSessionFinalReply`: the agent's last message of the turn, or `None` when it said nothing.
    ///
    /// # Errors
    /// When it cannot be told what the agent said.
    pub async fn final_reply(
        &self,
        turn: &TurnOfSession,
        timeout_ms: f64,
    ) -> Result<Option<AgentReply>, UnreadableReply> {
        match self.call(Question::Reply, turn, timeout_ms).await {
            Ok(Some((_, Asked::Reply(reply)))) => Ok(reply),
            Ok(_) => Err(UnreadableReply),
            Err(error) => {
                let short_id = short(&turn.session_id);
                tracing::warn!(
                    "[automations] Could not read the agent's reply for {short_id}: {error}"
                );
                Err(UnreadableReply)
            }
        }
    }

    /// `readUserMessagesInTurn`: what the user wrote in the turn. `earlier_record_ids` are the sessions the turn
    /// went through before this one.
    pub async fn user_messages(
        &self,
        turn: &TurnOfSession,
        timeout_ms: f64,
        earlier_record_ids: &[String],
    ) -> UserMessageRead {
        if turn.transcript_anchor.is_none() {
            return UserMessageRead::Unreadable;
        }
        match self.call(Question::UserMessages, turn, timeout_ms).await {
            Ok(Some((record_id, Asked::UserMessages(messages)))) => {
                let connection = self.databases.open(&turn.project_id);
                self.typed.person_messages_in_turn(
                    connection.as_deref(),
                    &record_id,
                    messages.as_ref(),
                    earlier_record_ids,
                )
            }
            Ok(_) => UserMessageRead::Unreadable,
            Err(error) => {
                let short_id = short(&turn.session_id);
                tracing::warn!(
                    "[automations] Could not read the user's messages for {short_id}: {error}"
                );
                UserMessageRead::Unreadable
            }
        }
    }

    /// `sessionReportsUserMessages`: whether the session's agent can tell what the user wrote. `None` when that
    /// is not known.
    #[must_use]
    pub fn reports_user_messages(&self, project_id: &str, session_id: &str) -> Option<bool> {
        let connection = self.databases.open(project_id)?;
        let sessions = SessionRepository::new(&connection, &*self.stamps);
        let record = sessions.find_by_any_id(session_id).ok()??;
        self.transcripts.reports_user_messages(&record.session_type)
    }
}

impl fmt::Debug for TurnReader {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("TurnReader").finish_non_exhaustive()
    }
}
