//! The page of the main window, which lives in the window's program. The core drives it over the line of the browser panes.

use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_browser_cdp::{
    CpuSpeedLimit, DiskShotFiles, HostGapMark, Machine, PageDriver, ShotFolder, WindowState,
};
use kangentic_browser_pane_link::MAIN_WINDOW;
use kangentic_browser_sessions::pane_page::own_page;
use kangentic_devtools::server::app::MainWindow;
use kangentic_ipc_handlers::app::OpenProject as _;
use tokio::runtime::Handle;
use tokio::sync::watch;

use crate::core::desktop::Desktop;
use crate::core::shared::OpenNow;
use crate::core::window_link::WindowLink;
use crate::window_messages::Happened;

/// The window's program answers at once. In the test container its browser has to start first.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Held {
    window: Option<MainWindow>,
    /// The inspection server runs, so a page that comes is attached to.
    is_wanted: bool,
    /// Counts the windows, so an answer for one that is gone is dropped.
    turn: u64,
}

/// The page, while there is one. A window can close and open again while the core runs.
#[derive(Default)]
pub struct PageOfTheWindow {
    held: Mutex<Held>,
    /// Told after each change of what is wanted and of the window.
    changes: watch::Sender<()>,
}

impl PageOfTheWindow {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn window(&self) -> Option<MainWindow> {
        self.held().window.clone()
    }

    pub fn driver(&self) -> Option<PageDriver> {
        self.held()
            .window
            .as_ref()
            .map(|window| window.page.clone())
    }

    /// Attaches to the page or lets go of it, also to one that comes later.
    pub fn attach(&self, is_wanted: bool) {
        let driver = {
            let mut held = self.held();
            held.is_wanted = is_wanted;
            held.window.as_ref().map(|window| window.page.clone())
        };
        match driver {
            Some(driver) if is_wanted => {
                driver.attach();
            }
            Some(driver) => driver.detach(),
            None => {}
        }
        self.changes.send_replace(());
    }

    fn next_turn(&self) -> u64 {
        let turn = {
            let mut held = self.held();
            held.window = None;
            held.turn += 1;
            held.turn
        };
        self.changes.send_replace(());
        turn
    }

    /// Waits until the page of this window is wanted once more. False when the window has gone.
    async fn is_wanted_again(&self, turn: u64, changes: &mut watch::Receiver<()>) -> bool {
        while changes.changed().await.is_ok() {
            let held = self.held();
            if held.turn != turn {
                return false;
            }
            if held.is_wanted {
                return true;
            }
        }
        false
    }

    fn came(&self, turn: u64, window: MainWindow) {
        let driver = window.page.clone();
        let is_wanted = {
            let mut held = self.held();
            if held.turn != turn {
                return;
            }
            held.window = Some(window);
            held.is_wanted
        };
        if is_wanted {
            driver.attach();
        }
    }
}

/// `getProjectRoot`: the folder the app was started for, and else the open project.
#[derive(Clone)]
pub struct FolderOfTheApp {
    pub started_for: Option<String>,
    pub open: OpenNow,
}

impl FolderOfTheApp {
    pub fn path(&self) -> Option<String> {
        self.started_for.clone().or_else(|| self.open.path())
    }
}

/// This computer for the driver of the main page. Its pictures go below the folder of the app.
struct ThisComputer(FolderOfTheApp);

impl Machine for ThisComputer {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::Unknown
    }

    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }

    fn shot_folder(&self) -> Option<ShotFolder> {
        let root = self.0.path()?;
        Some(ShotFolder::new(root.as_ref(), Arc::new(DiskShotFiles)))
    }
}

/// Asks for the page of one window until it has it. A page that was not given is asked for again when the server is turned
/// on once more, as the original attaches then.
async fn adopt(
    page: Arc<PageOfTheWindow>,
    turn: u64,
    link: WindowLink,
    folder: FolderOfTheApp,
    runtime: Handle,
) {
    let mut changes = page.changes.subscribe();
    loop {
        if let Some(window) = taken(&link, &folder, &runtime).await {
            return page.came(turn, window);
        }
        if !page.is_wanted_again(turn, &mut changes).await {
            return;
        }
    }
}

async fn taken(link: &WindowLink, folder: &FolderOfTheApp, runtime: &Handle) -> Option<MainWindow> {
    let standing = link.clone();
    let state = move || {
        let standing = standing.standing(None)?;
        Some(WindowState {
            minimized: standing.minimized,
            visible: true,
        })
    };
    let taking = own_page(
        |client| link.panes.adopt(MAIN_WINDOW, client),
        Box::new(state),
        runtime.clone(),
    );
    let surface = match tokio::time::timeout(PATIENCE, taking).await {
        Ok(Ok(surface)) => Arc::new(surface),
        Ok(Err(refused)) => {
            tracing::warn!("[devtools] the page cannot be inspected: {refused}");
            return None;
        }
        Err(_) => {
            tracing::warn!("[devtools] the window's program did not give its page");
            return None;
        }
    };
    let machine = Arc::new(ThisComputer(folder.clone()));
    let page = PageDriver::new(surface.clone(), machine, runtime.clone());
    Some(MainWindow { page, surface })
}

/// Takes the page of each main window that opens, for as long as that window is there.
pub fn follow(
    page: &Arc<PageOfTheWindow>,
    desktop: &Desktop,
    link: &WindowLink,
    folder: &FolderOfTheApp,
    runtime: &Handle,
) {
    // Only WebView2 lets the program around a page speak the protocol of the tools. Another window's program refuses, and
    // the one of the test container gives the page of its Chromium.
    let (opened, link, folder, runtime) = (
        Arc::clone(page),
        link.clone(),
        folder.clone(),
        runtime.clone(),
    );
    desktop.on_opened(Rc::new(move || {
        let turn = opened.next_turn();
        let adopting = adopt(
            Arc::clone(&opened),
            turn,
            link.clone(),
            folder.clone(),
            runtime.clone(),
        );
        tokio::task::spawn_local(adopting);
    }));
    let closed = Arc::clone(page);
    desktop.on_happened(Rc::new(move |of_page, what| {
        if of_page.is_none() && what == Happened::Closed {
            closed.next_turn();
        }
    }));
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use kangentic_ipc_task_handlers::projects::ShownProject as _;

    use super::*;

    /// The answer when it is there without a change more.
    async fn at_once<T>(waiting: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            answer = waiting => Some(answer),
            () = std::future::ready(()) => None,
        }
    }

    #[tokio::test]
    async fn a_page_that_was_not_given_is_asked_for_when_the_server_is_turned_on_again() {
        let page = PageOfTheWindow::default();
        let turn = page.next_turn();
        let mut changes = page.changes.subscribe();
        assert_eq!(
            at_once(page.is_wanted_again(turn, &mut changes)).await,
            None
        );
        page.attach(false);
        assert_eq!(
            at_once(page.is_wanted_again(turn, &mut changes)).await,
            None
        );
        page.attach(true);
        assert_eq!(
            at_once(page.is_wanted_again(turn, &mut changes)).await,
            Some(true)
        );
        // Once for each time, so a window that keeps refusing is not asked without an end.
        assert_eq!(
            at_once(page.is_wanted_again(turn, &mut changes)).await,
            None
        );
    }

    #[tokio::test]
    async fn nobody_waits_for_the_page_of_a_window_that_has_gone() {
        let page = PageOfTheWindow::default();
        let turn = page.next_turn();
        let mut changes = page.changes.subscribe();
        page.attach(true);
        page.next_turn();
        assert_eq!(
            at_once(page.is_wanted_again(turn, &mut changes)).await,
            Some(false)
        );
    }

    #[test]
    fn the_folder_the_app_was_started_for_stands_before_the_open_project() {
        let open = OpenNow::default();
        let folder = |started_for: Option<&str>| FolderOfTheApp {
            started_for: started_for.map(str::to_owned),
            open: open.clone(),
        };
        assert_eq!(folder(None).path(), None);
        open.show("one", "/projects/copy");
        assert_eq!(folder(None).path().as_deref(), Some("/projects/copy"));
        assert_eq!(
            folder(Some("/worktrees/7")).path().as_deref(),
            Some("/worktrees/7")
        );
    }
}
