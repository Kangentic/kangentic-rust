//! The ways a Browser pane closes for good. Hiding one keeps its page.

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::browser::{
    ClearTaskUrl, CloseOffscreenSurface, ClosePaneByUser,
};
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_stores_board::window::Window;
use kangentic_ui_stores_board::{Running, Sessions, start};

use crate::app::BrowserApp;

/// The user closes a task's browser: its page ends and gives its memory back.
///
/// The main process hears of it before the pane goes, so that it does not keep the page alive out of sight for the
/// agent. A page that is out of sight already has no pane to close, and the main process ends it. The address stays
/// saved for the next time.
///
/// `project_id` is the project of the task, not the open one.
pub fn close_browser_for_task(
    core: &Core,
    window: &Rc<dyn Window>,
    sessions: &Sessions,
    task_id: String,
    project_id: Option<String>,
) -> Running<()> {
    let (core, runs, sessions) = (core.clone(), Rc::clone(window), sessions.clone());
    start(|rest| window.spawn(rest), async move {
        let guest = sessions.get().browser_guest_tasks.get(&task_id).copied();
        if let Some(guest) = guest {
            let message = ClosePaneByUser {
                web_contents_id: guest.into(),
            };
            // The main process reports its own failures. It still lets go of the page when the pane does.
            drop(ask(&core, |rest| runs.spawn(rest), message).await);
        }
        if sessions.get().browser_offscreen_tasks.contains(&task_id) {
            let message = CloseOffscreenSurface {
                task_id: task_id.clone(),
                project_id,
            };
            // As above. The page then ends with its session.
            drop(ask(&core, |rest| runs.spawn(rest), message).await);
        }
        sessions.set_browser_open(&task_id, false, &BrowserOpenOptions::default());
    })
}

/// The page is gone while its pane still shows, most often because it closed itself. The pane closes like a tab.
pub fn close_browser_for_dead_guest(app: &BrowserApp, task_id: &str) {
    app.sessions
        .set_browser_open(task_id, false, &BrowserOpenOptions::default());
}

/// Forgets the address of a page that closed itself. The main process does that too, but not for a page that closed
/// before the pane could register it.
pub fn forget_url_of_closed_page(
    app: &BrowserApp,
    task_id: &str,
    project_id: Option<&str>,
) -> Running<()> {
    let forgets = app.ask(ClearTaskUrl {
        task_id: task_id.to_owned(),
        project_id: project_id.map(str::to_owned),
    });
    // The main process reports its own failures. Then the next open loads that address again.
    app.start(async move { drop(forgets.await) })
}
