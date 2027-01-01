use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

/// A running task that a call resets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalTask {
    pub task_id: String,
    pub display_id: Number,
    pub project_id: String,
}

/// What only the owner may decide, done to something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeedVerb {
    Delete,
    Move,
}

/// A name the question has to show, so that a yes to another question never answers it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum NamedInQuestion {
    Board {
        name: String,
    },
    Group {
        name: String,
    },
    Project {
        name: String,
    },
    Task {
        display_id: Number,
    },
    /// Tells two projects of one name apart.
    Folder {
        path: String,
    },
}

/// A project as a question writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInQuestion {
    pub name: String,
    /// Its folder, when another project has the same name.
    pub folder_if_name_shared: Option<String>,
}

impl ProjectInQuestion {
    #[must_use]
    pub fn in_words(&self) -> String {
        let name = &self.name;
        match &self.folder_if_name_shared {
            Some(folder) => format!("the project \"{name}\" at {folder}"),
            None => format!("the project \"{name}\""),
        }
    }

    /// What a question with [these words](Self::in_words) has to show.
    #[must_use]
    pub fn names(&self) -> Vec<NamedInQuestion> {
        let name = self.name.clone();
        let folder = self.folder_if_name_shared.clone();
        let folder = folder.map(|path| NamedInQuestion::Folder { path });
        std::iter::once(NamedInQuestion::Project { name })
            .chain(folder)
            .collect()
    }
}

/// One thing a call would do that only the owner may decide, such as deleting a board. It is always a question of its
/// own.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalDeed {
    /// The question has to use this word.
    pub verb: DeedVerb,
    /// The id of what it is done to. A newer question about the same thing replaces the older one.
    pub subject: String,
    /// Everything the question states, such as the ids of the tasks that go. A yes counts for this alone.
    pub key: String,
    /// What the question calls that. Never a folder, which the words of a yes have no name for.
    pub done_to: NamedInQuestion,
    /// The other names in the question.
    pub also_named: Vec<NamedInQuestion>,
    /// The words the agent is told to ask.
    pub question: String,
}

/// A question an agent was told to ask the owner.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingAsk {
    /// Tells this question from every other. The agent's conversation holds it.
    pub marker: String,
    pub agent_session_id: String,
    /// The tasks still waiting for their answer, by id.
    pub tasks: IndexMap<String, ApprovalTask>,
    /// What it asks about in place of tasks to reset. `None` too once its answer was used.
    pub deed: Option<ApprovalDeed>,
    pub answered: bool,
    pub last_added_at: i64,
}

impl PendingAsk {
    fn remove(&mut self, tasks: &[ApprovalTask]) {
        for task in tasks {
            self.tasks.shift_remove(&task.task_id);
        }
    }

    /// Whether an answer could still be used for something it asks.
    fn is_open(&self) -> bool {
        !self.tasks.is_empty() || self.deed.is_some()
    }

    fn joins(&self, tasks: &[ApprovalTask], now_ms: i64) -> bool {
        let shares_a_number = |task: &ApprovalTask| {
            self.tasks
                .values()
                .any(|held| held.display_id == task.display_id)
        };
        !self.answered
            && self.deed.is_none()
            && now_ms - self.last_added_at <= ASK_JOIN_WINDOW_MS
            && !tasks.iter().any(shares_a_number)
    }
}

/// How long after its last task a question still takes another one.
pub const ASK_JOIN_WINDOW_MS: i64 = 2 * 60_000;

/// The questions that wait for an answer, by session.
#[derive(Debug, Default)]
pub struct PendingAsks(HashMap<String, Vec<PendingAsk>>);

impl PendingAsks {
    /// The question of this conversation that names all of these tasks.
    #[must_use]
    pub fn find(
        &self,
        session_id: &str,
        agent_session_id: &str,
        tasks: &[ApprovalTask],
    ) -> Option<&PendingAsk> {
        // Every question names all of no tasks, so none may answer for them.
        if tasks.is_empty() {
            return None;
        }
        self.0.get(session_id)?.iter().find(|ask| {
            ask.agent_session_id == agent_session_id
                && tasks
                    .iter()
                    .all(|task| ask.tasks.contains_key(&task.task_id))
        })
    }

    /// Asks about these tasks, in the newest question when it still takes one, else in a new one with
    /// `new_marker`. The questions of the session's other conversations go.
    pub fn add(
        &mut self,
        session_id: &str,
        agent_session_id: &str,
        tasks: &[ApprovalTask],
        now_ms: i64,
        new_marker: impl FnOnce() -> String,
    ) -> PendingAsk {
        let mut asks = self.0.remove(session_id).unwrap_or_default();
        asks.retain(|ask| ask.agent_session_id == agent_session_id);
        for ask in &mut asks {
            ask.remove(tasks);
        }
        let mut ask = asks
            .pop_if(|newest| newest.joins(tasks, now_ms))
            .unwrap_or_else(|| PendingAsk {
                marker: new_marker(),
                agent_session_id: agent_session_id.to_owned(),
                tasks: IndexMap::new(),
                deed: None,
                answered: false,
                last_added_at: now_ms,
            });
        for task in tasks {
            ask.tasks.insert(task.task_id.clone(), task.clone());
        }
        ask.last_added_at = now_ms;
        asks.retain(PendingAsk::is_open);
        asks.push(ask.clone());
        self.0.insert(session_id.to_owned(), asks);
        ask
    }

    /// The question of this conversation that states exactly this.
    #[must_use]
    pub fn find_deed(
        &self,
        session_id: &str,
        agent_session_id: &str,
        deed: &ApprovalDeed,
    ) -> Option<&PendingAsk> {
        self.0.get(session_id)?.iter().find(|ask| {
            ask.agent_session_id == agent_session_id
                && ask.deed.as_ref().is_some_and(|held| held.key == deed.key)
        })
    }

    /// Asks about this alone. An older question about the same thing, or in the same words, is dropped, answered or not.
    pub fn add_deed(
        &mut self,
        session_id: &str,
        agent_session_id: &str,
        deed: &ApprovalDeed,
        now_ms: i64,
        new_marker: impl FnOnce() -> String,
    ) -> PendingAsk {
        let ask = PendingAsk {
            marker: new_marker(),
            agent_session_id: agent_session_id.to_owned(),
            tasks: IndexMap::new(),
            deed: Some(deed.clone()),
            answered: false,
            last_added_at: now_ms,
        };
        let is_another =
            |held: &ApprovalDeed| held.subject != deed.subject && held.question != deed.question;
        let asks = self.0.entry(session_id.to_owned()).or_default();
        asks.retain(|held| {
            held.agent_session_id == agent_session_id
                && held.is_open()
                && held.deed.as_ref().is_none_or(is_another)
        });
        asks.push(ask.clone());
        ask
    }

    /// Spends the answer to a question about one deed. A yes covers it once.
    pub fn use_deed_answer(&mut self, marker: &str) {
        let mut asks = self.0.values_mut().flatten();
        if let Some(ask) = asks.find(|ask| ask.marker == marker) {
            ask.answered = true;
            ask.deed = None;
        }
    }

    /// Spends the answer to a question for these tasks.
    pub fn use_answer(&mut self, marker: &str, tasks: &[ApprovalTask]) {
        let mut asks = self.0.values_mut().flatten();
        if let Some(ask) = asks.find(|ask| ask.marker == marker) {
            ask.answered = true;
            ask.remove(tasks);
        }
    }

    /// Forgets the sessions that are gone.
    pub fn retain(&mut self, is_live: impl Fn(&str) -> bool) {
        self.0.retain(|session_id, _| is_live(session_id));
    }
}
