//! The Browser panes in the windows of this program. The core opens and drives them (`core/panes/`), over the line of
//! `kangentic-browser-pane-link`. The page that shows one says where it goes, and says it here, because a pane that waited for
//! the core would come behind the page as it moves.

use std::collections::{HashMap, HashSet};
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use kangentic_browser_pane::{PaneSystem, Place, Rect, Tint, WindowHandle, WindowThread};
use kangentic_browser_pane_link::{
    Back, MAIN_WINDOW, PaneAct, PaneAsk, PaneAsked, PaneNews, PaneServer, Saying, window_of_page,
};
use kangentic_core_link::Request as _;
use kangentic_run_guard::RunGuard;
#[cfg(not(target_os = "macos"))]
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};

use crate::pages::{Opening, Pages, page_of};
use crate::pane_messages::{PagePanePlace, PagePaneTint, PixelRect};
use crate::shell::{AppHandle, State, WebviewWindow};
use crate::window_messages::PanesSaid;

/// The folder of the browser that draws the app, in the data folder. Live updates have the same one, because the core
/// looks in it for what the panes have kept, and does not know which of the two opened the window.
pub const BROWSER_FOLDER: &str = "browser";

/// The folder of the browser that draws the panes, and the app too but where WebKit does.
pub const PANES_FOLDER: &str = if cfg!(windows) {
    BROWSER_FOLDER
} else {
    "panes"
};

/// The panes of a window. They are in the browser that draws the app: WebView2 on Windows and our Chromium on Linux, which
/// is a program that lies with the app's other files. On macOS it is in this program, and without a bundle WebKit draws the app.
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
    #[cfg(webkit)]
    {
        chromium_panes(guard, thread, opening.without_graphics_card)
    }
    #[cfg(own_browser)]
    {
        let _ = (guard, thread);
        Arc::clone(&opening.panes)
    }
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

/// Where a pane is.
struct Placed {
    /// The window, as the line names it.
    window: WindowHandle,
    /// Where the window's page put it last. None since it came to this window.
    place: Option<PagePanePlace>,
    /// The bounds it had last, in any window.
    bounds: Rect,
    /// The color over it. It stays there on the way to another window.
    tint: PagePaneTint,
}

/// Every pane of the line by its number.
#[derive(Default)]
struct PlacedPanes {
    all: HashMap<u64, Placed>,
    /// The windows with a message box over them, whose panes take no input until it is answered.
    resting: HashSet<isize>,
}

impl PlacedPanes {
    /// What the core asks can bring a pane to a window. One that moves with no size keeps the one it had.
    fn note(&mut self, ask: &mut PaneAsk) {
        match ask {
            PaneAsk::Create { pane, opening, .. } | PaneAsk::OpenPopup { pane, opening, .. } => {
                self.came(*pane, opening.place.window, opening.place.bounds);
            }
            PaneAsk::Act {
                pane,
                act: PaneAct::MoveTo(place),
                ..
            } => {
                if place.bounds == Rect::default()
                    && let Some(before) = self.all.get(pane)
                {
                    place.bounds = before.bounds;
                }
                self.came(*pane, place.window, place.bounds);
            }
            PaneAsk::Forget { pane } => {
                self.all.remove(pane);
            }
            _ => {}
        }
    }

    fn came(&mut self, pane: u64, window: WindowHandle, bounds: Rect) {
        let tint = self
            .all
            .get(&pane)
            .map(|before| before.tint)
            .unwrap_or_default();
        self.all.insert(
            pane,
            Placed {
                window,
                place: None,
                bounds,
                tint,
            },
        );
    }

    /// A page of this window places the pane. Answers its last place, or none at all when another window has the pane:
    /// the page of the window that it left can speak late.
    fn place(
        &mut self,
        pane: u64,
        window: WindowHandle,
        now: PagePanePlace,
    ) -> Option<Option<PagePanePlace>> {
        let bounds = rect(now.bounds);
        let placed = self.all.entry(pane).or_insert(Placed {
            window,
            place: None,
            bounds,
            tint: PagePaneTint::default(),
        });
        if placed.window != window {
            return None;
        }
        placed.bounds = bounds;
        Some(placed.place.replace(now))
    }

    /// Whether the color over the pane is another one now.
    fn changes_tint(&mut self, pane: u64, now: PagePaneTint) -> bool {
        let placed = self.all.get_mut(&pane);
        placed.is_some_and(|placed| mem::replace(&mut placed.tint, now).opacity != now.opacity)
    }

    /// The ones that a page of this window shows, and no hidden page.
    fn shown_in(&self, window: WindowHandle) -> Vec<u64> {
        let mut here = self.in_window(window);
        here.retain(|pane| {
            self.all
                .get(pane)
                .is_some_and(|placed| placed.place.is_some())
        });
        here
    }

    fn in_window(&self, window: WindowHandle) -> Vec<u64> {
        let here = self
            .all
            .iter()
            .filter(|(_, placed)| placed.window == window);
        here.map(|(pane, _)| *pane).collect()
    }

    /// Whether a pane takes input that its page wants to.
    fn may_take_input(&self, window: WindowHandle) -> bool {
        !self.resting.contains(&window.0)
    }

    /// A message box came over this window or went. Gives which of its panes take input from now on. One that no page has
    /// placed yet hears it then.
    #[cfg(any(target_os = "linux", test))]
    fn rest(&mut self, window: WindowHandle, rests: bool) -> Vec<(u64, bool)> {
        if rests {
            self.resting.insert(window.0);
        } else {
            self.resting.remove(&window.0);
        }
        let here = self.shown_in(window).into_iter();
        here.filter_map(|pane| {
            let wants = self.all.get(&pane)?.place.as_ref()?.takes_input;
            Some((pane, wants && !rests))
        })
        .collect()
    }
}

pub struct WindowPanes {
    server: PaneServer,
    handles: WindowHandles,
    placed: Mutex<PlacedPanes>,
}

fn rect(place: PixelRect) -> Rect {
    Rect::new(place.x, place.y, place.width, place.height)
}

/// The page of the main window, for the tools for developers. WebView2 alone lets its owner drive a page like this.
#[cfg(all(windows, feature = "devtools"))]
fn own_pages(app: &AppHandle) -> kangentic_browser_pane_link::OwnPages {
    use crate::shell::Manager as _;
    use kangentic_browser_pane::{PaneError, Reply, WithPage, own_page};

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
        let of_server = handles.clone();
        let server = PaneServer::new(
            panes_of(
                opening,
                &pages.main.guard,
                Arc::new(ThreadOfWindows(app.clone())),
            ),
            Arc::new(move |window| of_server.get(window)),
            Arc::new(ToCore(Arc::downgrade(pages))),
            pages.main.runtime.inner().clone(),
        );
        #[cfg(all(windows, feature = "devtools"))]
        let server = server.with_own_pages(own_pages(app));
        Self {
            server,
            handles,
            placed: Mutex::default(),
        }
    }

    pub fn take(&self, mut asked: PaneAsked) {
        held(&self.placed).note(&mut asked.ask);
        self.server.take(asked);
    }

    pub fn core_gone(&self) {
        self.server.core_gone();
        held(&self.placed).all.clear();
    }

    /// Brings the panes of a window beside the main one to that one, out of sight, before the window closes: the system
    /// takes along what is in it. It is done when the answer comes.
    pub fn bring_home(&self, window: &str) -> impl Future<Output = ()> + Send + use<> {
        let main = page_of(window)
            .map(|page| window_of_page(Some(page)))
            .zip(self.handles.get(MAIN_WINDOW));
        let moving: Vec<_> = main.map_or_else(Vec::new, |(window, main)| {
            let mut placed = held(&self.placed);
            let here = placed.in_window(window).into_iter();
            let here = here.filter_map(|pane| Some((pane, self.server.pane(pane)?)));
            here.map(|(number, pane)| {
                let bounds = placed.all.get(&number).map(|placed| placed.bounds);
                let bounds = bounds.unwrap_or_default();
                placed.came(number, MAIN_WINDOW, bounds);
                pane.move_to(Place {
                    window: main,
                    bounds,
                    is_shown: false,
                })
            })
            .collect()
        });
        async move {
            for moved in moving {
                // One that did not come goes with its window.
                let _ = moved.await;
            }
        }
    }

    /// Puts a pane where its page says, and changes only what is another than before.
    fn place(&self, pane: u64, window: &str, now: PagePanePlace) {
        let Some(there) = self.server.pane(pane) else {
            held(&self.placed).all.remove(&pane);
            return;
        };
        let window = window_of_page(page_of(window));
        let (before, changes_tint, may_take_input) = {
            let mut placed = held(&self.placed);
            let Some(before) = placed.place(pane, window, now.clone()) else {
                return;
            };
            let changes_tint = placed.changes_tint(pane, now.tint);
            (before, changes_tint, placed.may_take_input(window))
        };
        let before = before.as_ref();
        // Nobody waits for the answers. A pane that is gone needs no place.
        if before.is_none_or(|before| before.bounds != now.bounds) {
            drop(there.place(rect(now.bounds)));
        }
        if before.is_none_or(|before| before.cuts != now.cuts) {
            drop(there.cut(now.cuts.iter().copied().map(rect).collect()));
        }
        if before.is_none_or(|before| before.takes_input != now.takes_input) {
            drop(there.take_input(now.takes_input && may_take_input));
        }
        if changes_tint {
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

    /// Keeps the mouse from the panes of a window while a message box is over it, as the box does with the window itself.
    #[cfg(target_os = "linux")]
    pub fn rest(&self, window: &str, rests: bool) {
        let window = window_of_page(page_of(window));
        let changed = held(&self.placed).rest(window, rests);
        for (pane, takes_input) in changed {
            if let Some(pane) = self.server.pane(pane) {
                // Nobody waits for the answer. A pane that is gone takes none.
                drop(pane.take_input(takes_input));
            }
        }
    }

    /// The lists that a page opens out of itself follow its window.
    pub fn window_moved(&self, window: &str) {
        let here = held(&self.placed).shown_in(window_of_page(page_of(window)));
        for pane in here {
            // One that is not there is made still, or gone, and then the core says so.
            if let Some(pane) = self.server.pane(pane) {
                drop(pane.window_moved());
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

#[cfg(test)]
mod tests {
    use super::*;

    const HAD: PixelRect = PixelRect {
        x: 1,
        y: 2,
        width: 300,
        height: 200,
    };

    fn as_placed() -> PagePanePlace {
        PagePanePlace {
            bounds: HAD,
            is_shown: true,
            ..PagePanePlace::default()
        }
    }

    fn move_to(window: WindowHandle) -> PaneAsk {
        PaneAsk::Act {
            call: 1,
            pane: 7,
            act: PaneAct::MoveTo(Place {
                window,
                bounds: Rect::default(),
                is_shown: false,
            }),
        }
    }

    #[test]
    fn a_pane_that_moved_is_placed_anew_and_by_its_new_window_only() {
        let own = window_of_page(Some(3));
        let mut panes = PlacedPanes::default();
        assert_eq!(panes.place(7, MAIN_WINDOW, as_placed()), Some(None));
        assert_eq!(
            panes.place(7, MAIN_WINDOW, as_placed()),
            Some(Some(as_placed()))
        );

        let mut ask = move_to(own);
        panes.note(&mut ask);
        let PaneAsk::Act {
            act: PaneAct::MoveTo(place),
            ..
        } = ask
        else {
            unreachable!()
        };
        assert_eq!(place.bounds, rect(HAD), "it keeps its size on the way");
        assert_eq!(
            (panes.in_window(own), panes.in_window(MAIN_WINDOW)),
            (vec![7], vec![])
        );
        assert_eq!(
            panes.shown_in(own),
            Vec::<u64>::new(),
            "no page has placed it there"
        );

        assert_eq!(
            panes.place(7, MAIN_WINDOW, as_placed()),
            None,
            "a late word of the old window"
        );
        assert_eq!(
            panes.place(7, own, as_placed()),
            Some(None),
            "the same place counts again"
        );
        assert_eq!(panes.shown_in(own), [7]);
        let dark = PagePaneTint {
            opacity: 0.5,
            ..PagePaneTint::default()
        };
        assert!(panes.changes_tint(7, dark) && !panes.changes_tint(7, dark));
        panes.note(&mut move_to(MAIN_WINDOW));
        assert!(
            panes.changes_tint(7, PagePaneTint::default()),
            "the color came along, and has to go"
        );
        assert_eq!(panes.in_window(MAIN_WINDOW), [7]);
        panes.note(&mut move_to(own));
        panes.note(&mut PaneAsk::Forget { pane: 7 });
        assert_eq!(panes.in_window(own), Vec::<u64>::new());
    }

    #[test]
    fn no_pane_of_a_window_takes_input_while_a_message_box_is_over_it() {
        let own = window_of_page(Some(3));
        let wants = PagePanePlace {
            takes_input: true,
            ..as_placed()
        };
        let mut panes = PlacedPanes::default();
        panes.place(7, MAIN_WINDOW, wants.clone());
        panes.place(8, MAIN_WINDOW, as_placed());
        panes.place(9, own, wants.clone());
        let mut changed = panes.rest(MAIN_WINDOW, true);
        changed.sort_unstable();
        assert_eq!(changed, [(7, false), (8, false)]);
        // Its page places another one meanwhile, and the other window goes on.
        assert!(!panes.may_take_input(MAIN_WINDOW) && panes.may_take_input(own));
        panes.place(6, MAIN_WINDOW, wants);
        let mut changed = panes.rest(MAIN_WINDOW, false);
        changed.sort_unstable();
        assert_eq!(changed, [(6, true), (7, true), (8, false)]);
        assert!(panes.may_take_input(MAIN_WINDOW));
    }
}
