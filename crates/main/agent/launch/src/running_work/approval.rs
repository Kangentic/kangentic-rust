//! Asks the owner before an agent resets tasks that run, or does one thing only the owner may decide, and reads the answer
//! out of the conversation.

use std::fmt::Write as _;
use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_agent_common::agent::prompt::agent_reply::OwnerReply;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{Number, Session};
use tokio::time::{Instant, sleep};

use super::{
    ApprovalDeed, ApprovalTask, PendingAsk, PendingAsks, ReplyVerdict, judge_deed_replies,
    judge_owner_replies,
};
use crate::launch::{TurnMessageReading, can_read_turn_user_messages};

/// How long a call waits for the owner's answer to reach the conversation.
pub const APPROVAL_READ_WAIT: Duration = Duration::from_secs(3);
pub const APPROVAL_READ_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnerApproval {
    Approved,
    /// This agent may not ask.
    Refused,
    /// Nothing was approved. The reply tells the agent what to do next.
    Unapproved {
        reply: String,
    },
}

/// Where the conversation of a live session is, as far as that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSessionFacts<CliTarget> {
    /// Empty when no adapter answers for the agent. Nothing reads a conversation of that type.
    pub session_type: String,
    /// Some agents have none until they run.
    pub agent_session_id: Option<String>,
    pub cwd: String,
    pub cli_target: Option<CliTarget>,
    pub transcript_path: Option<String>,
}

/// Where the conversation of a live session is: `MessageTrailReadFacts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationFacts<CliTarget> {
    pub session_type: String,
    pub agent_session_id: String,
    pub cwd: String,
    pub cli_target: Option<CliTarget>,
    pub transcript_path: Option<String>,
}

/// The live sessions, as `SessionManager` has them.
pub trait LiveSessions {
    /// Which install of its CLI a session runs.
    type CliTarget: Send + Sync;

    /// `sessionType` of the adapter of the session's agent. `None` when it has none.
    fn session_type(&self, session_id: &str) -> Option<String>;

    fn cli_target(&self, session_id: &str) -> Option<Self::CliTarget>;

    /// `getAgentReportedTranscriptPath`
    fn transcript_path(&self, session_id: &str) -> Option<String>;
}

/// Live sessions, and what can be read of their conversations.
pub trait ConversationSessions: LiveSessions {
    fn session(&self, session_id: &str) -> Option<Session>;

    /// What the agent of the session lets the app read. `None` when no adapter answers for it.
    fn reading(&self, session_id: &str) -> Option<TurnMessageReading>;
}

/// What an approval needs from the rest of the app.
pub trait ApprovalHost: ConversationSessions + Sync {
    type Failure: Send;

    /// `turnStartedByOwner`
    fn turn_started_by_owner(&self, session_id: &str) -> impl Future<Output = bool> + Send;

    /// The replies after the marker, or `None` when the conversation does not have it.
    fn owner_replies(
        &self,
        facts: &ConversationFacts<Self::CliTarget>,
        marker: &str,
    ) -> impl Future<Output = Result<Option<Vec<OwnerReply>>, Self::Failure>> + Send;

    /// `ownersMessageCheck`: for each text, whether the owner wrote it and not the app. `None` when that
    /// cannot be told for this session. An error when the database of the project cannot be read, which happens on
    /// a thread for blocking work.
    fn are_owners(
        &self,
        session: &Session,
        texts: Vec<String>,
    ) -> impl Future<Output = Result<Option<Vec<bool>>, Self::Failure>> + Send;

    /// Reports to the chokepoint `owner_approval`.
    fn report(&self, failure: Self::Failure);

    fn project_name(&self, project_id: &str) -> Option<String>;

    /// `Date.now()`
    fn now_ms(&self) -> i64;

    fn random_bytes(&self) -> [u8; 6];
}

/// Where the conversation of a live session is, by the sessions themselves. A Command Terminal has no record that says it.
pub fn live_session_facts<Sessions: LiveSessions>(
    sessions: &Sessions,
    session: Session,
) -> LiveSessionFacts<Sessions::CliTarget> {
    LiveSessionFacts {
        session_type: sessions.session_type(&session.id).unwrap_or_default(),
        cli_target: sessions.cli_target(&session.id),
        transcript_path: sessions.transcript_path(&session.id),
        agent_session_id: session.agent_session_id,
        cwd: session.cwd,
    }
}

/// Where the conversation of a live session is. `None` when the app cannot read what the user wrote in it.
pub fn conversation_facts_of<Sessions: ConversationSessions>(
    sessions: &Sessions,
    session_id: &str,
) -> Option<ConversationFacts<Sessions::CliTarget>> {
    let session = sessions.session(session_id)?;
    let reading = sessions.reading(session_id)?;
    if !can_read_turn_user_messages(reading) {
        return None;
    }
    let facts = live_session_facts(sessions, session);
    Some(ConversationFacts {
        session_type: facts.session_type,
        agent_session_id: facts.agent_session_id.filter(|id| !id.is_empty())?,
        cwd: facts.cwd,
        cli_target: facts.cli_target,
        transcript_path: facts.transcript_path,
    })
}

/// The facts of a caller that may ask: a Command Terminal, or an agent in a turn its owner started.
async fn asking_conversation<Host: ApprovalHost>(
    host: &Host,
    session_id: &str,
) -> Option<ConversationFacts<Host::CliTarget>> {
    let session = host.session(session_id)?;
    let facts = conversation_facts_of(host, session_id)?;
    let may_ask =
        is_command_terminal_session(&session) || host.turn_started_by_owner(session_id).await;
    may_ask.then_some(facts)
}

/// What the owner said after the marker. `None` when that cannot be told.
async fn read_replies<Host: ApprovalHost>(
    host: &Host,
    session_id: &str,
    facts: &ConversationFacts<Host::CliTarget>,
    marker: &str,
) -> Result<Option<Vec<OwnerReply>>, Host::Failure> {
    let Some(replies) = host.owner_replies(facts, marker).await? else {
        return Ok(None);
    };
    let Some(session) = host.session(session_id) else {
        return Ok(None);
    };
    let text_of = |reply: &OwnerReply| match reply {
        OwnerReply::Message { text, .. } | OwnerReply::Answer { text, .. } => Some(text.clone()),
        OwnerReply::Interrupt { .. } => None,
    };
    let written: Vec<String> = replies.iter().filter_map(text_of).collect();
    let Some(are_owners) = host.are_owners(&session, written).await? else {
        return Ok(None);
    };
    let mut are_owners = are_owners.into_iter();
    let owners = replies.into_iter().filter(|reply| {
        matches!(reply, OwnerReply::Interrupt { .. }) || are_owners.next().unwrap_or(false)
    });
    Ok(Some(owners.collect()))
}

/// The question for the agent to ask, with the board of a task on another one.
fn question_text(
    host: &impl ApprovalHost,
    ask: &PendingAsk,
    home_project_id: Option<&str>,
) -> String {
    let count = ask.tasks.len();
    let tasks = if count == 1 { "task" } else { "tasks" };
    let mut question = format!("This resets {count} running {tasks}. Any progress will be lost.\n");
    for task in ask.tasks.values() {
        let is_home = Some(task.project_id.as_str()) == home_project_id;
        let board = (!is_home)
            .then(|| host.project_name(&task.project_id))
            .flatten();
        let board = board
            .filter(|name| !name.is_empty())
            .map_or_else(String::new, |name| format!(" ({name})"));
        question.push_str(&format!("- Task #{}{board}\n", task.display_id));
    }
    question + "Do you want to proceed?"
}

const ASK_FIRST: &str = "Nothing has changed yet. This resets running work, so the user has to say yes. If their request needs other calls that also reset running work, make those first. The last reply lists every task. Then ask once, in these words, with your question tool (options Yes and No), or as plain text if you have none:";
const ASK_DEED_FIRST: &str = "Nothing has changed yet. The user has to say yes to this first. Ask about it alone, in these words, with your question tool (options Yes and No), or as plain text if you have none:";
const ASK_AGAIN: &str = "Nothing has changed. What the user said last is not a yes or a no to this question. Answer them first. Then, if they still want it, ask in these words:";
const NO_ANSWER: &str = "Nothing has changed. There is no answer to this question yet. If the user just answered it, call again in a few seconds. Otherwise ask it in these words:";
const SAID_NO: &str =
    "Nothing has changed, because the user said no. Do not ask again unless they bring it up.";

/// What a call asks about.
#[derive(Clone, Copy)]
enum Question<'a> {
    Reset(&'a [ApprovalTask]),
    Deed(&'a ApprovalDeed),
}

/// Whose question it is.
#[derive(Clone, Copy)]
struct Asker<'a> {
    session_id: &'a str,
    conversation: &'a str,
}

impl Question<'_> {
    fn find(self, asks: &PendingAsks, asker: Asker<'_>) -> Option<PendingAsk> {
        let (session_id, conversation) = (asker.session_id, asker.conversation);
        match self {
            Self::Reset(tasks) => asks.find(session_id, conversation, tasks),
            Self::Deed(deed) => asks.find_deed(session_id, conversation, deed),
        }
        .cloned()
    }

    fn add(self, asks: &mut PendingAsks, asker: Asker<'_>, host: &impl ApprovalHost) -> PendingAsk {
        let (session_id, conversation) = (asker.session_id, asker.conversation);
        let new_marker = || new_marker(host.random_bytes());
        match self {
            Self::Reset(tasks) => {
                asks.add(session_id, conversation, tasks, host.now_ms(), new_marker)
            }
            Self::Deed(deed) => {
                asks.add_deed(session_id, conversation, deed, host.now_ms(), new_marker)
            }
        }
    }

    fn use_answer(self, asks: &mut PendingAsks, marker: &str) {
        match self {
            Self::Reset(tasks) => asks.use_answer(marker, tasks),
            Self::Deed(_) => asks.use_deed_answer(marker),
        }
    }

    fn judge(self, replies: &[OwnerReply]) -> ReplyVerdict {
        match self {
            Self::Reset(tasks) => {
                let display_ids: Vec<Number> = tasks.iter().map(|task| task.display_id).collect();
                judge_owner_replies(replies, &display_ids)
            }
            Self::Deed(deed) => judge_deed_replies(replies, deed),
        }
    }

    fn text(
        self,
        host: &impl ApprovalHost,
        ask: &PendingAsk,
        home_project_id: Option<&str>,
    ) -> String {
        match self {
            Self::Reset(_) => question_text(host, ask, home_project_id),
            Self::Deed(deed) => deed.question.clone(),
        }
    }

    /// What the first reply says before the question.
    const fn opening(self) -> &'static str {
        match self {
            Self::Reset(_) => ASK_FIRST,
            Self::Deed(_) => ASK_DEED_FIRST,
        }
    }
}

/// The questions that wait for their owner. The app has one, and a restart only means asking again.
#[derive(Debug, Default)]
pub struct OwnerApprovals(Mutex<PendingAsks>);

impl OwnerApprovals {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn asks(&self) -> MutexGuard<'_, PendingAsks> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the owner said yes to resetting these tasks. The call that finds a yes uses it up.
    pub async fn resolve(
        &self,
        host: &impl ApprovalHost,
        caller_session_id: &str,
        tasks: &[ApprovalTask],
    ) -> OwnerApproval {
        self.settle(host, caller_session_id, Question::Reset(tasks))
            .await
    }

    /// Whether the owner said yes to this one deed, as its question states it.
    pub async fn resolve_deed(
        &self,
        host: &impl ApprovalHost,
        caller_session_id: &str,
        deed: &ApprovalDeed,
    ) -> OwnerApproval {
        self.settle(host, caller_session_id, Question::Deed(deed))
            .await
    }

    async fn settle(
        &self,
        host: &impl ApprovalHost,
        caller_session_id: &str,
        question: Question<'_>,
    ) -> OwnerApproval {
        let Some(facts) = asking_conversation(host, caller_session_id).await else {
            return OwnerApproval::Refused;
        };
        let asker = Asker {
            session_id: caller_session_id,
            conversation: &facts.agent_session_id,
        };
        let home_project_id = host
            .session(caller_session_id)
            .map(|session| session.project_id);
        let reply = |ask: &PendingAsk, opening: &str| OwnerApproval::Unapproved {
            reply: format!(
                "{opening}\n\n{}\n\nAfter they answer, make the same call again. Kangentic reads their answer from this conversation. ({})",
                question.text(host, ask, home_project_id.as_deref()),
                ask.marker,
            ),
        };
        let find = |asks: &PendingAsks| question.find(asks, asker);
        let add_to_ask = |asks: &mut PendingAsks| question.add(asks, asker, host);

        let found = {
            let mut asks = self.asks();
            asks.retain(|session_id| host.session(session_id).is_some());
            find(&asks).ok_or_else(|| add_to_ask(&mut asks))
        };
        let found = match found {
            Ok(found) => found,
            Err(asked) => return reply(&asked, question.opening()),
        };
        let verdict = self
            .read_verdict(host, caller_session_id, &facts, &found.marker, question)
            .await;
        let (ask, opening) = {
            // Held from the look at the question to the use of its answer, so one yes approves one call.
            let mut asks = self.asks();
            // A call beside this one may have used the answer, or moved the tasks to another question.
            let current = find(&asks).filter(|ask| ask.marker == found.marker);
            match (current, verdict) {
                (None, _) => (add_to_ask(&mut asks), question.opening()),
                (Some(ask), Some(ReplyVerdict::None)) => (ask, NO_ANSWER),
                (Some(ask), verdict) => {
                    question.use_answer(&mut asks, &ask.marker);
                    match verdict {
                        Some(ReplyVerdict::Approved) => return OwnerApproval::Approved,
                        Some(ReplyVerdict::Declined) => {
                            return OwnerApproval::Unapproved {
                                reply: SAID_NO.to_owned(),
                            };
                        }
                        // A new question, so that nothing said until now answers it.
                        Some(_) => (add_to_ask(&mut asks), ASK_AGAIN),
                        None => (add_to_ask(&mut asks), question.opening()),
                    }
                }
            }
        };
        reply(&ask, opening)
    }

    /// The owner's verdict, after a short wait for one. `None` when the conversation cannot be read.
    async fn read_verdict<Host: ApprovalHost>(
        &self,
        host: &Host,
        session_id: &str,
        facts: &ConversationFacts<Host::CliTarget>,
        marker: &str,
        question: Question<'_>,
    ) -> Option<ReplyVerdict> {
        let deadline = Instant::now() + APPROVAL_READ_WAIT;
        loop {
            let verdict = match read_replies(host, session_id, facts, marker).await {
                Ok(replies) => replies.map(|replies| question.judge(&replies)),
                Err(failure) => {
                    host.report(failure);
                    None
                }
            };
            let is_answered = verdict.is_some_and(|verdict| verdict != ReplyVerdict::None);
            if is_answered || Instant::now() >= deadline {
                return verdict;
            }
            sleep(APPROVAL_READ_INTERVAL).await;
        }
    }
}

fn new_marker(random: [u8; 6]) -> String {
    let mut marker = "approval-".to_owned();
    for byte in random {
        // Writing to a text cannot fail.
        let _ = write!(marker, "{byte:02x}");
    }
    marker
}
