//! What the terminals of one window share.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::oneshot;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::clipboard::{ReadImage, WriteText};
use kangentic_artifact_viewer::bridge::messages::sessions::{
    CopyFileToHost, NotifyUserInterrupt, ResolveLinkPaths, RevealLinkPath,
};
use kangentic_artifact_viewer::bridge::pty_port::{PtyPort, PtyPortClient};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::Number;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_helpers_board::dictation_target::LastFocusedTerminal;
use kangentic_ui_helpers_board::focused_terminals::FocusedTerminals;
use kangentic_ui_helpers_board::open::{self as helpers, PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_helpers_board::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_helpers_board::terminal_capture_registry::TerminalCaptures;
use kangentic_ui_helpers_board::terminal_grid_registry::{TerminalGrids, TerminalTrace};
use kangentic_ui_helpers_text::page::{Microtasks, Timers};
use kangentic_ui_helpers_text::parked_terminals::ParkedTerminals;
use kangentic_ui_helpers_text::scroll_latency_probe::ScrollLatencyProbe;
use kangentic_ui_helpers_text::terminal_clipboard::{Clipboard, UserInterrupts};
use kangentic_ui_helpers_text::terminal_file_place::{HostFiles, TerminalFilePlace};
use kangentic_ui_helpers_text::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_helpers_text::terminal_links::link_path_cache::{LookupFailed, PathAnswers};
use kangentic_ui_helpers_text::terminal_links::register_terminal_links::SessionLinkPaths;
use kangentic_ui_helpers_text::terminal_mount_registry::MountedTerminals;
use kangentic_ui_helpers_text::terminal_typing::TerminalTyping;
use kangentic_ui_helpers_text::terminal_webgl::WebglAttachments;
use kangentic_ui_helpers_text::tooltip::TipSlot;
use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores::toasts::{self, NewToast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::{Store, Subscription};
use kangentic_ui_windows::terminal::browser::PageElement;
use kangentic_ui_windows::terminal::manager_resize_gate::ManagerResizeGate;

use wasm_bindgen_futures::JsFuture;

use crate::browser_page::BrowserElement;
use crate::frame::Frame;
use crate::hooks::use_terminal::WebTerminal;

/// Hears the id of a session and what it printed.
pub type HearOutput = Box<dyn Fn(&str, &str)>;

/// The window's line to what the sessions print. The real one is [`PtyPortClient`].
pub trait SessionLine {
    /// Gives the program what was typed.
    fn write(&self, session_id: &str, data: &str);
    /// Says that this much output was taken in, in UTF-16 units.
    fn ack(&self, session_id: &str, length: usize);
    /// Hears what every session prints, as the session's id and the text, until what comes back is dropped.
    fn on_data(&self, hear: HearOutput) -> Subscription;
    /// Asks for what the session printed before. It is asked by the call, not by the first poll.
    fn get_scrollback(&self, session_id: &str) -> LocalBoxFuture<'static, Result<String, CaughtError>>;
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

    fn get_scrollback(&self, session_id: &str) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        let (answer, answered) = oneshot::channel();
        Self::get_scrollback(self, session_id, move |scrollback| {
            // Nobody may be waiting any more.
            let _ = answer.send(scrollback);
        });
        Box::pin(async move {
            match answered.await {
                Ok(scrollback) => scrollback.map_err(|error| failed(error.to_string())),
                // The line went with the window.
                Err(_) => std::future::pending().await,
            }
        })
    }
}

fn failed(message: String) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message,
        ..CaughtError::default()
    }
}

/// Where the user had scrolled to in a terminal that went away, by session, as the first line in view.
#[derive(Default)]
pub struct SavedPlaces(RefCell<HashMap<String, usize>>);

impl SavedPlaces {
    pub(crate) fn save(&self, session_id: &str, line: Option<usize>) {
        let mut places = self.0.borrow_mut();
        match line {
            Some(line) => places.insert(session_id.to_owned(), line),
            None => places.remove(session_id),
        };
    }

    pub(crate) fn take(&self, session_id: &str) -> Option<usize> {
        self.0.borrow_mut().remove(session_id)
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
    pub grids: TerminalGrids<WebTerminal>,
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
    /// Where a dropped file is on this computer: `webUtils.getPathForFile`. Only who opened the window knows it.
    pub path_for_file: Box<dyn Fn(&web_sys::File) -> String>,
}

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

/// Gives the window to every terminal below, and tells it of each press in the window.
pub fn use_terminal_page_provider(page: impl FnOnce() -> TerminalPage) -> TerminalPage {
    let page = use_context_provider(page);
    let typing = Rc::clone(&page.typing);
    use_hook(move || {
        let listener = page::window()
            .map(|window| Listener::capture(&window, "pointerdown", move |_| typing.note_pointer_down()));
        Rc::new(listener)
    });
    page
}

#[must_use]
pub fn use_terminal_page() -> TerminalPage {
    use_context::<TerminalPage>()
}

const fn variant(variant: helpers::ToastVariant) -> ToastVariant {
    match variant {
        helpers::ToastVariant::Info => ToastVariant::Info,
        helpers::ToastVariant::Warning => ToastVariant::Warning,
        helpers::ToastVariant::Error => ToastVariant::Error,
    }
}

impl Toasts for Frame {
    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        self.host.add_toast(NewToast {
            reported: toast.reported == Some(true),
            ..NewToast::timed(variant(toast.variant), toast.title, message)
        });
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        let action = toast.action.map(|action| toasts::ToastAction {
            label: action.label,
            icon: action.icon,
            on_click: toasts::Callback::new(move || (action.on_click)()),
        });
        let mut shown = NewToast::persistent(variant(toast.variant), toast.title, toast.message, action);
        if let toasts::ToastStay::Persistent { on_dismiss, .. } = &mut shown.stay {
            *on_dismiss = toast.on_dismiss.map(|run| toasts::Callback::new(move || run()));
        }
        self.host.add_toast(shown)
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
        self.drives.set(|drives| drives.note_user_interrupt(session_id));
    }

    fn notify_user_interrupt(&self, session_id: &str) {
        drop(self.frame.ask(NotifyUserInterrupt {
            session_id: session_id.to_owned(),
        }));
    }
}
