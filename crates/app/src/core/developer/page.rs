//! The page of the main window, which lives in the window's program. The core drives it over the line of the browser panes.

use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_app_messages::app::OpenProject as _;
use kangentic_browser_driver::{
    CpuSpeedLimit, DiskShotFiles, HostGapMark, Machine, PageDriver, ShotFolder, WindowState,
};
use kangentic_browser_sessions::pane_page::own_page;
use kangentic_devtools::server::app::MainWindow;
use kangentic_pane_link::MAIN_WINDOW;
use tokio::runtime::Handle;

use crate::core::desktop::Desktop;
use crate::core::shared::OpenNow;
use crate::core::window_link::WindowLink;
use crate::window_messages::Happened;

/// The window's program answers at once. In the test container it never does, because no page is there.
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
pub struct PageOfTheWindow(Mutex<Held>);

impl PageOfTheWindow {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn window(&self) -> Option<MainWindow> {
        self.held().window.clone()
    }

    pub fn driver(&self) -> Option<PageDriver> {
        self.held().window.as_ref().map(|window| window.page.clone())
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
    }

    fn next_turn(&self) -> u64 {
        let mut held = self.held();
        held.window = None;
        held.turn += 1;
        held.turn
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

/// This computer for the driver of the main page. Its pictures go below the open project.
struct ThisComputer(OpenNow);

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

async fn adopt(page: Arc<PageOfTheWindow>, turn: u64, link: WindowLink, open: OpenNow, runtime: Handle) {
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
    let taken = match tokio::time::timeout(PATIENCE, taking).await {
        Ok(Ok(taken)) => Arc::new(taken),
        Ok(Err(refused)) => return tracing::warn!("[devtools] the page cannot be inspected: {refused}"),
        Err(_) => return tracing::warn!("[devtools] the window's program did not give its page"),
    };
    let driver = PageDriver::new(taken.clone(), Arc::new(ThisComputer(open)), runtime);
    page.came(
        turn,
        MainWindow {
            page: driver,
            surface: taken,
        },
    );
}

/// Takes the page of each main window that opens, for as long as that window is there.
pub fn follow(
    page: &Arc<PageOfTheWindow>,
    desktop: &Desktop,
    link: &WindowLink,
    open: &OpenNow,
    runtime: &Handle,
) {
    // Only WebView2 lets the program around a page speak the protocol of the tools.
    if !Platform::current().is_windows() {
        return;
    }
    let (opened, link, open, runtime) = (Arc::clone(page), link.clone(), open.clone(), runtime.clone());
    desktop.on_opened(Rc::new(move || {
        let turn = opened.next_turn();
        let adopting = adopt(
            Arc::clone(&opened),
            turn,
            link.clone(),
            open.clone(),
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
