//! Reports a failure a screen recovered from: a board that did not load, a card that did not open.
//!
//! Nothing is sent until the window gives a sink, which it does only when error reporting is on. A report
//! holds fixed words and a copy of the error with no path and no text a user wrote.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts, HandledErrorCopy, error_name_of, path_free_copy,
};
use kangentic_shared_content::error_reporting::ipc_rejection::is_ipc_rejection_main_saw;
use serde::Serialize;

/// The most different failures one run reports.
const MAX_RENDERER_FAILURE_KEYS: usize = 25;

/// What a report is found by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailureTags {
    pub source: &'static str,
    pub area: &'static str,
    pub op: &'static str,
    pub error_name: String,
}

/// One report, as the sink sends it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RendererFailure {
    pub error: HandledErrorCopy,
    pub tags: FailureTags,
    pub contexts: HandledErrorContexts,
    pub fingerprint: [String; 4],
}

pub type RendererFailureSink = Rc<dyn Fn(RendererFailure)>;

/// The window's reports. Each area, operation and class of error is reported once in a run.
pub struct RendererFailures {
    sink: RefCell<Option<RendererFailureSink>>,
    reported: RefCell<HashSet<(&'static str, &'static str, String)>>,
    stack_here: Box<dyn Fn() -> String>,
}

impl fmt::Debug for RendererFailures {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = formatter.debug_struct("RendererFailures");
        fields
            .field("reported", &self.reported)
            .finish_non_exhaustive()
    }
}

impl RendererFailures {
    /// `stack_here` gives the stack at the call, for a caught value that brings none.
    #[must_use]
    pub fn new(stack_here: impl Fn() -> String + 'static) -> Self {
        Self {
            sink: RefCell::default(),
            reported: RefCell::default(),
            stack_here: Box::new(stack_here),
        }
    }

    /// Sets what sends the reports. `None` stops them.
    pub fn set_sink(&self, sink: Option<RendererFailureSink>) {
        self.sink.replace(sink);
    }

    /// Reports one failure. `area` and `op` are fixed words such as `board` and `load`, never a title or a
    /// path, and `contexts` hold fixed facts. Gives whether it sent a report.
    pub fn report_renderer_failure(
        &self,
        area: &'static str,
        op: &'static str,
        error: &CaughtError,
        contexts: HandledErrorContexts,
    ) -> bool {
        let Some(sink) = self.sink.borrow().clone() else {
            return false;
        };
        if is_expected(error) {
            return false;
        }
        let name = error_name_of(error).to_owned();
        {
            let mut reported = self.reported.borrow_mut();
            let is_full = reported.len() >= MAX_RENDERER_FAILURE_KEYS;
            if is_full || !reported.insert((area, op, name.clone())) {
                return false;
            }
        }
        sink(RendererFailure {
            error: path_free_copy(&format!("{area}_{op}"), error, &(self.stack_here)()),
            fingerprint: ["renderer".into(), area.into(), op.into(), name.clone()],
            tags: FailureTags {
                source: "renderer",
                area,
                op,
                error_name: name,
            },
            contexts,
        });
        true
    }

    /// Forgets what this run reported. For tests.
    pub fn reset_renderer_failure_reports(&self) {
        self.reported.borrow_mut().clear();
    }
}

/// Whether the failure is nobody's fault, or the core has seen it already.
fn is_expected(error: &CaughtError) -> bool {
    if !error.seen.is_no() {
        return true;
    }
    let Some(name) = error.name.as_deref() else {
        return false;
    };
    matches!(
        name,
        "AbortError" | "RefusalError" | "UserConfigurationError"
    ) || is_ipc_rejection_main_saw(&error.message)
        || (name == "TypeError" && is_network_message(&error.message))
}

/// The browser's words for no network or a server that is down. A part of the app that did not load opens
/// with the same words, and is a broken install.
fn is_network_message(message: &str) -> bool {
    let fetch = message.strip_prefix("Failed to fetch");
    fetch.is_some_and(|rest| !rest.starts_with(" dynamically imported module"))
        || message.starts_with("NetworkError")
        || message.starts_with("Load failed")
}
