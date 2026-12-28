//! The Browser panes in the windows of this program. The core opens and drives them (`core/panes/`), over the line of
//! `kangentic-browser-pane-link`. The page that shows one says where it goes, and says it here, because a pane that waited for
//! the core would come behind the page as it moves.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use kangentic_browser_pane::{PaneSystem, Rect, Tint, WindowHandle, WindowThread};
use kangentic_browser_pane_link::{Back, PaneAsked, PaneNews, PaneServer, Saying, window_of_page};
use kangentic_core_link::Request as _;
use kangentic_run_guard::RunGuard;
#[cfg(not(target_os = "macos"))]
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use tauri::{AppHandle, State, WebviewWindow};

use crate::pages::{Opening, Pages};
use crate::pane_messages::{PagePanePlace, PagePaneTint, PixelRect};
use crate::window_messages::PanesSaid;

/// The folder of the browser that draws the app, in the data folder. Live updates have the same one, because the core
/// looks in it for what the panes have kept, and does not know which of the two opened the window.
pub const BROWSER_FOLDER: &str = "browser";

/// The folder of the browser that draws the panes. On Windows it is the app's own.
const PANES_FOLDER: &str = if cfg!(windows) {
    BROWSER_FOLDER
} else {
    "panes"
};

/// The panes of a window. This is the one function that names their browser: on Windows the app's own, and elsewhere our
/// Chromium. On macOS that is in this program, and on Linux in one that lies with the app's other files.
fn panes_of(
    opening: &Opening,
    guard: &RunGuard,
    thread: Arc<dyn WindowThread>,
) -> Arc<dyn PaneSystem> {
    #[cfg(windows)]
    {
        let _ = guard;
        opening.app_browser.panes(thread)
    }
    #[cfg(not(windows))]
    chromium_panes(guard, thread, opening.without_graphics_card)
}

#[cfg(target_os = "macos")]
fn chromium_panes(
    guard: &RunGuard,
    thread: Arc<dyn WindowThread>,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    let folder = guard.data_dir().join(PANES_FOLDER);
    kangentic_chromium_pane::app_panes(thread, folder, without_graphics_card)
}

#[cfg(target_os = "linux")]
fn chromium_panes(
    guard: &RunGuard,
    thread: Arc<dyn WindowThread>,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    let folder = guard.data_dir().join(PANES_FOLDER);
    let program = crate::shipped::chromium_program();
    kangentic_chromium_pane::chromium_panes_with(thread, folder, program, without_graphics_card)
}

pub struct ThreadOfWindows(pub AppHandle);

impl WindowThread for ThreadOfWindows {
    fn run(&self, work: Box<dyn FnOnce() + Send>) {
        // It fails once the program ends, and drops the work, as it has to.
        let _ = self.0.run_on_main_thread(work);
    }
}

/// For a program that has no windows. A pane cannot be made there.
struct NoWindows;

impl WindowThread for NoWindows {
    fn run(&self, _: Box<dyn FnOnce() + Send>) {}
}

/// What the core knows of the panes by itself: whether this computer can show one, and which data they have kept.
pub fn panes_without_windows(guard: &RunGuard) -> Arc<dyn PaneSystem> {
    #[cfg(windows)]
    {
        kangentic_browser_pane::browser_panes(
            Arc::new(NoWindows),
            guard.data_dir().join(PANES_FOLDER),
        )
    }
    #[cfg(not(windows))]
    chromium_panes(guard, Arc::new(NoWindows), false)
}

/// The line back to the core.
struct ToCore(Weak<Pages>);

impl Back for ToCore {
    fn say(&self, news: PaneNews) -> Saying {
        let answer = self.0.upgrade().and_then(|pages| {
            let params = serde_json::to_string(&PanesSaid(news)).ok()?;
            Some(pages.main.core.request(PanesSaid::NAME.to_owned(), params))
        });
        Box::pin(async move { serde_json::from_str(&answer?.await.ok()?).ok() })
    }
}

/// The system's handle of a window: its `NSWindow`. Asked on another thread than the windows' own, it waits for that one.
#[cfg(target_os = "macos")]
pub fn handle_of(window: &WebviewWindow) -> Option<WindowHandle> {
    Some(WindowHandle(window.ns_window().ok()? as isize))
}

/// The system's handle of a window. Asked on another thread than the windows' own, it waits for that one.
#[cfg(not(target_os = "macos"))]
pub fn handle_of(window: &WebviewWindow) -> Option<WindowHandle> {
    let handle = window.window_handle().ok()?;
    let handle = match handle.as_raw() {
        RawWindowHandle::Win32(handle) => handle.hwnd.get(),
        RawWindowHandle::Xlib(handle) => isize::try_from(handle.window).ok()?,
        _ => return None,
    };
    Some(WindowHandle(handle))
}

/// GTK gives a window no handle before it is shown, and a window beside the main one is made hidden. Its pane would have
/// nowhere to go. [`handle_of`] is asked on the same thread after this, so it finds one.
#[cfg(target_os = "linux")]
fn give_handle(window: &WebviewWindow) {
    let own = window.clone();
    // It fails once the program ends.
    let _ = window.run_on_main_thread(move || {
        if let Ok(window) = own.gtk_window() {
            gtk::prelude::WidgetExt::realize(&window);
        }
    });
}

/// The windows by the numbers of their pages. The main one is under none.
#[derive(Clone, Default)]
pub struct WindowHandles(Arc<Mutex<HashMap<isize, WindowHandle>>>);

impl WindowHandles {
    pub fn keep(&self, page: Option<u32>, window: &WebviewWindow) {
        #[cfg(target_os = "linux")]
        give_handle(window);
        if let Some(handle) = handle_of(window) {
            held(&self.0).insert(window_of_page(page).0, handle);
        }
    }

    pub fn forget(&self, page: u32) {
        held(&self.0).remove(&window_of_page(Some(page)).0);
    }

    fn get(&self, window: WindowHandle) -> Option<WindowHandle> {
        held(&self.0).get(&window.0).copied()
    }
}

/// Nothing under these locks can be left half written, so a poisoned one is still good.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a page put a pane last.
struct Placed {
    /// The label of the page's window.
    window: String,
    place: PagePanePlace,
}

pub struct WindowPanes {
    server: PaneServer,
    placed: Mutex<HashMap<u64, Placed>>,
}

fn rect(place: PixelRect) -> Rect {
    Rect::new(place.x, place.y, place.width, place.height)
}

/// The page of the main window, for the tools for developers. WebView2 alone lets its owner drive a page like this.
#[cfg(all(windows, feature = "devtools"))]
fn own_pages(app: &AppHandle) -> kangentic_browser_pane_link::OwnPages {
    use kangentic_browser_pane::{PaneError, Reply, WithPage, own_page};
    use kangentic_browser_pane_link::MAIN_WINDOW;
    use tauri::Manager as _;

    let app = app.clone();
    let with_page: WithPage = Arc::new(move |work| {
        let Some(window) = app.get_webview_window(crate::pages::MAIN) else {
            return;
        };
        // It fails once the window is going, and drops the work, as it has to.
        let _ = window.with_webview(move |webview| {
            // SAFETY: Tauri runs this on the thread of the web view.
            match unsafe { webview.controller().CoreWebView2() } {
                Ok(view) => work(&view),
                Err(error) => {
                    eprintln!("kangentic-app: the page of the window cannot be driven: {error}")
                }
            }
        });
    });
    Arc::new(move |window, client| {
        if window == MAIN_WINDOW {
            own_page(&with_page, client)
        } else {
            Reply::ready(Err(PaneError::BadWindow))
        }
    })
}

impl WindowPanes {
    pub fn new(app: &AppHandle, pages: &Arc<Pages>, opening: &Opening) -> Self {
        let handles = pages.handles.clone();
        let server = PaneServer::new(
            panes_of(
                opening,
                &pages.main.guard,
                Arc::new(ThreadOfWindows(app.clone())),
            ),
            Arc::new(move |window| handles.get(window)),
            Arc::new(ToCore(Arc::downgrade(pages))),
            pages.main.runtime.inner().clone(),
        );
        #[cfg(all(windows, feature = "devtools"))]
        let server = server.with_own_pages(own_pages(app));
        Self {
            server,
            placed: Mutex::default(),
        }
    }

    pub fn take(&self, asked: PaneAsked) {
        self.server.take(asked);
    }

    pub fn core_gone(&self) {
        self.server.core_gone();
        held(&self.placed).clear();
    }

    /// Puts a pane where its page says, and changes only what is another than before.
    fn place(&self, pane: u64, window: &str, now: PagePanePlace) {
        let Some(there) = self.server.pane(pane) else {
            held(&self.placed).remove(&pane);
            return;
        };
        let placed = Placed {
            window: window.to_owned(),
            place: now.clone(),
        };
        let before = held(&self.placed).insert(pane, placed);
        let before = before.map(|before| before.place);
        let before = before.as_ref();
        // Nobody waits for the answers. A pane that is gone needs no place.
        if before.is_none_or(|before| before.bounds != now.bounds) {
            drop(there.place(rect(now.bounds)));
        }
        if before.is_none_or(|before| before.cuts != now.cuts) {
            drop(there.cut(now.cuts.iter().copied().map(rect).collect()));
        }
        if before.is_none_or(|before| before.takes_input != now.takes_input) {
            drop(there.take_input(now.takes_input));
        }
        if before
            .map_or(PagePaneTint::default(), |before| before.tint)
            .opacity
            != now.tint.opacity
        {
            drop(there.tint(Tint {
                color: now.tint.color,
                opacity: now.tint.opacity,
                fade: Duration::from_millis(now.tint.fade_ms.into()),
            }));
        }
        if before.is_none_or(|before| before.is_shown != now.is_shown) {
            drop(if now.is_shown {
                there.show()
            } else {
                there.hide()
            });
        }
    }

    /// The lists that a page opens out of itself follow its window.
    pub fn window_moved(&self, window: &str) {
        let here: Vec<u64> = {
            let placed = held(&self.placed);
            let here = placed.iter().filter(|(_, placed)| placed.window == window);
            here.map(|(pane, _)| *pane).collect()
        };
        for pane in here {
            match self.server.pane(pane) {
                Some(pane) => drop(pane.window_moved()),
                None => drop(held(&self.placed).remove(&pane)),
            }
        }
    }
}

/// It does its work at once, so two of one page keep their order.
#[tauri::command]
pub fn pane_place(
    pane: u64,
    place: PagePanePlace,
    page: WebviewWindow,
    pages: State<'_, Arc<Pages>>,
) {
    if let Some(panes) = pages.panes.get() {
        panes.place(pane, page.label(), place);
    }
}
