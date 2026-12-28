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

/// A question an agent was told to ask the owner.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingAsk {
    /// Tells this question from every other. The agent's conversation holds it.
    pub marker: String,
    pub agent_session_id: String,
    /// The tasks still waiting for their answer, by id.
    pub tasks: IndexMap<String, ApprovalTask>,
    /// The number of every task the question named, answered ones too.
    pub asked_ids: Vec<Number>,
    pub answered: bool,
    pub last_added_at: i64,
}

impl PendingAsk {
    fn remove(&mut self, tasks: &[ApprovalTask]) {
        for task in tasks {
            self.tasks.shift_remove(&task.task_id);
        }
    }

    fn joins(&self, tasks: &[ApprovalTask], now_ms: i64) -> bool {
        let shares_a_number = |task: &ApprovalTask| {
            self.tasks
                .values()
                .any(|held| held.display_id == task.display_id)
        };
        !self.answered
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
        self.0.get(session_id)?.iter().find(|ask| {
            ask.agent_session_id == agent_session_id
                && tasks
                    .iter()
                    .all(|task| ask.tasks.contains_key(&task.task_id))
        })
    }

    /// The question with this marker, whatever it still names.
    #[must_use]
    pub fn with_marker(&self, marker: &str) -> Option<&PendingAsk> {
        self.0.values().flatten().find(|ask| ask.marker == marker)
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
                asked_ids: Vec::new(),
                answered: false,
                last_added_at: now_ms,
            });
        for task in tasks {
            ask.tasks.insert(task.task_id.clone(), task.clone());
            if !ask.asked_ids.contains(&task.display_id) {
                ask.asked_ids.push(task.display_id);
            }
        }
        ask.last_added_at = now_ms;
        asks.retain(|held| !held.tasks.is_empty());
        asks.push(ask.clone());
        self.0.insert(session_id.to_owned(), asks);
        ask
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
