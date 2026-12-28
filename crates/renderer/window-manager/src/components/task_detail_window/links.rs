//! The Kangentic browser that the task's links open in.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use kangentic_artifact_viewer::bridge::messages::browser::NavigatePopOut;
use kangentic_ui_hooks::use_link_opener::Links;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_text::terminal_links::link_targets::TerminalLinkBrowser;

use crate::app::WindowsApp;

/// Where a link of the task goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkPlace {
    /// The task's pane, in a window of its own. It is on screen whatever this window does.
    PoppedOut,
    /// The pane in this window.
    Here,
}

impl LinkPlace {
    /// `None` while the pane cannot show, or would show out of sight.
    pub(super) const fn of(
        can_show_browser: bool,
        is_popped_out: bool,
        is_dormant: bool,
    ) -> Option<Self> {
        match (can_show_browser, is_popped_out, is_dormant) {
            (true, true, _) => Some(Self::PoppedOut),
            (true, false, false) => Some(Self::Here),
            _ => None,
        }
    }
}

/// Opens a link in the pane that is a window of its own, or in the default browser when that window is gone.
pub(super) fn open_in_pop_out(
    app: &WindowsApp,
    links: &Links,
    project_id: &str,
    task_id: &str,
    url: String,
) {
    let relayed = app.ask(NavigatePopOut {
        project_id: project_id.to_owned(),
        owner_key: task_id.to_owned(),
        url: url.clone(),
    });
    let (host, open_external) = (Rc::clone(&app.host), Rc::clone(&links.open_external));
    let open_outside_unless_relayed = async move {
        let relayed = relayed.await;
        if let Err(error) = &relayed {
            host.report_failure("browser", "pop_out_link", error);
        }
        if !relayed.unwrap_or_default() {
            open_external(&url);
        }
    };
    app.host.spawn(open_outside_unless_relayed.boxed_local());
}

struct WindowBrowser {
    screens: Screens,
    open: Callback<String>,
}

impl TerminalLinkBrowser for WindowBrowser {
    fn open(&self, url: &str) {
        let _screens = self.screens.enter();
        self.open.call(url.to_owned());
    }
}

/// Offers the browser of the window to the links that know the task only by its id, such as its pull request.
pub(super) fn use_task_link_browser(
    task_id: &str,
    place: Option<LinkPlace>,
    open: Callback<String>,
) {
    let links = use_context::<Links>();
    let screens = use_hook(Screens::here);
    use_effect_on((place, task_id.to_owned()), move |(place, task_id)| {
        place.map(|_| {
            let browser = WindowBrowser { screens, open };
            links.browsers.register(task_id, Rc::new(browser))
        })
    });
}
