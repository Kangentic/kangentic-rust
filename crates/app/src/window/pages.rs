//! The pages of this program: the main window's, and those of the windows that the core opens beside it.
//!
//! Each page has a way to the core of its own, so the core knows which page asks. How a page looks, where it is from and
//! what its browser is started with is the same for all of them.

use std::collections::{HashMap, HashSet};
#[cfg(webkit)]
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use kangentic_browser_pane::PaneError;
#[cfg(own_browser)]
use kangentic_browser_pane::PaneSystem;
use kangentic_core_link::{
    Failure, Request, Role, SnapshotAfter, SnapshotOf, SnapshotOrFailure, Window as CoreWindow,
};
use kangentic_run_guard::RunGuard;
use kangentic_startup::windows::is_first_party_permission_allowed;
use serde::Serialize;
use tauri::async_runtime::RuntimeHandle;
use tauri::webview::{PageLoadEvent, PermissionKind, PermissionResponse};
use tauri::window::Color;

use crate::window::bridge::{Bridge, TRIES};
use crate::window::calls::{show_without_focus, standing};
use crate::window::crashes::watch;
use crate::window::displays::put_at;
use crate::window::files::tell_paths;
use crate::window::last_word::{bring_page_home_first, wait_for_last_word};
use crate::window::panes::{WindowHandles, WindowPanes};
use crate::window::shell::{
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry,
};
use kangentic_window_link::{
    ClaimPage, Happened, OpenedWindow, Place, WindowAct, WindowHappened, WindowStands, script_with,
    with_computer,
};

pub const MAIN: &str = "main";
/// Before the number of its page, in the label of a window beside the main one.
const BESIDE: &str = "page-";
/// The labels of all of those, as a capability names them.
pub const ALL_BESIDE: &str = "page-*";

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

    /// Answers a [`SnapshotAfter`]. The question to the core is in its queue when this returns.
    pub fn snapshot_after(
        self: &Arc<Self>,
        params: &str,
    ) -> impl Future<Output = Result<String, Failure>> + Send + use<> {
        let asked = serde_json::from_str::<SnapshotAfter>(params)
            .map_err(|error| Failure::new("TypeError", error.to_string()))
            .map(|asked| {
                let first = self.core.request(asked.name, asked.params.to_string());
                (first, asked.snapshot)
            });
        let behind = Arc::clone(self);
        async move {
            let (first, snapshot) = asked?;
            let first = first.await?;
            let unreadable =
                |error: serde_json::Error| Failure::new("LinkError", error.to_string());
            let params = serde_json::to_string(&snapshot).map_err(unreadable)?;
            let snapshot = behind
                .terminals()
                .request(SnapshotOf::NAME.to_owned(), params)
                .await
                // The core has changed the size all the same, and the page has to hear what it said.
                .or_else(|failure| serde_json::to_string(&SnapshotOrFailure::Failed { failure }))
                .map_err(unreadable)?;
            Ok(format!("[{first},{snapshot}]"))
        }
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
    /// The folder of WebKit.
    #[cfg(webkit)]
    pub browser: PathBuf,
    /// The panes of the browser that draws the app.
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

    /// Every window takes the same browser.
    #[cfg(webkit)]
    #[expect(clippy::unnecessary_wraps, reason = "as on the other systems")]
    fn in_the_browser<'a, M: Manager<Wry>>(
        &self,
        _: &M,
        window: WebviewWindowBuilder<'a, Wry, M>,
    ) -> Result<WebviewWindowBuilder<'a, Wry, M>, PaneError> {
        let window = window.data_directory(self.browser.clone());
        // WebKit takes a number there, and no folder.
        Ok(window.profile_identifier(crate::place::number_of(&self.browser)))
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
    use kangentic_core_link::{Services, TerminalSnapshot, claim};
    use serde::Deserialize;
    use tokio::runtime::Handle;
    use tokio::sync::oneshot;

    use super::*;

    #[derive(Serialize, Deserialize)]
    struct NewSize(u32);

    impl Request for NewSize {
        const NAME: &'static str = "new-size";
        type Answer = u32;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_is_asked_for_once_the_core_has_answered() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let core = claim(&guard, Role::Core).unwrap();
        let host = claim(&guard, Role::Terminals).unwrap();
        let (let_core_answer, may_answer) = oneshot::channel::<()>();
        let may_answer = Arc::new(Mutex::new(Some(may_answer)));
        let again = Arc::clone(&may_answer);
        let order = Arc::new(Mutex::new(Vec::new()));
        let (of_core, of_host) = (Arc::clone(&order), Arc::clone(&order));
        let mut services = Services::new();
        services
            .answer(move |_, NewSize(columns)| {
                let may_answer = may_answer.lock().unwrap().take();
                let order = Arc::clone(&of_core);
                async move {
                    let Some(may_answer) = may_answer else {
                        return Err(Failure::new("Error", "no such session"));
                    };
                    may_answer.await.unwrap();
                    order.lock().unwrap().push("size");
                    Ok(columns)
                }
            })
            .unwrap();
        tokio::spawn(core.serve(services, std::future::pending()));
        let mut services = Services::new();
        services
            .answer(move |_, SnapshotOf { session_id, .. }| {
                of_host.lock().unwrap().push("picture");
                async move {
                    if session_id == "gone" {
                        return Err(Failure::new("Error", "no such terminal"));
                    }
                    Ok(TerminalSnapshot {
                        is_cut: false,
                        data: session_id,
                        place: None,
                    })
                }
            })
            .unwrap();
        tokio::spawn(host.serve(services, std::future::pending()));
        let looks = guard.clone();
        let bridge = Bridge::start(Handle::current(), Some(TRIES), move |_| {
            let guard = looks.clone();
            async move { Ok(CoreWindow::connect(&guard, Role::Core).await.unwrap()) }
        });
        let runtime = RuntimeHandle::Tokio(Handle::current());
        let behind = Arc::new(Behind::new(bridge, runtime, guard));
        // The way to the host is open, so a question sent too early would be there first.
        let early = r#"{"sessionId":"early","settle":false}"#.to_owned();
        let early = behind
            .terminals()
            .request(SnapshotOf::NAME.to_owned(), early);
        early.await.unwrap();
        order.lock().unwrap().clear();

        let params =
            r#"{"name":"new-size","params":109,"snapshot":{"sessionId":"a","settle":true}}"#;
        let answer = tokio::spawn(behind.snapshot_after(params));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            order.lock().unwrap().is_empty(),
            "the core has not answered"
        );
        let_core_answer.send(()).unwrap();
        let answer = answer.await.unwrap().unwrap();
        assert_eq!(answer, r#"[109,{"data":"a","place":null}]"#);
        assert_eq!(*order.lock().unwrap(), ["size", "picture"]);

        let refused = behind.snapshot_after(params).await.unwrap_err();
        assert_eq!(refused.message, "no such session");
        assert_eq!(order.lock().unwrap().len(), 2, "nobody asks for a picture");

        let (let_core_answer, now) = oneshot::channel::<()>();
        *again.lock().unwrap() = Some(now);
        let_core_answer.send(()).unwrap();
        let params =
            r#"{"name":"new-size","params":80,"snapshot":{"sessionId":"gone","settle":true}}"#;
        assert_eq!(
            behind.snapshot_after(params).await.unwrap(),
            r#"[80,{"failure":{"name":"Error","message":"no such terminal"}}]"#,
            "what the core said is not lost with the picture"
        );
        let unreadable = behind.snapshot_after("{}").await.unwrap_err();
        assert_eq!(unreadable.name, "TypeError");
    }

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
    fn a_color_of_a_theme_is_read() {
        let Color(red, green, blue, alpha) = color("#fafaf9");
        assert_eq!((red, green, blue, alpha), (0xfa, 0xfa, 0xf9, 0xff));
    }
}
