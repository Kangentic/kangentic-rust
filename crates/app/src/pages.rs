//! The pages of this program: the main window's, and those of the windows that the core opens beside it.
//!
//! Each page has a way to the core of its own, so the core knows which page asks. How a page looks, where it is from and
//! what its browser is started with is the same for all of them.

use std::collections::{HashMap, HashSet};
#[cfg(not(own_browser))]
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

#[cfg(windows)]
use kangentic_browser_pane::AppBrowser;
use kangentic_browser_pane::PaneError;
#[cfg(own_browser)]
use kangentic_browser_pane::PaneSystem;
use kangentic_core_link::{Request, Role, Window as CoreWindow};
use kangentic_run_guard::RunGuard;
use kangentic_startup::windows::is_first_party_permission_allowed;
use serde::Serialize;
use tauri::async_runtime::RuntimeHandle;
use tauri::webview::{PageLoadEvent, PermissionKind, PermissionResponse};
use tauri::window::Color;

use crate::bridge::{Bridge, TRIES};
use crate::displays::put_at;
use crate::last_word::{bring_page_home_first, wait_for_last_word};
use crate::shell::{
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry,
};
use crate::window_arguments::{script_with, with_computer};
use crate::window_calls::{show_without_focus, standing};
use crate::window_crashes::watch;
use crate::window_files::tell_paths;
use crate::window_messages::{
    ClaimPage, Happened, OpenedWindow, Place, WindowAct, WindowHappened, WindowStands,
};
#[cfg(windows)]
use crate::window_panes::ThreadOfWindows;
use crate::window_panes::{WindowHandles, WindowPanes};
#[cfg(windows)]
use crate::window_rest::rest_while_minimized;

pub const MAIN: &str = "main";
/// Before the number of its page, in the label of a window beside the main one.
const BESIDE: &str = "page-";
/// The labels of all of those, as a capability names them.
pub const ALL_BESIDE: &str = "page-*";

/// What WebView2 is started with. The first line is what `wry` gives it when it is told nothing.
///
/// - With Skia's newer way to draw, the first board waits some 150 ms until its shaders are compiled. The older way
///   draws on the graphics card too.
/// - The browser looks for parts of itself to update, and for news from its maker, while the page is waiting for it.
/// - Motion never follows the system's wish for less of it, as in the original. The switch in Settings turns it off.
/// - The browser keeps the page's program compiled, and by itself stores all of it again for every 1,000 bytes it has
///   optimized since. That was some 20 MB a minute beside busy agents, without end.
///
/// The Browser panes are in the same browser. Of these only the second line changes what a page there can do, and
/// Electron lets a page play without a click too.
#[cfg(windows)]
const BROWSER_ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --autoplay-policy=no-user-gesture-required --force-prefers-no-reduced-motion \
    --disable-skia-graphite \
    --disable-component-update --disable-background-networking \
    --js-flags=--wasm-caching-threshold=500000";

/// `app.disableHardwareAcceleration()` and the switch beside it, when a person turned the graphics card off. Without a
/// process of its own for the graphics, no crash of that process can end the browser.
#[cfg(windows)]
pub fn browser_arguments(without_graphics_card: bool) -> String {
    let off = if without_graphics_card {
        " --disable-gpu --in-process-gpu"
    } else {
        ""
    };
    format!("{BROWSER_ARGUMENTS}{off}")
}

/// How often the window looks for the process that holds the terminals, once a terminal is shown.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

type Error = Box<dyn std::error::Error + Send + Sync>;

/// What a page of the app's own hears when it asks for `kind`, by the rule of the original.
fn answer_to(kind: PermissionKind) -> PermissionResponse {
    let word = match kind {
        PermissionKind::Microphone | PermissionKind::Camera => "media",
        PermissionKind::ClipboardRead => "clipboard-read",
        PermissionKind::LocalFonts => "local-fonts",
        // Electron never asks an app about these two.
        PermissionKind::Autoplay | PermissionKind::AutomaticDownloads => {
            return PermissionResponse::Default;
        }
        _ => "another",
    };
    if is_first_party_permission_allowed(word) {
        PermissionResponse::Allow
    } else {
        PermissionResponse::Deny
    }
}

/// What a page speaks to. A keystroke and its echo go to the terminals and never through the core.
pub struct Behind {
    pub core: Bridge,
    /// Made for the first terminal that is shown.
    terminals: OnceLock<Bridge>,
    pub runtime: RuntimeHandle,
    pub guard: RunGuard,
}

impl Behind {
    pub fn new(core: Bridge, runtime: RuntimeHandle, guard: RunGuard) -> Self {
        Self {
            core,
            terminals: OnceLock::new(),
            runtime,
            guard,
        }
    }

    /// The core starts that process, and starts it again. So the window only waits for it.
    pub fn terminals(&self) -> &Bridge {
        self.terminals.get_or_init(|| {
            let guard = self.guard.clone();
            Bridge::start(self.runtime.inner().clone(), None, move |_| {
                let guard = guard.clone();
                async move {
                    loop {
                        if let Ok(window) = CoreWindow::connect(&guard, Role::Terminals).await {
                            return Ok(window);
                        }
                        tokio::time::sleep(LOOK_AGAIN).await;
                    }
                }
            })
        })
    }

    pub fn forget_page(&self) {
        self.core.forget_page();
        if let Some(terminals) = self.terminals.get() {
            terminals.forget_page();
        }
    }

    /// Ends its connections. The core hears that the page is gone.
    fn end(&self) {
        self.core.end();
        if let Some(terminals) = self.terminals.get() {
            terminals.end();
        }
    }
}

/// How every window of the app is opened.
pub struct Opening {
    pub address: WebviewUrl,
    /// The browser's folder.
    #[cfg(not(own_browser))]
    pub browser: PathBuf,
    /// The browser itself, which the panes share.
    #[cfg(windows)]
    pub app_browser: AppBrowser,
    /// The same there: the browser that draws the app has the panes.
    #[cfg(own_browser)]
    pub panes: Arc<dyn PaneSystem>,
    /// For the panes, which have a browser of their own.
    #[cfg(webkit)]
    pub without_graphics_card: bool,
    /// Whether no window may take the keyboard from the program in front.
    pub unfocused: bool,
    /// With live updates that holds until a person restores the main window.
    pub until_restored: bool,
}

impl Opening {
    /// A window with a page of the app in it.
    pub fn window<'a, M: Manager<Wry>>(
        &self,
        manager: &'a M,
        label: &str,
        arguments: &[String],
    ) -> Result<WebviewWindowBuilder<'a, Wry, M>, PaneError> {
        let window = WebviewWindowBuilder::new(manager, label, self.address.clone())
            .initialization_script(script_with(&with_computer(arguments)))
            // With Tauri's own handler, a file dropped on Windows never reaches the page.
            .disable_drag_drop_handler()
            // A file dropped where nothing takes it would open in place of the app. Electron never opens one.
            .on_navigation(|url| url.scheme() != "file")
            // The browser would ask the person first, also for a paste into a terminal.
            .on_permission_request(|_, kind| answer_to(kind));
        let window = self.in_the_browser(manager, window)?;
        // The page draws the title bar.
        #[cfg(not(target_os = "macos"))]
        let window = window.decorations(false);
        // The system keeps its three buttons there, over the page.
        #[cfg(target_os = "macos")]
        let window = window
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(tauri::LogicalPosition::new(12.0, 12.0));
        Ok(window)
    }

    /// Every window takes the same browser. On Windows it waits for the thread of the windows, when this is another.
    #[cfg(not(own_browser))]
    fn in_the_browser<'a, M: Manager<Wry>>(
        &self,
        manager: &M,
        window: WebviewWindowBuilder<'a, Wry, M>,
    ) -> Result<WebviewWindowBuilder<'a, Wry, M>, PaneError> {
        let window = window.data_directory(self.browser.clone());
        #[cfg(windows)]
        let window = {
            let thread = ThreadOfWindows(manager.app_handle().clone());
            window.with_environment(self.app_browser.environment(&thread)?)
        };
        // WebKit takes a number there, and no folder.
        #[cfg(webkit)]
        let window = window.profile_identifier(crate::place::number_of(&self.browser));
        #[cfg(not(windows))]
        let _ = manager;
        Ok(window)
    }

    /// There is one for all of them, which has started already.
    #[cfg(own_browser)]
    #[expect(
        clippy::unnecessary_wraps,
        clippy::unused_self,
        reason = "as on the other systems"
    )]
    fn in_the_browser<'a, M: Manager<Wry>>(
        &self,
        _: &M,
        window: WebviewWindowBuilder<'a, Wry, M>,
    ) -> Result<WebviewWindowBuilder<'a, Wry, M>, PaneError> {
        Ok(window)
    }

    /// A window with the system's frame and nothing in it. A Browser pane fills it.
    fn popup<'a, M: Manager<Wry>>(
        &self,
        manager: &'a M,
        label: &str,
    ) -> Result<WebviewWindowBuilder<'a, Wry, M>, Error> {
        let nothing = WebviewUrl::External("about:blank".parse()?);
        let window = WebviewWindowBuilder::new(manager, label, nothing)
            .on_navigation(|url| url.scheme() == "about");
        Ok(self.in_the_browser(manager, window)?)
    }
}

/// A window beside the main one.
struct Beside {
    behind: Arc<Behind>,
    /// It was asked to be maximized while nobody saw it. It is, once it is shown.
    maximize: bool,
    is_shown: bool,
}

pub struct Pages {
    pub main: Arc<Behind>,
    opening: OnceLock<Opening>,
    beside: Mutex<HashMap<u32, Beside>>,
    /// Where the panes find their windows.
    pub handles: WindowHandles,
    /// The Browser panes. They are there before the core is heard.
    pub panes: OnceLock<WindowPanes>,
    /// The labels of the windows that go in this moment (`last_word.rs`).
    pub leaving: Mutex<HashSet<String>>,
}

fn label_of(page: u32) -> String {
    format!("{BESIDE}{page}")
}

/// None for the main window, and for a label that is none of ours.
pub fn page_of(label: &str) -> Option<u32> {
    label.strip_prefix(BESIDE)?.parse().ok()
}

impl Pages {
    pub fn new(main: Arc<Behind>) -> Self {
        Self {
            main,
            opening: OnceLock::new(),
            beside: Mutex::default(),
            handles: WindowHandles::default(),
            panes: OnceLock::new(),
            leaving: Mutex::default(),
        }
    }

    /// The page a label stands for. The main window's is none, and there is none at all for another label.
    #[cfg(webkit)]
    pub fn page_of_label(label: &str) -> Option<Option<u32>> {
        if label == MAIN {
            return Some(None);
        }
        page_of(label).map(Some)
    }

    /// Before the first window is made.
    pub fn open_like(&self, opening: Opening) -> &Opening {
        self.opening.get_or_init(|| opening)
    }

    /// Never call it with a lock that the thread of the windows takes: it asks that one.
    pub fn is_unfocused(&self, app: &AppHandle) -> bool {
        let Some(opening) = self.opening.get().filter(|opening| opening.unfocused) else {
            return false;
        };
        let is_restored = || {
            let window = app.get_webview_window(MAIN);
            // Before it is minimized it is hidden.
            window.is_some_and(|window| {
                window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
            })
        };
        !(opening.until_restored && is_restored())
    }

    /// Nothing under this lock can be left half written, so a poisoned one is still good.
    fn beside(&self) -> MutexGuard<'_, HashMap<u32, Beside>> {
        self.beside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the page in the window with this label speaks to. None once its window is gone.
    pub fn behind(&self, label: &str) -> Option<Arc<Behind>> {
        if label == MAIN {
            return Some(Arc::clone(&self.main));
        }
        let beside = self.beside();
        Some(Arc::clone(&beside.get(&page_of(label)?)?.behind))
    }

    /// Tells the core. It is on its way when this returns.
    pub fn say<R: Request + Serialize>(&self, message: &R) {
        match serde_json::to_string(message) {
            // Its answer says nothing.
            Ok(params) => drop(self.main.core.request(R::NAME.to_owned(), params)),
            Err(error) => eprintln!("kangentic-app: cannot tell the core {}: {error}", R::NAME),
        }
    }

    /// [`Self::say`], and then `next` once the core has answered or the time is over.
    #[cfg(not(webkit))]
    pub fn say_and_then<R: Request + Serialize>(
        &self,
        message: &R,
        limit: Duration,
        next: impl FnOnce() + Send + 'static,
    ) {
        let params = serde_json::to_string(message).unwrap_or_default();
        let answered = self.main.core.request(R::NAME.to_owned(), params);
        self.main.runtime.inner().spawn(async move {
            // Without an answer there is no core that could do anything about it.
            let _ = tokio::time::timeout(limit, answered).await;
            next();
        });
    }

    pub fn say_happened(&self, page: Option<u32>, what: Happened) {
        self.say(&WindowHappened { page, what });
    }

    pub fn say_how_it_stands(&self, page: Option<u32>, window: &WebviewWindow) {
        // It fails only for one that is closing.
        if let Ok(now) = standing(window) {
            self.say(&WindowStands { page, now });
        }
    }

    /// Says what an event means, for the main window and for the others.
    pub fn say_event(&self, page: Option<u32>, window: &WebviewWindow, event: &WindowEvent) {
        let what = match event {
            WindowEvent::Moved(_) => Some(Happened::Moved),
            WindowEvent::Resized(_) => Some(Happened::Resized),
            WindowEvent::Focused(false) => Some(Happened::Blurred),
            WindowEvent::Focused(true) | WindowEvent::ThemeChanged(_) => None,
            _ => return,
        };
        if what == Some(Happened::Moved)
            && let Some(panes) = self.panes.get()
        {
            panes.window_moved(window.label());
        }
        self.say_how_it_stands(page, window);
        if let Some(what) = what {
            self.say_happened(page, what);
        }
    }

    /// Opens a window for the core whose run this is. It is there, and hidden, when this returns. Never call it on the
    /// thread of the windows: on Windows the browser is made with the help of that one.
    pub fn open(
        self: &Arc<Self>,
        app: &AppHandle,
        run: String,
        new: OpenedWindow,
    ) -> Result<(), Error> {
        let opening = self.opening.get().ok_or("no window is open")?;
        let page = new.page;
        let claim = ClaimPage { run, page };
        let guard = self.main.guard.clone();
        // It never starts a core. The one that opened the window is there.
        let core = Bridge::start(self.main.runtime.inner().clone(), Some(TRIES), move |_| {
            let (guard, claim) = (guard.clone(), claim.clone());
            async move {
                let window = CoreWindow::connect(&guard, Role::Core).await?;
                window.request(&claim).await?;
                Ok(window)
            }
        });
        let behind = Behind::new(core, self.main.runtime.clone(), self.main.guard.clone());
        self.beside().insert(
            page,
            Beside {
                behind: Arc::new(behind),
                maximize: false,
                is_shown: false,
            },
        );
        let made = self.make(app, opening, new);
        if made.is_err() {
            // It can be there already, hidden, and nobody would ever close it.
            if let Ok(window) = self.window(app, Some(page)) {
                // One that stays is hidden, and the error of `make` is the one that is told.
                let _ = window.destroy();
            }
            self.forget(page);
        }
        made
    }

    fn make(
        self: &Arc<Self>,
        app: &AppHandle,
        opening: &Opening,
        new: OpenedWindow,
    ) -> Result<(), Error> {
        let page = new.page;
        let (width, height) = new.size;
        let over = new.popup.as_ref();
        let over = over.map(|over| self.window(app, over.page)).transpose()?;
        let window = if let Some(over) = &over {
            let window = opening.popup(app, &label_of(page))?;
            #[cfg(target_os = "linux")]
            {
                let _ = over;
                window
            }
            #[cfg(not(target_os = "linux"))]
            window.parent(over)?
        } else {
            let of_loads = Arc::clone(self);
            opening
                .window(app, &label_of(page), &new.arguments)?
                .on_page_load(move |window, load| {
                    if load.event() == PageLoadEvent::Started {
                        if let Some(behind) = of_loads.behind(window.label()) {
                            behind.forget_page();
                        }
                        of_loads.say_happened(Some(page), Happened::StartedLoading);
                    }
                })
        };
        let window = window
            .title(new.title)
            .background_color(color(&new.background))
            .inner_size(width, height)
            .min_inner_size(new.min_size.0, new.min_size.1)
            .center()
            .visible(false)
            .focused(false)
            .build()?;
        #[cfg(target_os = "linux")]
        if let Some(over) = over {
            keep_over(&window, over)?;
        }
        self.handles.keep(Some(page), &window);
        let (of_events, own) = (Arc::clone(self), window.clone());
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                of_events.forget(page);
                of_events.say_happened(Some(page), Happened::Closed);
            } else {
                of_events.say_event(Some(page), &own, event);
            }
        });
        if new.popup.is_none() {
            wait_for_last_word(&window);
            watch(&window, Some(page), self)?;
            #[cfg(windows)]
            rest_while_minimized(&window);
            tell_paths(&window)?;
        } else {
            bring_page_home_first(&window);
        }
        if let Some((x, y)) = new.position {
            put_at(
                &window,
                Place {
                    x,
                    y,
                    width,
                    height,
                },
            )?;
        }
        self.say_how_it_stands(Some(page), &window);
        Ok(())
    }

    fn forget(&self, page: u32) {
        self.handles.forget(page);
        let gone = self.beside().remove(&page);
        if let Some(gone) = gone {
            gone.behind.end();
        }
    }

    pub fn window(&self, app: &AppHandle, page: Option<u32>) -> Result<WebviewWindow, Error> {
        let window = app.get_webview_window(&page.map_or_else(|| MAIN.to_owned(), label_of));
        window.ok_or_else(|| "that window is not open".into())
    }

    /// Shows or maximizes a window beside the main one, which has to know whether somebody sees it. False for what is
    /// done with every window in the same way.
    pub fn act_beside(
        &self,
        window: &WebviewWindow,
        page: u32,
        act: WindowAct,
    ) -> tauri::Result<bool> {
        let is_unfocused = self.is_unfocused(window.app_handle());
        let maximize = {
            let mut beside = self.beside();
            let Some(beside) = beside.get_mut(&page) else {
                return Ok(true);
            };
            match act {
                // Shown by the system, it would take the keyboard.
                WindowAct::Maximize if !beside.is_shown => {
                    beside.maximize = true;
                    return Ok(true);
                }
                WindowAct::Show | WindowAct::ShowInactive | WindowAct::ShowMinimized => {
                    beside.is_shown = true;
                    // A script's window stays small, as its main one does.
                    std::mem::take(&mut beside.maximize) && !is_unfocused
                }
                _ => return Ok(false),
            }
        };
        if act == WindowAct::Show && !is_unfocused {
            if maximize {
                window.maximize()?;
            }
            window.show()?;
        } else {
            show_without_focus(window, maximize, act == WindowAct::ShowMinimized)?;
        }
        Ok(true)
    }

    /// Destroys every window beside the main one, the hidden one included: it would keep the program from ending.
    pub fn destroy_beside(&self, app: &AppHandle) {
        let pages: Vec<_> = self.beside().keys().copied().collect();
        for page in pages {
            if let Ok(window) = self.window(app, Some(page)) {
                // Fails only when it is gone already.
                let _ = window.destroy();
            }
        }
    }
}

/// The builder does it elsewhere. GTK lets only the thread of the windows touch one, and this is another.
#[cfg(target_os = "linux")]
fn keep_over(window: &WebviewWindow, over: WebviewWindow) -> tauri::Result<()> {
    let own = window.clone();
    window.run_on_main_thread(move || {
        if let (Ok(own), Ok(over)) = (own.gtk_window(), over.gtk_window()) {
            gtk::prelude::GtkWindowExt::set_transient_for(&own, Some(&over));
        }
    })
}

/// `#rrggbb`. A text that is none gives the color of the theme that is there without settings.
pub fn color(text: &str) -> Color {
    text.parse().unwrap_or(Color(0x18, 0x18, 0x1b, 0xff))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_says_which_page_it_is() {
        assert_eq!(page_of(&label_of(12)), Some(12));
        assert_eq!(page_of(MAIN), None);
        assert!(label_of(3).starts_with(ALL_BESIDE.trim_end_matches('*')));
    }

    /// `permission-policy.ts`. A question the browser asks by itself would stand over the app.
    #[test]
    fn the_app_s_own_page_gets_what_the_original_gives_and_no_question_is_shown() {
        for kind in [
            PermissionKind::Microphone,
            PermissionKind::ClipboardRead,
            PermissionKind::LocalFonts,
        ] {
            assert_eq!(answer_to(kind), PermissionResponse::Allow, "{kind:?}");
        }
        for kind in [
            PermissionKind::Geolocation,
            PermissionKind::Notifications,
            PermissionKind::DisplayCapture,
            PermissionKind::Midi,
        ] {
            assert_eq!(answer_to(kind), PermissionResponse::Deny, "{kind:?}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn without_the_graphics_card_there_is_no_process_for_it() {
        assert!(browser_arguments(true).ends_with(" --disable-gpu --in-process-gpu"));
        assert!(!browser_arguments(false).contains("gpu"));
    }

    #[test]
    #[cfg(windows)]
    fn motion_never_follows_the_system() {
        for without_graphics_card in [false, true] {
            assert!(
                browser_arguments(without_graphics_card)
                    .contains(" --force-prefers-no-reduced-motion ")
            );
        }
    }

    #[test]
    fn a_color_of_a_theme_is_read() {
        let Color(red, green, blue, alpha) = color("#fafaf9");
        assert_eq!((red, green, blue, alpha), (0xfa, 0xfa, 0xf9, 0xff));
    }
}
