//! What every diff viewer of the app shares: who reports its errors, and who ends its comparison.
//!
//! The original's viewer is the Monaco editor. The port draws its own, in the crate of the Changes panel, so
//! what `monacoConfig.ts` does for Monaco alone has no counterpart: starting its five workers by language,
//! handing the library to its React wrapper, undoing an earlier load after a live update, and `window.__monaco`
//! for tests.

pub mod monaco_diff_view_model;
pub mod monaco_error_funnel;

use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_utils_board::page::Clock;

use crate::error_reporting::ErrorReporting;
use monaco_diff_view_model::{DiffEditor, dispose_view_model_with_editor};
use monaco_error_funnel::MonacoErrorFunnel;

/// What `monacoConfig.ts` sets up, once for a window.
#[derive(Clone)]
pub struct DiffViewers {
    pub errors: Rc<MonacoErrorFunnel>,
}

impl DiffViewers {
    /// `throw_later` gets each error that nobody here knows, to show it as one nobody caught. `stack_here` gives
    /// the stack at the call: [`deep_stack`](crate::browser_page::deep_stack).
    #[must_use]
    pub fn new(
        reporting: ErrorReporting,
        clock: Rc<dyn Clock>,
        throw_later: impl Fn(&CaughtError) + 'static,
        stack_here: impl Fn() -> String + 'static,
    ) -> Self {
        let report = move |error: &CaughtError, tags, contexts| {
            reporting.report_handled_renderer_error(error.clone(), tags, contexts, None);
        };
        Self {
            errors: Rc::new(MonacoErrorFunnel::new(
                clock,
                throw_later,
                report,
                stack_here,
            )),
        }
    }

    /// `onDidCreateDiffEditor`. Each viewer calls it as soon as it exists, before it shows anything.
    pub fn created(&self, editor: &Rc<dyn DiffEditor>) {
        dispose_view_model_with_editor(editor);
    }
}
