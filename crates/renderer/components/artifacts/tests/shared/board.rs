//! The board's page over the stores of the test app, for the mark in the Designer's bar: its tip asks the board for the
//! time. What the stores of the test app do not have comes from the pages of `ui-board`.

use std::rc::Rc;

use jiff::tz::TimeZone;
use kangentic_ui_board::board_page::{BoardPage, BoardParts, use_board_page_provider};
use kangentic_ui_board::browser_page::BrowserMicrotasks;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_stores::Store;
use kangentic_ui_stores::backlog::Backlog;
use kangentic_ui_stores::pop_out::PopOuts;
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::workflows::Workflows;
use kangentic_ui_stores::workflows_page::WorkflowsPage;
use kangentic_ui_stores_board::board::Board;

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

    use kangentic_ui_stores::window::Answer;
    use serde_json::Value;

    use super::super::FakeWindow;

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
    /// 2026-12-05T10:00:00Z
    const RECORDED_AT: f64 = 1_796_464_800_000.0;
    (!cfg!(target_family = "wasm")).then(|| LocalTime {
        zone: TimeZone::UTC,
        ..LocalTime::at(RECORDED_AT)
    })
}

fn board_page(app: &FakeApp) -> BoardPage {
    let window = app.window.clone();
    let quiet = Rc::new(Quiet::here(
        0.0,
        Vec::new(),
        Rc::new(MainProcess(window.clone())),
    ));
    let stores = &app.app;
    let board = Board::new(
        stores.board.clone(),
        stores.sessions.store().clone(),
        quiet.clone(),
    );
    let pop_outs = PopOuts::new(Store::default(), quiet.clone());
    let workflows = Workflows::new(Store::default(), quiet.clone(), stores.replica.clone());
    let others = Rc::new(Others {
        time: held_time(),
        ..Others::default()
    });
    let page = BoardPage::new(BoardParts {
        core: stores.core.clone(),
        window,
        sessions: stores.sessions.clone(),
        backlog: Backlog::new(Store::default(), quiet.clone(), board.clone()),
        board,
        workflows_page: WorkflowsPage::new(
            Store::default(),
            quiet.clone(),
            (workflows.clone(), pop_outs.clone()),
        ),
        workflows,
        ssh: SshHosts::new(Store::default(), quiet.clone(), stores.projects.clone()),
        projects: stores.projects.clone(),
        session_updates: SessionUpdates::new(
            quiet.clone(),
            Rc::new(PageTimers::default()),
            Rc::new(BrowserMicrotasks::here()),
            Rc::new(AlwaysHere),
        ),
        session_replica: stores.replica.clone(),
        configs: stores.configs.clone(),
        toasts: stores.toasts.clone(),
        pop_outs,
        others: others.clone(),
    });
    others.page.replace(Some(page.clone()));
    quiet.page.replace(Some(page.clone()));
    page
}

/// Gives a component below the board's page.
pub fn provide(app: &FakeApp) {
    use_board_page_provider(|| board_page(app));
}
