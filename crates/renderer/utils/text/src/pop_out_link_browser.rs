//! Opens a terminal's link in a Browser pane that is in a window of its own.

use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;

use crate::terminal_links::link_targets::TerminalLinkBrowser;

/// The Browser panes that are in windows of their own.
pub trait PopOutBrowsers {
    /// Loads the URL in the pane of `owner_key`, a task or a Command Terminal. False when it has no such window.
    fn navigate_pop_out(
        &self,
        project_id: &str,
        owner_key: &str,
        url: &str,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>>;
}

/// The browser of one owner. A link that does not get there goes to `open_external`, so no click is lost.
#[derive(Clone)]
pub struct PopOutLinkBrowser {
    pub browsers: Rc<dyn PopOutBrowsers>,
    pub spawn: Rc<dyn Spawn>,
    pub failures: Rc<RendererFailures>,
    pub project_id: String,
    pub owner_key: String,
    /// Opens the default browser.
    pub open_external: Rc<dyn Fn(&str)>,
}

impl TerminalLinkBrowser for PopOutLinkBrowser {
    fn open(&self, url: &str) {
        let relaying = self
            .browsers
            .navigate_pop_out(&self.project_id, &self.owner_key, url);
        let (failures, open_external) = (Rc::clone(&self.failures), Rc::clone(&self.open_external));
        let url = url.to_owned();
        let open_outside_unless_relayed = relaying.map(move |relayed| {
            if let Err(error) = &relayed {
                let contexts = HandledErrorContexts::default();
                failures.report_renderer_failure("browser", "pop_out_link", error, contexts);
            }
            if !relayed.unwrap_or_default() {
                open_external(&url);
            }
        });
        self.spawn.spawn(open_outside_unless_relayed.boxed_local());
    }
}
