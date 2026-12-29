//! What this crate asks of usage analytics and error reports, which another crate owns.

use indexmap::IndexMap;
use serde_json::{Map, Value};

/// One call of `reportHandledError(error, tags, contexts, fingerprint)`.
#[derive(Debug, Clone, PartialEq)]
pub struct HandledError {
    /// The error's message.
    pub message: String,
    /// Short fixed words.
    pub tags: IndexMap<String, String>,
    /// Named groups of facts.
    pub contexts: Map<String, Value>,
    /// What the report is grouped by.
    pub fingerprint: Vec<String>,
}

/// `trackEvent`, `reportHandledError` and `redactEventText` of `src/main/analytics/`.
pub trait Telemetry: Send + Sync {
    /// `trackEvent(name, properties)`
    fn track_event(&self, name: &str, properties: Map<String, Value>);

    /// `reportHandledError(error, tags, contexts, fingerprint)`
    fn report_handled_error(&self, report: HandledError);

    /// `redactEventText(text)`: the text without home folders, project folders and task titles.
    fn redact_event_text(&self, text: &str) -> String;

    /// A worker ended by itself. The original needs no such call, because the crash handler of Electron sees each of them.
    fn worker_ended(&self, _service: &str, _exit_code: Option<i64>) {}
}
