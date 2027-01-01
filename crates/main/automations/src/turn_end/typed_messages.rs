//! `turn-end/typed-message-ledger.ts`: what the app itself typed into a session, so that the rest is the user's.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use indexmap::IndexSet;
use kangentic_agent_common::agent::prompt::agent_reply::TurnUserMessages;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    RepositoryError, SessionTypedMessageRepository, typed_message_key,
};
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_domain::sessions::{is_command_terminal_session, is_design_agent_session};
use kangentic_shared_types::Session;
use kangentic_workflows::app::Databases;
use rusqlite::Connection;

use super::short;
use crate::turn_end::turn_app::AgentSessions;

/// `KangenticTextObserver`: hears what a task's agent is given.
pub trait TextObserver {
    fn given(&self, project_id: &str, session_id: &str, text: &str);

    /// A text that was given and never went in.
    fn not_delivered(&self, project_id: &str, session_id: &str, text: &str);
}

/// Tells the user's messages in a session from those the app typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnersMessages(IndexSet<String>);

impl OwnersMessages {
    /// Whether the user wrote this message.
    #[must_use]
    pub fn is_owners(&self, message: &str) -> bool {
        typed_message_key(message).is_some_and(|key| !self.0.contains(&key))
    }
}

/// The texts of every session. Those of a task's session are in the project's database.
pub struct TypedMessages {
    databases: Rc<dyn Databases>,
    sessions: Rc<dyn AgentSessions>,
    stamps: Rc<dyn Stamps>,
    /// The sessions of which a text is missing, so that the user's cannot be told from it.
    unreliable: RefCell<HashSet<String>>,
    command_terminals: RefCell<HashMap<String, IndexSet<String>>>,
    observer: RefCell<Option<Rc<dyn TextObserver>>>,
}

impl TypedMessages {
    #[must_use]
    pub fn new(
        databases: Rc<dyn Databases>,
        sessions: Rc<dyn AgentSessions>,
        stamps: Rc<dyn Stamps>,
    ) -> Rc<Self> {
        Rc::new(Self {
            databases,
            sessions,
            stamps,
            unreliable: RefCell::default(),
            command_terminals: RefCell::default(),
            observer: RefCell::default(),
        })
    }

    /// `onKangenticText`. There is one observer, or none.
    pub fn set_observer(&self, observer: Option<Rc<dyn TextObserver>>) {
        *self.observer.borrow_mut() = observer;
    }

    fn observer(&self) -> Option<Rc<dyn TextObserver>> {
        self.observer.borrow().clone()
    }

    fn mark_unreliable(&self, session_id: &str) {
        self.unreliable.borrow_mut().insert(session_id.to_owned());
    }

    /// `recordKangenticTypedFailed`
    pub fn record_failed(&self, session_id: &str, text: &str) {
        let Some(observer) = self
            .observer()
            .filter(|_| typed_message_key(text).is_some())
        else {
            return;
        };
        let session = self.sessions.get(session_id);
        let of_task = session
            .filter(|session| !is_command_terminal_session(session) && !session.task_id.is_empty());
        if let Some(session) = of_task {
            observer.not_delivered(&session.project_id, session_id, text);
        }
    }

    /// `recordKangenticTyped`: the app is about to type this.
    pub fn record(&self, session_id: &str, text: &str) {
        let Some(key) = typed_message_key(text) else {
            return;
        };
        let Some(session) = self.sessions.get(session_id) else {
            self.mark_unreliable(session_id);
            return;
        };
        if is_command_terminal_session(&session) {
            let mut terminals = self.command_terminals.borrow_mut();
            terminals
                .entry(session_id.to_owned())
                .or_default()
                .insert(key);
        } else if session.task_id.is_empty() {
            // It is no agent's.
        } else if is_design_agent_session(&session) {
            self.note_given(&session.project_id, session_id, text);
            self.mark_unreliable(session_id);
        } else {
            self.record_in_project(&session.project_id, session_id, text);
        }
    }

    fn note_given(&self, project_id: &str, session_id: &str, text: &str) {
        if let Some(observer) = self.observer() {
            observer.given(project_id, session_id, text);
        }
    }

    /// `recordKangenticTypedInProject`, for a session that may not be registered yet.
    pub fn record_in_project(&self, project_id: &str, session_id: &str, text: &str) {
        if typed_message_key(text).is_none() {
            return;
        }
        self.note_given(project_id, session_id, text);
        let short_id = short(session_id);
        let recorded = match self.databases.open(project_id) {
            Some(connection) => SessionTypedMessageRepository::new(&connection, &*self.stamps)
                .record(session_id, text),
            None => {
                self.mark_unreliable(session_id);
                tracing::warn!(
                    "[typed-message-ledger] no open database for session {short_id}; its user messages will not be read"
                );
                return;
            }
        };
        match recorded {
            Ok(true) => {}
            Ok(false) => {
                self.mark_unreliable(session_id);
                tracing::warn!(
                    "[typed-message-ledger] session {short_id} has no record row; its user messages will not be read"
                );
            }
            Err(error) => {
                self.mark_unreliable(session_id);
                tracing::warn!(
                    "[typed-message-ledger] could not record typed text for session {short_id}: {error}"
                );
            }
        }
    }

    /// `ownersMessageCheck`. `None` when it cannot be told who wrote what.
    ///
    /// # Errors
    /// When the texts cannot be read.
    pub fn owners_messages(
        &self,
        session: &Session,
        database: Option<&Connection>,
    ) -> Result<Option<OwnersMessages>, RepositoryError> {
        if self.unreliable.borrow().contains(&session.id) {
            return Ok(None);
        }
        if is_command_terminal_session(session) {
            let terminals = self.command_terminals.borrow();
            let typed = terminals.get(&session.id).cloned().unwrap_or_default();
            return Ok(Some(OwnersMessages(typed)));
        }
        let Some(database) = database else {
            return Ok(None);
        };
        let repository = SessionTypedMessageRepository::new(database, &*self.stamps);
        let typed = repository.keys_for_sessions(std::slice::from_ref(&session.id))?;
        Ok(typed.map(OwnersMessages))
    }

    /// `personMessagesInTurn`: the messages of a turn without those the app typed. `earlier_record_ids` are the
    /// sessions that the turn went through before this one.
    #[must_use]
    pub fn person_messages_in_turn(
        &self,
        database: Option<&Connection>,
        session_id: &str,
        user_messages: Option<&TurnUserMessages>,
        earlier_record_ids: &[String],
    ) -> UserMessageRead {
        let (Some(user_messages), Some(database)) = (user_messages, database) else {
            return UserMessageRead::Unreadable;
        };
        let mut record_ids = earlier_record_ids.to_vec();
        record_ids.push(session_id.to_owned());
        let unreliable = self.unreliable.borrow();
        if record_ids.iter().any(|id| unreliable.contains(id)) {
            return UserMessageRead::Unreadable;
        }
        drop(unreliable);
        let repository = SessionTypedMessageRepository::new(database, &*self.stamps);
        let typed = if earlier_record_ids.is_empty() {
            repository.keys_for_session(session_id).map(Some)
        } else {
            repository.keys_for_sessions(&record_ids)
        };
        let owners = match typed {
            Ok(Some(typed)) => OwnersMessages(typed),
            Ok(None) => return UserMessageRead::Unreadable,
            Err(error) => {
                let short_id = short(session_id);
                tracing::warn!(
                    "[typed-message-ledger] could not read the typed record for session {short_id}: {error}"
                );
                return UserMessageRead::Unreadable;
            }
        };
        let all = &user_messages.messages;
        let is_owners = |message: &&String| owners.is_owners(message);
        UserMessageRead::Readable {
            messages: all.iter().filter(is_owners).cloned().collect(),
            carried_across_restart: false,
            interrupted_after: user_messages
                .interrupted_after
                .map(|stop| all.iter().take(stop).filter(is_owners).count()),
        }
    }

    /// `forgetTypedMessageSession`: the session is gone.
    pub fn forget_session(&self, session_id: &str) {
        self.unreliable.borrow_mut().remove(session_id);
        self.command_terminals.borrow_mut().remove(session_id);
    }
}

impl fmt::Debug for TypedMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TypedMessages")
            .field("unreliable", &self.unreliable)
            .finish_non_exhaustive()
    }
}
