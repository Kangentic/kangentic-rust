//! The board's page over the stores of the test app, for the list of completed tasks. What the stores of the test
//! app do not have comes from the pages of `ui-board`.

use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_ui_board::board_page::{BoardPage, BoardParts, use_board_page_provider};
use kangentic_ui_board::browser_page::BrowserMicrotasks;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::Store;
use kangentic_ui_stores::backlog::Backlog;
use kangentic_ui_stores::pop_out::PopOuts;
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica};
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::workflows::Workflows;
use kangentic_ui_stores::workflows_page::WorkflowsPage;
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, show_store};
use kangentic_ui_utils_board::board::activity_reason_start::ReasonStarts;

use super::FakeApp;
use main_process::MainProcess;
use others::Others;
use quiet::{AlwaysHere, Quiet};

#[path = "../../../board/examples/pages/app/others.rs"]
mod others;
#[path = "../../../board/examples/pages/app/quiet.rs"]
mod quiet;

/// What stands in for the main process in the window of `ui-board`'s pages. Only what is asked of a session goes
/// through here, and that is written down with everything else.
mod main_process {
    use std::future::pending;
    use std::rc::Rc;

    use kangentic_ui_stores_board::window::Answer;
    use serde_json::Value;

    use super::super::dialogs::FakeWindow;

    pub struct MainProcess(pub Rc<FakeWindow>);

    impl MainProcess {
        pub fn tell(&self, name: &'static str, what: Value) {
            self.0.asked.borrow_mut().push((name, what));
        }

        /// No walk waits for one of these answers.
        pub fn answer<T: 'static>(&self, name: &'static str, asked: Value) -> Option<Answer<T>> {
            self.tell(name, asked);
            Some(Box::pin(pending()))
        }
    }
}

/// The time the recordings were made at. A page has its own clock, which the walk runs.
fn held_time() -> Option<LocalTime> {
    const RECORDED_AT: f64 = 1_793_610_600_000.0;
    (!cfg!(target_family = "wasm")).then(|| LocalTime {
        zone: TimeZone::UTC,
        ..LocalTime::at(RECORDED_AT)
    })
}

fn board_page(app: &FakeApp) -> BoardPage {
    let window = app.dialogs.window.clone();
    let quiet = Rc::new(Quiet::here(
        0.0,
        Vec::new(),
        Rc::new(MainProcess(window.clone())),
    ));
    let stores = &app.app;
    let sessions = stores.sessions.clone();
    let pop_outs = PopOuts::new(Store::default(), quiet.clone());
    let neighbors = SessionNeighbors {
        configs: stores.configs.clone(),
        updater: Updater::new(Store::default(), quiet.clone()),
        reasons: Rc::new(ReasonStarts::default()),
    };
    let session_replica = SessionReplica::new(sessions.clone(), quiet.clone(), neighbors);
    let workflows = Workflows::new(Store::default(), quiet.clone(), session_replica.clone());
    let others = Rc::new(Others {
        time: held_time(),
        ..Others::default()
    });
    let page = BoardPage::new(BoardParts {
        core: Core::new(app.core.clone()),
        window,
        sessions: Sessions::new(sessions, quiet.clone()),
        backlog: Backlog::new(Store::default(), quiet.clone(), stores.board.clone()),
        board: stores.board.clone(),
        workflows_page: WorkflowsPage::new(
            Store::default(),
            quiet.clone(),
            (workflows.clone(), pop_outs.clone()),
        ),
        workflows,
        ssh: stores.hosts.clone(),
        projects: stores.projects.clone(),
        session_updates: SessionUpdates::new(
            quiet.clone(),
            Rc::new(PageTimers::default()),
            Rc::new(BrowserMicrotasks::here()),
            Rc::new(AlwaysHere),
        ),
        session_replica,
        configs: stores.configs.clone(),
        toasts: stores.toasts.clone(),
        pop_outs,
        others: others.clone(),
    });
    others.page.replace(Some(page.clone()));
    quiet.page.replace(Some(page.clone()));
    page
}

/// Gives a component below the board's page, and shows its two stores.
pub fn provide(app: &FakeApp) {
    let page = use_board_page_provider(|| board_page(app));
    // Kept as long as the page.
    use_hook(|| {
        let sessions = show_store(page.sessions.store(), &SESSIONS);
        Rc::new((sessions, show_store(page.board.store(), &BOARD)))
    });
}
