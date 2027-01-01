//! The searches an answering agent makes (`answer-search-trace.ts`), which the tool server keeps.

use std::sync::{Arc, Mutex, PoisonError};

use kangentic_agent_mcp_http::tools::answer_searches::{AnswerSearchEvent, AnswerSearches};

/// `watchAnswerSearches`
pub trait AnswerTraces: Send + Sync {
    /// Tells `listener` of each search this caller makes, which may be only in these projects. What it gives ends
    /// that. The listener hears nothing more once that has returned.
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
        // The tool server tells of a search from its own thread, which may be about to call the listener when the
        // watch ends.
        let listening = Arc::new(Mutex::new(Some(listener)));
        let heard = listening.clone();
        let tell = move |event: &AnswerSearchEvent| {
            if let Some(listener) = &*heard.lock().unwrap_or_else(PoisonError::into_inner) {
                listener(event);
            }
        };
        let watch = Self::watch(self, caller_id, tell, Some(project_ids));
        Box::new(move || {
            watch.stop();
            listening
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
        })
    }
}
