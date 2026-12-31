//! Hands the errors that the page got over to the core, which sends them with its own. What nobody caught goes another way
//! (`page/log.rs`).

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_ui_app::browser_page::{PageWork, deep_stack};
use kangentic_ui_app::error_reporting::{
    ErrorReport, ErrorReporting, ErrorService, ReportTags, ReportedError, ServiceOptions,
};
use kangentic_ui_common::faults::Faults;
use kangentic_ui_kit::link::Core;
use kangentic_ui_utils_board::page::Spawn as _;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;

use crate::messages::PageFailed;
use crate::page::log::say_window_kind;

/// What a part we wrote ourselves says when something in it went wrong. Each fault is logged and reported once in a
/// run, because a part may tell the same one at every frame. So the window makes this once.
pub fn faults_of_parts(failures: &Rc<RendererFailures>) -> Faults {
    let (failures, logged) = (Rc::clone(failures), RefCell::new(HashSet::new()));
    Faults::new(move |part, fault| {
        if logged.borrow_mut().insert((part, fault)) {
            tracing::error!(part, fault, "a part of the page went wrong");
        }
        let error = CaughtError {
            name: Some("Error".to_owned()),
            message: format!("{part} {fault}"),
            ..CaughtError::default()
        };
        failures.report_renderer_failure(part, fault, &error, HandledErrorContexts::new());
    })
}

/// Adds what every report of this window says.
type AddTags = Box<dyn Fn(&mut ReportTags)>;

struct CoreReports {
    core: Core,
    /// None in a window that was not told that there are reports. Nothing leaves the page then.
    before_send: OnceCell<AddTags>,
}

/// The one of the page.
pub fn page_reporting(core: Core) -> ErrorReporting {
    ErrorReporting::new(Rc::new(CoreReports {
        core,
        before_send: OnceCell::new(),
    }))
}

impl ErrorService for CoreReports {
    /// The core has no steps of the page to send, so `before_breadcrumb` is asked for none.
    fn start(&self, options: ServiceOptions) -> Result<(), Box<CaughtError>> {
        let mut tags = ReportTags::new();
        (options.before_send)(&mut tags);
        if let Some(kind) = tags.get("window_kind") {
            say_window_kind(kind);
        }
        // A page starts it once.
        let _ = self.before_send.set(options.before_send);
        Ok(())
    }

    fn capture(&self, mut report: ErrorReport) {
        let Some(before_send) = self.before_send.get() else {
            return;
        };
        before_send(&mut report.tags);
        let error = match report.error {
            ReportedError::Caught(error) => error,
            ReportedError::Copy(copy) => CaughtError {
                name: Some(copy.name),
                message: copy.message,
                // The copy knows only the stacks of Chromium, and finds no frame in one of WebKit.
                stack: Some(if copy.stack.contains("\n") {
                    copy.stack
                } else {
                    deep_stack()
                }),
                ..CaughtError::default()
            },
        };
        let failed = PageFailed {
            error,
            tags: report.tags,
            contexts: report.contexts,
            fingerprint: report.fingerprint,
        };
        let core = self.core.clone();
        PageWork.spawn(Box::pin(async move {
            // report-ok: a report that does not reach the core is lost, and another one of it would be too.
            let _ = core.request(&failed).await;
        }));
    }
}
