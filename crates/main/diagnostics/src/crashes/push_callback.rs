//! Reports a listener of a page that failed when the app pushed it something.

use std::sync::Arc;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_shared_types::{CrashRecord, CrashRecordSource};
use serde_json::Value;

/// `/^(?:[A-Za-z]+\.)?on[A-Z][A-Za-z]*$/`: `onOpen` or `config.onChanged`.
fn is_api_method(method: &str) -> bool {
    let is_word = |word: &str| word.bytes().all(|byte| byte.is_ascii_alphabetic());
    let (area, name) = method.split_once('.').unwrap_or(("app", method));
    let event = name.strip_prefix("on").unwrap_or_default();
    !area.is_empty()
        && is_word(area)
        && is_word(event)
        && event.starts_with(|first: char| first.is_ascii_uppercase())
}

/// Sends one report for each method and class of error.
pub struct PushCallbackReports(ChokepointReporter);

impl PushCallbackReports {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self(ChokepointReporter::new("preload_callback", reports))
    }

    /// `reportPushCallbackRecord(record)`: the class of the error and its frames, and never its message.
    /// Answers whether a report was sent.
    pub fn report(&self, record: &CrashRecord) -> bool {
        if record.source.known() != Some(CrashRecordSource::Preload) {
            return false;
        }
        let context = |name: &str| record.context.as_ref()?.get(name).and_then(Value::as_str);
        let Some(method) = context("pushCallback").filter(|method| !method.is_empty()) else {
            return false;
        };
        let mut facts = Facts::default();
        facts.error.name = Some(context("errorName").unwrap_or("Error").to_owned());
        facts.error.stack = record.stack.clone().filter(|stack| !stack.is_empty());
        let method = if is_api_method(method) {
            method
        } else {
            "unknown"
        };
        let details = ChokepointDetails {
            tags: [("method".to_owned(), method.to_owned())].into(),
            fingerprint: Some(vec!["preload-callback".to_owned(), method.to_owned()]),
            ..ChokepointDetails::default()
        };
        self.0.report(&Caught::new(facts, None), details)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_name_of_a_method_that_takes_a_listener() {
        for method in ["onOpen", "config.onChanged", "a.onA"] {
            assert!(is_api_method(method), "{method}");
        }
        for method in [
            "",
            "on",
            "onopen",
            ".onOpen",
            "a.b.onOpen",
            "a1.onOpen",
            "onOpen1",
            "config.",
            "xonOpen",
            "C:/Users/dev/a.js",
        ] {
            assert!(!is_api_method(method), "{method}");
        }
    }
}
