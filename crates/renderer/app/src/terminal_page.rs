//! What the terminals of one window share.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::oneshot;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Number, SessionResizeResult};
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores_board::{Store, Subscription};
use kangentic_ui_utils_board::dictation::dictation_target::LastFocusedTerminal;
use kangentic_ui_utils_board::open::{PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_board::terminal::terminal_capture_registry::TerminalCaptures;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{TerminalGrids, TerminalTrace};
use kangentic_ui_utils_text::look::tooltip::TipSlot;
use kangentic_ui_utils_text::page::{Microtasks, Timers};
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::scroll_latency_probe::ScrollLatencyProbe;
use kangentic_ui_utils_text::terminal::terminal_clipboard::{Clipboard, UserInterrupts};
use kangentic_ui_utils_text::terminal::terminal_file_place::{HostFiles, TerminalFilePlace};
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_utils_text::terminal::terminal_links::link_path_cache::{
    LookupFailed, PathAnswers,
};
use kangentic_ui_utils_text::terminal::terminal_links::register_terminal_links::SessionLinkPaths;
use kangentic_ui_utils_text::terminal::terminal_mount_registry::MountedTerminals;
use kangentic_ui_utils_text::terminal::terminal_typing::TerminalTyping;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_ui_window_manager::terminal::browser::PageElement;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_window_api::messages::clipboard::{ReadImage, WriteText};
use kangentic_window_api::messages::sessions::{
    CopyFileToHost, NotifyUserInterrupt, Resize, ResolveLinkPaths, RevealLinkPath,
};
use kangentic_window_api::pty_port::{PtyPort, PtyPortClient};

use wasm_bindgen_futures::JsFuture;

use crate::browser_page::BrowserElement;
use crate::frame::{Frame, use_kept_provider};
use crate::helper_toasts::{persistent_toast, timed_toast};
use crate::hooks::use_terminal::WebTerminal;

/// Hears the id of a session and what it printed.
pub type HearOutput = Box<dyn Fn(&str, &str)>;

/// The window's line to what the sessions print. The app has a
/// [`HostLine`](crate::session_line::HostLine).
pub trait SessionLine {
    /// Gives the program what was typed.
    fn write(&self, session_id: &str, data: &str);
    /// Says that this much output was taken in, in UTF-16 units.
    fn ack(&self, session_id: &str, length: usize);
    /// Hears what every session prints, as the session's id and the text, until what comes back is dropped.
    fn on_data(&self, hear: HearOutput) -> Subscription;
    /// Asks for what the session printed before. It is asked by the call, not by the first poll. Without `is_whole` a
    /// long one may come as its end alone.
    fn get_scrollback(&self, session_id: &str, is_whole: bool) -> Scrollback;
    /// Asks for a new size, and for what the session printed before once it has that size. Both are asked by the call, so
    /// the second does not wait for this page. `None` from a line that cannot: then the page asks one after the other.
    fn resize_and_get_scrollback(
        &self,
        _size: &Resize,
        _is_whole: bool,
    ) -> Option<ResizeThenScrollback> {
        None
    }
}

/// What a session printed before.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EarlierOutput {
    pub text: String,
    /// Whether there is more of it than `text`.
    pub is_cut: bool,
}

impl From<String> for EarlierOutput {
    fn from(text: String) -> Self {
        Self {
            text,
            is_cut: false,
        }
    }
}

/// What a session printed before, when it is there.
pub type Scrollback = LocalBoxFuture<'static, Result<EarlierOutput, CaughtError>>;

/// The two answers of [`SessionLine::resize_and_get_scrollback`]. The first comes before the second.
pub struct ResizeThenScrollback {
    pub resized: LocalBoxFuture<'static, Result<SessionResizeResult, CaughtError>>,
    pub scrollback: Scrollback,
}

impl<Port: PtyPort + 'static> SessionLine for PtyPortClient<Port> {
    fn write(&self, session_id: &str, data: &str) {
        Self::write(self, session_id, data);
    }

    fn ack(&self, session_id: &str, length: usize) {
        Self::ack(self, session_id, Number::from(length));
    }

    fn on_data(&self, hear: HearOutput) -> Subscription {
        let hears = Self::on_data(self, move |session_id, data| {
            hear(session_id, data);
            Ok(())
        });
        Subscription::new(move || drop(hears))
    }

    fn get_scrollback(&self, session_id: &str, _is_whole: bool) -> Scrollback {
        let (answer, answered) = oneshot::channel();
        Self::get_scrollback(self, session_id, move |scrollback| {
            // Nobody may be waiting any more.
            let _ = answer.send(scrollback);
        });
        Box::pin(async move {
            match answered.await {
                Ok(scrollback) => scrollback
                    .map(EarlierOutput::from)
                    .map_err(|error| failed(error.to_string())),
                // The line went with the window.
                Err(_) => std::future::pending().await,
            }
        })
    }
}

pub(crate) fn failed(message: String) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message,
        ..CaughtError::default()
    }
}

/// Where the user had scrolled to, as the first line in view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedPlace {
    /// Counted from the oldest line of all that is kept.
    FromOldest(usize),
    /// This many lines above the end, in a terminal that had only the end of the output.
    AboveEnd(usize),
}

/// Where the user had scrolled to in a terminal that went away, by session.
#[derive(Default)]
pub struct SavedPlaces(RefCell<HashMap<String, SavedPlace>>);

impl SavedPlaces {
    pub(crate) fn save(&self, session_id: &str, place: Option<SavedPlace>) {
        let mut places = self.0.borrow_mut();
        match place {
            Some(place) => places.insert(session_id.to_owned(), place),
            None => places.remove(session_id),
        };
    }

    pub(crate) fn take(&self, session_id: &str) -> Option<SavedPlace> {
        self.0.borrow_mut().remove(session_id)
    }

    /// Whether only a terminal with all that is kept can go back to the session's place.
    pub(crate) fn needs_whole(&self, session_id: &str) -> bool {
        matches!(
            self.0.borrow().get(session_id),
            Some(SavedPlace::FromOldest(_))
        )
    }
}

/// The parts of a [`TerminalPage`]. The window makes each of them once.
pub struct TerminalPageParts {
    /// This computer: `win32`, `darwin` or `linux`.
    pub platform: String,
    /// Whether this is a build for the people who write the app. Only it traces.
    pub is_dev: bool,
    pub line: Rc<dyn SessionLine>,
    pub clipboard: Rc<dyn Clipboard>,
    pub interrupts: Rc<dyn UserInterrupts>,
    pub failures: Rc<RendererFailures>,
    /// Where a terminal tells its faults. One opens from a queue, where it could not ask for them.
    pub faults: Faults,
    pub trace: Rc<TerminalTrace>,
    pub probe: Rc<ScrollLatencyProbe>,
    pub spawn: Rc<dyn Spawn>,
    pub microtasks: Rc<dyn Microtasks>,
    pub webgl: WebglAttachments,
    pub parked: Rc<ParkedTerminals>,
    pub focused: Rc<FocusedTerminals>,
    pub mounted: Rc<MountedTerminals>,
    pub captures: Rc<TerminalCaptures>,
    /// The terminals on the page, for the tools of the people who write the app.
    pub grids: Rc<TerminalGrids<WebTerminal>>,
    /// The elements that draw each session.
    pub anchors: TerminalAnchors<BrowserElement>,
    pub tip_slot: Rc<TipSlot>,
    pub last_focused: Rc<LastFocusedTerminal>,
    pub typing: Rc<TerminalTyping>,
    pub saved_places: SavedPlaces,
    /// How many terminals with no session there were, for their names.
    pub transient_terminals: Cell<u32>,
    pub timers: Rc<dyn Timers>,
    pub layouts: Rc<TerminalLayouts<PageElement>>,
    pub resize_gate: ManagerResizeGate,
    /// Where a dropped file is on this computer: `webUtils.getPathForFile`. Only who opened the window knows it, and
    /// is asked before this returns.
    pub path_for_file: PathForFile,
}

pub type PathForFile = Box<dyn Fn(&web_sys::File) -> LocalBoxFuture<'static, String>>;

/// The window, as its terminals see it. A clone is the same one.
#[derive(Clone)]
pub struct TerminalPage(Rc<TerminalPageParts>);

impl TerminalPage {
    #[must_use]
    pub fn new(parts: TerminalPageParts) -> Self {
        Self(Rc::new(parts))
    }
}

impl Deref for TerminalPage {
    type Target = TerminalPageParts;

    fn deref(&self) -> &TerminalPageParts {
        &self.0
    }
}

static TERMINAL_PAGE: GlobalSignal<Option<TerminalPage>> = Signal::global(|| None);

/// Gives the window to every terminal below, and tells it of each press in the window. `make` runs once for the
/// window.
pub fn use_terminal_page_provider(make: impl FnOnce() -> TerminalPage) -> TerminalPage {
    let page = use_kept_provider(&TERMINAL_PAGE, make);
    use_terminal_presses(&page);
    page
}

/// Tells the window's terminals of each press in the window, for as long as the component is there.
pub fn use_terminal_presses(page: &TerminalPage) {
    let typing = Rc::clone(&page.typing);
    use_hook(move || {
        let listener = page::window().map(|window| {
            Listener::capture(&window, "pointerdown", move |_| typing.note_pointer_down())
        });
        Rc::new(listener)
    });
}

#[must_use]
pub fn use_terminal_page() -> TerminalPage {
    use_context::<TerminalPage>()
}

impl Toasts for Frame {
    fn add_toast(&self, toast: TimedToastInput) {
        self.host.add_toast(timed_toast(toast));
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        self.host.add_toast(persistent_toast(toast))
    }

    fn dismiss_toast(&self, id: &str) {
        self.toasts.set(|toasts| toasts.dismiss_toast(id));
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.toasts.get().toasts.iter().any(|toast| toast.id == id)
    }
}

impl HostFiles for Frame {
    fn copy_file_to_host(
        &self,
        session_id: &str,
        file_path: &str,
    ) -> LocalBoxFuture<'static, Result<Option<TerminalFilePlace>, CaughtError>> {
        let copied = self.ask(CopyFileToHost {
            session_id: session_id.to_owned(),
            local_path: file_path.to_owned(),
        });
        Box::pin(async move {
            let on_host = copied.await?;
            Ok(on_host.map(|file| TerminalFilePlace {
                path: file.path,
                shell_name: Some(file.shell_name),
            }))
        })
    }
}

impl SessionLinkPaths for Frame {
    fn resolve_link_paths(&self, session_id: &str, paths: Vec<String>) -> PathAnswers {
        let answers = self.ask(ResolveLinkPaths {
            session_id: session_id.to_owned(),
            printed_paths: paths,
        });
        Box::pin(async move { answers.await.map_err(|_| LookupFailed) })
    }

    fn reveal_link_path(&self, session_id: &str, path: &str, shown: Box<dyn FnOnce(bool)>) {
        let answer = self.ask(RevealLinkPath {
            session_id: session_id.to_owned(),
            printed_path: path.to_owned(),
        });
        self.host.spawn(Box::pin(async move {
            shown(answer.await.unwrap_or_default());
        }));
    }

    fn now(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a time is far below 2^53")]
        let now = self.host.now() as f64;
        now
    }
}

/// The computer's clipboard. It is written and its images are read through the main process.
#[derive(Clone)]
pub struct PageClipboard(pub Frame);

impl Clipboard for PageClipboard {
    fn write_text(&self, text: &str) {
        drop(self.0.ask(WriteText {
            text: text.to_owned(),
        }));
    }

    fn read_text(&self) -> LocalBoxFuture<'static, Option<String>> {
        let reading = page::window().map(|window| window.navigator().clipboard().read_text());
        Box::pin(async move { JsFuture::from(reading?).await.ok()?.as_string() })
    }

    fn read_image(&self) -> LocalBoxFuture<'static, Option<String>> {
        let image = self.0.ask(ReadImage {});
        Box::pin(async move { image.await.ok().flatten() })
    }
}

/// Whom to tell that the user stopped an agent with a key: the veil over its browser, and the main process.
#[derive(Clone)]
pub struct AgentInterrupts {
    pub frame: Frame,
    pub drives: Store<AgentDriveState>,
}

impl UserInterrupts for AgentInterrupts {
    fn note_user_interrupt(&self, session_id: &str) {
        self.drives
            .set(|drives| drives.note_user_interrupt(session_id));
    }

    fn notify_user_interrupt(&self, session_id: &str) {
        drop(self.frame.ask(NotifyUserInterrupt {
            session_id: session_id.to_owned(),
        }));
    }
}
