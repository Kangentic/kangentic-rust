//! A terminal in its pane, from its first size to its last byte: `useTerminal`.
//!
//! [`TerminalPane`] is the pane's part of it and decides everything. The terminal on the page is behind
//! [`PageTerminal`], and what the window's terminals share is the [`TerminalPage`].

mod echo;
mod find;
mod frame_hold;
mod held_grid;
mod hook;
pub mod incoming_write_queue;
mod mounting;
pub mod page_terminal;
pub mod pty_echo;
mod replay;
pub mod replay_width;
pub mod screen_switches;
pub mod terminal_link_handler;
pub mod terminal_repaint_wait;
pub mod theme;
mod web;
mod web_link_tip;
pub mod write_batcher;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::hooks::use_terminal::incoming_write_queue::{
    DEFAULT_INCOMING_CHUNK, IncomingWriteQueue, IncomingWrites, OutputTerminal,
};
use crate::hooks::use_terminal::terminal_repaint_wait::TerminalRepaintWait;
use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_domain::terminal::native_terminal_defaults;
use kangentic_shared_types::{PastedImageCapability, TerminalColorOverrides, TerminalCursorStyle};
use kangentic_ui_hooks::reactive::Effect;
use kangentic_ui_stores_board::{Running, Subscription, start};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_board::terminal::terminal_capture_registry::{
    TerminalCaptureReader, TerminalScrollbackCapture,
};
use kangentic_ui_utils_text::terminal::scroll_latency_probe::NotedStage;
use kangentic_ui_utils_text::terminal::terminal_font::{
    AppliedTerminalFont, PendingFontApply, resolve_terminal_font_size,
    resolve_terminal_line_height, schedule_font_apply, terminal_font_moved,
};
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;
use serde_json::Value;
use web_sys::HtmlElement;

use crate::frame::Frame;
use crate::terminal_page::TerminalPage;

pub use frame_hold::TERMINAL_FRAME_HOLD_ATTRIBUTE;
pub use hook::{TerminalHandle, use_terminal};
pub use mounting::{OpenTerminal, PageMenu, PaneLinks};
pub use replay::ReloadOptions;
pub use web::WebTerminal;

use echo::EchoState;
use find::FindState;
use frame_hold::HoldState;
use held_grid::GridState;
use mounting::Mounted;
use page_terminal::{PageTerminal, TerminalLook};
use pty_echo::TerminalGrid;
use replay::ReplayState;
use theme::resolve_terminal_background;

/// How long a terminal keeps its size before its program gets it.
const PTY_RESIZE_DEBOUNCE_MS: f64 = 200.0;

/// Whether a terminal that just came may take the keyboard. It is given the terminal's element.
pub type MayTakeArrivalFocus = Rc<dyn Fn(ArrivalFocusSite, Option<&HtmlElement>) -> bool>;

/// What a pane is given. The newest one counts, but the terminal keeps the session it was made for.
#[derive(Clone, Default)]
pub struct TerminalOptions {
    /// `None` for a terminal that shows no session.
    pub session_id: Option<String>,
    /// These are the settings. One with no value is the computer's own.
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub line_height: Option<f64>,
    pub cursor_style: Option<TerminalCursorStyle>,
    pub colors: Option<TerminalColorOverrides>,
    pub shell_name: Option<String>,
    /// Lets Escape through to what is around the terminal while the pointer is elsewhere.
    pub release_escape_when_pointer_outside: bool,
    pub paste_image_capability: Option<PastedImageCapability>,
    /// Runs each time the terminal shows its session, also when that failed.
    pub on_scrollback_settled: Option<Rc<dyn Fn()>>,
    /// Without it the terminal always may.
    pub may_take_arrival_focus: Option<MayTakeArrivalFocus>,
    /// The Kangentic browser beside the terminal.
    pub link_browser: Option<Rc<dyn TerminalLinkBrowser>>,
}

/// Whether a pane that keeps its terminal changed to another session. Nothing may do that: a terminal belongs to
/// the session it was made for.
#[must_use]
pub fn is_session_swap_without_remount(
    previous_session_id: Option<&str>,
    next_session_id: Option<&str>,
    has_live_terminal: bool,
) -> bool {
    has_live_terminal
        && previous_session_id.is_some()
        && next_session_id.is_some()
        && previous_session_id != next_session_id
}

/// What of the look makes the terminal take it again.
#[derive(Clone, PartialEq)]
struct LookWith {
    font_family: String,
    font_size: f64,
    line_height: f64,
    cursor_style: TerminalCursorStyle,
    colors: [Option<String>; 3],
}

/// One pane and its terminal.
pub struct TerminalPane {
    itself: Weak<Self>,
    frame: Frame,
    page: TerminalPage,
    options: RefCell<TerminalOptions>,
    mounted: RefCell<Option<Rc<Mounted>>>,
    /// The way of the session's output into the terminal.
    output: RefCell<Option<Rc<IncomingWriteQueue>>>,
    following: Effect<Option<String>>,
    /// The last session there was.
    last_session_id: RefCell<Option<String>>,
    replay: ReplayState,
    /// Whether another pane of the session has the output.
    is_suppressed: Cell<bool>,
    is_at_bottom: Cell<bool>,
    /// The terminal's size on its way to the program.
    resize_timer: RefCell<Option<Subscription>>,
    grid: GridState,
    hold: HoldState,
    echo: EchoState,
    find: FindState,
    repaint_wait: RefCell<Option<Rc<TerminalRepaintWait>>>,
    applied_font: RefCell<Option<AppliedTerminalFont>>,
    looks: Effect<LookWith>,
    /// The terminal's background now.
    background: RefCell<String>,
}

/// The session's output, for the queue.
struct Incoming {
    pane: Weak<TerminalPane>,
    page: TerminalPage,
    session_id: String,
}

impl IncomingWrites for Incoming {
    fn terminal(&self) -> Option<Rc<dyn OutputTerminal>> {
        let terminal = self.pane.upgrade()?.terminal()?;
        Some(terminal)
    }

    fn should_drop(&self) -> bool {
        let is_suppressed = self
            .pane
            .upgrade()
            .is_some_and(|pane| pane.is_suppressed.get());
        is_suppressed || self.page.parked.is_parked(&self.session_id)
    }

    fn should_hold(&self) -> bool {
        self.pane
            .upgrade()
            .is_some_and(|pane| pane.replay.is_pending.get() || pane.hold.keeps_output.get())
    }

    fn ack(&self, length: usize) {
        self.page.line.ack(&self.session_id, length);
    }

    fn slice_parsed(&self, length: usize) {
        self.page.probe.note_parsed(&self.session_id, length);
    }
}

impl TerminalPane {
    /// A pane with no terminal yet. Call [`Self::update`] after each drawing.
    #[must_use]
    pub fn new(frame: Frame, page: TerminalPage) -> Rc<Self> {
        Rc::new_cyclic(|itself| Self {
            itself: Weak::clone(itself),
            frame,
            page,
            options: RefCell::default(),
            mounted: RefCell::default(),
            output: RefCell::default(),
            following: Effect::default(),
            last_session_id: RefCell::default(),
            replay: ReplayState::default(),
            is_suppressed: Cell::new(false),
            is_at_bottom: Cell::new(true),
            resize_timer: RefCell::default(),
            grid: GridState::default(),
            hold: HoldState::default(),
            echo: EchoState::default(),
            find: FindState::default(),
            repaint_wait: RefCell::default(),
            applied_font: RefCell::default(),
            looks: Effect::default(),
            background: RefCell::default(),
        })
    }

    // ---- What the parts share.

    pub(crate) const fn frame(&self) -> &Frame {
        &self.frame
    }

    pub(crate) const fn page(&self) -> &TerminalPage {
        &self.page
    }

    pub(crate) fn terminal(&self) -> Option<Rc<dyn PageTerminal>> {
        let mounted = self.mounted.borrow();
        mounted.as_ref().map(|mounted| Rc::clone(&mounted.terminal))
    }

    /// An empty id is none.
    pub(crate) fn session_id(&self) -> Option<String> {
        let session_id = self.options.borrow().session_id.clone();
        session_id.filter(|id| !id.is_empty())
    }

    fn repaint_wait(&self) -> Option<Rc<TerminalRepaintWait>> {
        self.repaint_wait.borrow().clone()
    }

    fn now(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a time is far below 2^53")]
        let now = self.frame.host.now() as f64;
        now
    }

    fn trace(&self, event: &str, detail: impl FnOnce() -> Value) {
        if self.page.is_dev {
            let session_id = self.session_id();
            self.page
                .trace
                .trace_with(session_id.as_deref(), event, detail);
        }
    }

    /// Runs work up to its first wait, and lets the rest go on by itself.
    fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.frame.host.spawn(rest), work)
    }

    /// Runs `run` later with the pane, unless the pane is gone or what comes back is dropped first.
    fn later(
        self: &Rc<Self>,
        delay_ms: f64,
        run: impl FnOnce(&Rc<Self>) + 'static,
    ) -> Subscription {
        let pane = Rc::downgrade(self);
        self.frame.later(delay_ms, move || {
            if let Some(pane) = pane.upgrade() {
                run(&pane);
            }
        })
    }

    /// Is over after this long, counted from the call.
    fn sleep(&self, delay_ms: f64) -> LocalBoxFuture<'static, ()> {
        let (wake, woken) = oneshot::channel();
        let timer = self.frame.later(delay_ms, move || {
            // Nobody may be waiting any more.
            let _ = wake.send(());
        });
        Box::pin(woken.map(move |_| drop(timer)))
    }

    fn output(&self) -> Option<Rc<IncomingWriteQueue>> {
        self.output.borrow().clone()
    }

    /// Lets output that waited into the terminal.
    fn resume_output(&self) {
        if let Some(output) = self.output() {
            output.kick();
        }
    }

    fn drop_waiting_output(&self) -> usize {
        self.output().map_or(0, |output| output.reset())
    }

    fn output_settled(&self) -> LocalBoxFuture<'static, ()> {
        self.output()
            .map_or_else(|| ready(()).boxed_local(), |output| output.settled())
    }

    // ---- The look.

    fn configured_font_size(&self) -> f64 {
        resolve_terminal_font_size(self.options.borrow().font_size, &self.page.platform)
    }

    fn configured_look(&self) -> TerminalLook {
        let usual = native_terminal_defaults(&self.page.platform);
        let font_size = self.configured_font_size();
        let options = self.options.borrow();
        let family = options
            .font_family
            .clone()
            .filter(|family| !family.is_empty());
        TerminalLook {
            font_family: family.unwrap_or_else(|| usual.font_family.to_owned()),
            font_size,
            line_height: resolve_terminal_line_height(options.line_height),
            cursor_style: options.cursor_style.unwrap_or(usual.cursor_style),
            scrollback: self.scrollback_lines(),
            colors: options.colors.clone(),
        }
    }

    fn keep_background(&self, look: &TerminalLook) {
        let background = resolve_terminal_background(look.colors.as_ref()).to_owned();
        self.background.replace(background);
    }

    /// Gives the terminal its look, once its font is there.
    fn change_look(self: &Rc<Self>) -> Option<PendingFontApply> {
        let terminal = self.terminal()?;
        let look = self.configured_look();
        // The letters of a held size stay as they are.
        let applied_size = self.grid.conformed_font.get().unwrap_or(look.font_size);
        let has_moved = terminal_font_moved(
            self.applied_font.borrow().as_ref(),
            &look.font_family,
            applied_size,
        );
        let font = format!("{}px {}", look.font_size, look.font_family);
        let pane = Rc::clone(self);
        let apply = move || pane.apply_look(look);
        let spawn = &*self.page.spawn;
        Some(schedule_font_apply(
            has_moved,
            || terminal.load_font(&font),
            apply,
            spawn,
        ))
    }

    fn apply_look(self: &Rc<Self>, mut look: TerminalLook) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        look.font_size = self.grid.conformed_font.get().unwrap_or(look.font_size);
        look.scrollback = self.scrollback_lines();
        terminal.set_look(&look);
        self.keep_background(&look);
        self.fit();
        let has_moved = terminal_font_moved(
            self.applied_font.borrow().as_ref(),
            &look.font_family,
            look.font_size,
        );
        if has_moved {
            self.applied_font.replace(Some(AppliedTerminalFont {
                family: look.font_family,
                size: look.font_size,
            }));
            let mounted = self.mounted.borrow().clone();
            if let Some(mounted) = mounted {
                self.page.webgl.font_changed(&mounted.renderer_key);
            }
        }
    }

    // ---- The session.

    /// Takes what the pane is given now. Call it after each drawing.
    pub fn update(self: &Rc<Self>, options: TerminalOptions) {
        let before = self.options.replace(options);
        drop(before);
        self.warn_of_another_session();
        self.following.update(self.session_id(), |session_id| {
            let session_id = session_id.as_deref()?;
            Some(self.follow_session(session_id))
        });
        let TerminalLook {
            font_family,
            font_size,
            line_height,
            cursor_style,
            colors,
            ..
        } = self.configured_look();
        let colors = colors.map_or([None, None, None], |colors| {
            [colors.background, colors.foreground, colors.cursor]
        });
        let with = LookWith {
            font_family,
            font_size,
            line_height,
            cursor_style,
            colors,
        };
        self.looks.update(with, |_| {
            let pending = self.change_look()?;
            Some(Subscription::new(move || pending.cancel()))
        });
    }

    fn warn_of_another_session(&self) {
        let next = self.options.borrow().session_id.clone();
        let previous = self.last_session_id.borrow().clone();
        let has_terminal = self.mounted.borrow().is_some();
        if self.page.is_dev
            && is_session_swap_without_remount(previous.as_deref(), next.as_deref(), has_terminal)
        {
            tracing::error!(
                ?previous,
                ?next,
                "a pane changed its session and kept its terminal: give it a key",
            );
        }
        if next.is_some() {
            self.last_session_id.replace(next);
        }
    }

    fn follow_session(self: &Rc<Self>, session_id: &str) -> Subscription {
        let incoming = Incoming {
            pane: Rc::downgrade(self),
            page: self.page.clone(),
            session_id: session_id.to_owned(),
        };
        let microtasks = Rc::clone(&self.page.microtasks);
        let output =
            IncomingWriteQueue::new(Box::new(incoming), microtasks, DEFAULT_INCOMING_CHUNK);
        self.output.replace(Some(Rc::clone(&output)));
        let (pane, queue, session) = (
            Rc::downgrade(self),
            Rc::clone(&output),
            session_id.to_owned(),
        );
        let data = self.page.line.on_data(Box::new(move |of_session, data| {
            let Some(pane) = pane.upgrade().filter(|_| of_session == session) else {
                return;
            };
            let length = kangentic_shared_domain::js::length(data);
            let probe = &pane.page.probe;
            probe.note_stage(&session, NotedStage::Arrive, Some(length), None);
            if let Some(wait) = pane.repaint_wait() {
                wait.note_output(data);
            }
            queue.push(data);
        }));
        let size = self.follow_pty_size(session_id);
        let capture = self.register_capture(session_id);
        let revealed = {
            let pane = Rc::downgrade(self);
            self.page.parked.on_reveal(session_id, move || {
                if let Some(pane) = pane.upgrade() {
                    pane.reload_scrollback(ReloadOptions::QUIET);
                }
            })
        };
        let refocused = {
            let pane = Rc::downgrade(self);
            let reload = move || {
                if let Some(pane) = pane.upgrade().filter(|pane| !pane.replay.is_pending.get()) {
                    pane.reload_scrollback(ReloadOptions::QUIET);
                }
            };
            self.page
                .focused
                .on_terminal_refocus(session_id, Rc::new(reload))
        };
        let pane = Rc::downgrade(self);
        Subscription::new(move || {
            drop(data);
            if let Some(pane) = pane.upgrade() {
                pane.output.take();
                pane.drop_frame_hold("session-change");
            }
            output.reset();
            drop((size, capture, revealed, refocused));
        })
    }

    /// Lets others read what the terminal shows.
    fn register_capture(self: &Rc<Self>, session_id: &str) -> Registration {
        let pane = Rc::downgrade(self);
        let reader: TerminalCaptureReader = Rc::new(move || {
            let terminal = pane.upgrade().and_then(|pane| pane.terminal());
            Some(match terminal {
                Some(terminal) => TerminalScrollbackCapture {
                    visible_lines: terminal.viewport_lines(),
                    at_bottom: terminal.place().is_at_bottom(),
                },
                None => TerminalScrollbackCapture {
                    visible_lines: Vec::new(),
                    at_bottom: true,
                },
            })
        });
        let captures = Rc::clone(&self.page.captures);
        captures.register(session_id, Rc::clone(&reader));
        let session_id = session_id.to_owned();
        Registration::new(move || captures.unregister(&session_id, Some(&reader)))
    }

    // ---- What the pane's host asks.

    /// Fits the terminal to its pane.
    pub fn fit(self: &Rc<Self>) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        let was_at_bottom = self.is_at_bottom.get();
        // Whether it fits is nothing to act on here, as in the original.
        let _ = self.fit_terminal("fit", true);
        if was_at_bottom {
            terminal.scroll_to_bottom();
        }
    }

    /// Sends a size that waits to the program now.
    pub fn flush_resize(self: &Rc<Self>) {
        let (Some(terminal), Some(session_id)) = (self.terminal(), self.session_id()) else {
            return;
        };
        let waiting = self.resize_timer.take();
        if waiting.is_some() {
            drop(waiting);
            self.send_grid(&session_id, terminal.grid(), "flush");
        }
    }

    /// The terminal took another size.
    pub fn resized(self: &Rc<Self>) {
        self.replay.forget_rest();
        let mounted = self.mounted.borrow().clone();
        let Some(mounted) = mounted else {
            return;
        };
        let Some(session_id) = mounted.session_id.clone() else {
            return;
        };
        if self.hold.skips_resize_send.get() {
            return;
        }
        let grid = mounted.terminal.grid();
        let timer = self.later(PTY_RESIZE_DEBOUNCE_MS, move |pane| {
            pane.resize_timer.take();
            pane.send_grid(&session_id, grid, "debounced-onResize");
        });
        self.resize_timer.replace(Some(timer));
    }

    pub fn focus(&self) {
        if let Some(terminal) = self.terminal() {
            terminal.focus();
        }
    }

    /// Pastes the text, or says that there is no terminal to paste into.
    pub fn paste(&self, text: &str) -> bool {
        let terminal = self.terminal();
        if let Some(terminal) = &terminal {
            terminal.paste(text);
        }
        terminal.is_some()
    }

    /// Whether the terminal waits for what its session printed.
    #[must_use]
    pub fn is_scrollback_pending(&self) -> bool {
        self.replay.is_pending.get()
    }

    /// Throws the session's output away while another pane shows it: `suppressDataRef`.
    pub fn set_suppressed(&self, is_suppressed: bool) {
        self.is_suppressed.set(is_suppressed);
    }

    #[must_use]
    pub fn dimensions(&self) -> Option<TerminalGrid> {
        self.terminal().map(|terminal| terminal.grid())
    }
}
