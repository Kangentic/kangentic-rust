//! The searches an answering agent makes (`answer-search-trace.ts`), which the tool server keeps.

use std::sync::Arc;

use kangentic_tool_server::answer_searches::{AnswerSearchEvent, AnswerSearches};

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

impl AnswerTraces for AnswerSearches {
    fn watch(
        &self,
        caller_id: &str,
        listener: Arc<dyn Fn(&AnswerSearchEvent) + Send + Sync>,
        project_ids: &[String],
    ) -> Box<dyn FnOnce() + Send> {
        let watch = Self::watch(self, caller_id, move |event| listener(event), Some(project_ids));
        Box::new(move || watch.stop())
    }
}
