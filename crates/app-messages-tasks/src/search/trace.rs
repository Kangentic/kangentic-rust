//! The searches an answering agent makes (`answer-search-trace.ts`), which the crate of the tool server keeps.

use std::collections::HashMap;
use std::sync::Arc;

use indexmap::IndexSet;

/// `ANSWER_SEARCH_BUDGET`
pub const ANSWER_SEARCH_BUDGET: usize = 4;
/// `ANSWER_CALLER_PREFIX`
pub const ANSWER_CALLER_PREFIX: &str = "answer-";

/// `AnswerSearchEvent`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnswerSearchEvent {
    pub query: String,
    pub session_ids: Vec<String>,
    pub task_ids: Vec<String>,
}

/// `watchAnswerSearches`
pub trait AnswerTraces: Send + Sync {
    /// Tells `listener` of each search this caller makes, which may be only in these projects. What it gives ends
    /// that.
    fn watch(
        &self,
        caller_id: &str,
        listener: Arc<dyn Fn(&AnswerSearchEvent) + Send + Sync>,
        project_ids: &[String],
    ) -> Box<dyn FnOnce() + Send>;
}

/// `searchDocKeys`: the documents a search found, each once.
pub(super) fn search_doc_keys(
    event: &AnswerSearchEvent,
    by_session: &HashMap<String, Vec<String>>,
    by_task: &HashMap<String, Vec<String>>,
) -> Vec<String> {
    let of_sessions = event.session_ids.iter().map(|id| by_session.get(id));
    let of_tasks = event.task_ids.iter().map(|id| by_task.get(id));
    let keys: IndexSet<&String> = of_sessions.chain(of_tasks).flatten().flatten().collect();
    keys.into_iter().cloned().collect()
}
