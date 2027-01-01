//! `answer-search-trace.ts`: what the agent of an answer chat searches for, so the chat can show it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexSet;

/// How many searches one answer may make.
pub const ANSWER_SEARCH_BUDGET: u32 = 4;

/// One search, and what it found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnswerSearchEvent {
    pub query: String,
    pub session_ids: Vec<String>,
    pub task_ids: Vec<String>,
}

/// The documents a search found, each once.
#[must_use]
pub fn search_doc_keys(
    event: &AnswerSearchEvent,
    doc_keys_by_session: &HashMap<String, Vec<String>>,
    doc_keys_by_task: &HashMap<String, Vec<String>>,
) -> Vec<String> {
    let of_sessions = event
        .session_ids
        .iter()
        .map(|id| doc_keys_by_session.get(id));
    let of_tasks = event.task_ids.iter().map(|id| doc_keys_by_task.get(id));
    let keys: IndexSet<&String> = of_sessions.chain(of_tasks).flatten().flatten().collect();
    keys.into_iter().cloned().collect()
}

type Listener = Arc<dyn Fn(&AnswerSearchEvent) + Send + Sync>;

struct Watch {
    listener: Listener,
    used: u32,
    projects: Option<HashSet<String>>,
}

type Watches = Mutex<HashMap<String, (u64, Watch)>>;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The answers being written now. The app has one of these.
#[derive(Default)]
pub struct AnswerSearches {
    watches: Arc<Watches>,
    last_watch: Mutex<u64>,
}

/// One answer being watched.
#[must_use = "the answer stays watched until `stop`"]
pub struct AnswerWatch {
    caller_id: String,
    number: u64,
    watches: Arc<Watches>,
}

impl AnswerWatch {
    /// Ends the watch. A later one of the same caller stays.
    pub fn stop(self) {
        let mut watches = lock(&self.watches);
        if watches
            .get(&self.caller_id)
            .is_some_and(|(number, _)| *number == self.number)
        {
            watches.remove(&self.caller_id);
        }
    }
}

impl AnswerSearches {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Tells `listener` of each search `caller_id` makes. With `projects`, the answer may search only those.
    pub fn watch(
        &self,
        caller_id: &str,
        listener: impl Fn(&AnswerSearchEvent) + Send + Sync + 'static,
        projects: Option<&[String]>,
    ) -> AnswerWatch {
        let number = {
            let mut last = lock(&self.last_watch);
            *last += 1;
            *last
        };
        let watch = Watch {
            listener: Arc::new(listener),
            used: 0,
            projects: projects.map(|projects| projects.iter().cloned().collect()),
        };
        lock(&self.watches).insert(caller_id.to_owned(), (number, watch));
        AnswerWatch {
            caller_id: caller_id.to_owned(),
            number,
            watches: Arc::clone(&self.watches),
        }
    }

    /// The projects the answer may search, or `None` when it may search any.
    #[must_use]
    pub fn projects_of(&self, caller_id: &str) -> Option<HashSet<String>> {
        lock(&self.watches).get(caller_id)?.1.projects.clone()
    }

    #[must_use]
    pub fn is_watched(&self, caller_id: &str) -> bool {
        lock(&self.watches).contains_key(caller_id)
    }

    /// Counts one search. `false` when the answer has none left.
    #[must_use]
    pub fn claim(&self, caller_id: &str) -> bool {
        let mut watches = lock(&self.watches);
        let Some((_, watch)) = watches.get_mut(caller_id) else {
            return true;
        };
        if watch.used >= ANSWER_SEARCH_BUDGET {
            return false;
        }
        watch.used += 1;
        true
    }

    pub fn publish(&self, caller_id: &str, event: &AnswerSearchEvent) {
        // The listener runs with the lock free, so it may stop the watch.
        let listener = lock(&self.watches)
            .get(caller_id)
            .map(|(_, watch)| Arc::clone(&watch.listener));
        if let Some(listener) = listener {
            listener(event);
        }
    }
}
