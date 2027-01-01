//! The frame hold: after a layout change that resizes terminals, each of them keeps the frame it has until
//! the agent's frame at the new size is in, and then draws that once.
//!
//! The change itself lands at once. For a few frames after it, the landing, a terminal inside that gets a new
//! size holds its frame ([`TerminalLayouts::is_landing_for`]) instead of drawing the old text at the new size.
//! Outside a landing a terminal follows its size at once.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_shared_domain::js;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use serde_json::{Value, json};

use crate::page::{Frames, Timers};

/// A landing ends by this long after it started, however long its layout keeps moving, once the page has
/// drawn [`LAYOUT_LANDING_MIN_FRAMES`] frames or a terminal has fitted in it.
pub const LAYOUT_LANDING_CAP_MS: f64 = 700.0;
/// A landing that no terminal has fitted in stays open until the page has drawn this many frames. The change
/// takes a few frames to reach its terminals, and a busy page draws its first one late.
pub const LAYOUT_LANDING_MIN_FRAMES: u32 = 8;
/// A landing ends by this long after it started whatever its frames: a window that goes out of sight draws
/// none.
pub const LAYOUT_LANDING_STARVED_CAP_MS: f64 = 5000.0;
/// A landing stays open at least this long, however still its layout is.
pub const LAYOUT_LANDING_MIN_MS: f64 = 150.0;
/// A landing that no terminal has fitted in stays open this long.
pub const LAYOUT_LANDING_IDLE_MS: f64 = 500.0;
/// Marks an element that layout changes land in: a layer of windows, the Command Terminal panel, the bottom
/// panel.
pub const LAYOUT_SCOPE_ATTRIBUTE: &str = "data-terminal-layout-scope";
/// How many frames in a row the layout has to be still before its landing ends. The change moves on from one
/// element to the next a frame at a time.
const SETTLED_FRAMES: u32 = 2;
/// How long to wait for a frame before going on without one.
const NEXT_FRAME_FALLBACK_MS: f64 = 50.0;

/// An element of the page as a layout change sees it. A clone is the same element, and two are equal when they
/// are the same one.
pub trait LayoutElement: Clone + PartialEq + 'static {
    fn is_connected(&self) -> bool;
    /// Whether `other` is this element or inside it.
    fn contains(&self, other: &Self) -> bool;
    /// The nearest element with [`LAYOUT_SCOPE_ATTRIBUTE`], from this one outward.
    fn closest_layout_scope(&self) -> Option<Self>;
    /// Left, top, width and height of every terminal pane inside, and of the grid each terminal draws, in the
    /// page's order.
    fn terminal_boxes(&self) -> Vec<[f64; 4]>;
    /// Its test id, or its tag. Only the trace reads it.
    fn trace_name(&self) -> String;
}

/// The scope that a layout change at `element` lands in.
pub fn terminal_layout_scope_of<Element: LayoutElement>(
    element: Option<&Element>,
) -> Option<Element> {
    element?.closest_layout_scope()
}

/// Runs `run` on the next frame with the frame's time, which everything in one frame shares. A window that
/// draws no frame gets `None` after 50 ms.
pub fn next_frame(
    timers: &Rc<dyn Timers>,
    frames: &dyn Frames,
    run: impl FnOnce(Option<f64>) + 'static,
) {
    let run = Rc::new(Cell::new(Some(run)));
    let fallback = {
        let run = Rc::clone(&run);
        let without_frame = move || {
            if let Some(run) = run.take() {
                run(None);
            }
        };
        timers.set_timeout(NEXT_FRAME_FALLBACK_MS, Box::new(without_frame))
    };
    let timers = Rc::clone(timers);
    frames.request_frame(Box::new(move |frame_time| {
        timers.clear_timeout(fallback);
        if let Some(run) = run.take() {
            run(Some(frame_time));
        }
    }));
}

#[derive(Default)]
struct FrameCount {
    frames: Cell<u32>,
    last_frame_time: Cell<Option<f64>>,
    is_done: Cell<bool>,
}

/// Counts the frames that are drawn while something is hidden, for the trace. Start it as the thing is hidden.
pub struct HiddenFrameCount(Rc<FrameCount>);

impl HiddenFrameCount {
    #[must_use]
    pub fn start(frames: &Rc<dyn Frames>) -> Self {
        let count = Rc::new(FrameCount::default());
        count_next_frame(Rc::clone(&count), Rc::clone(frames));
        Self(count)
    }

    /// Stops the count as the thing is shown again. `shown_at` is what [`next_frame`] gave for the frame that
    /// shows it: when the count had that frame already, it was not a hidden one.
    #[must_use]
    pub fn finish(self, shown_at: Option<f64>) -> u32 {
        self.0.is_done.set(true);
        let has_shown_frame = shown_at.is_some() && shown_at == self.0.last_frame_time.get();
        self.0.frames.get() - u32::from(has_shown_frame)
    }
}

fn count_next_frame(count: Rc<FrameCount>, frames: Rc<dyn Frames>) {
    let next = Rc::clone(&frames);
    frames.request_frame(Box::new(move |frame_time| {
        if count.is_done.get() {
            return;
        }
        count.frames.set(count.frames.get() + 1);
        count.last_frame_time.set(Some(frame_time));
        count_next_frame(count, next);
    }));
}

struct Landing<Element> {
    scope: Element,
    started_at: f64,
    /// How many times a terminal has fitted in it.
    fits: Cell<u32>,
    /// Goes up with every change that joins it and every fit.
    activity: Cell<u32>,
}

/// How far a landing has come.
#[derive(Default)]
struct Settling {
    seen_activity: Option<u32>,
    seen_layout: Option<Vec<[f64; 4]>>,
    still_frames: u32,
    drawn_frames: u32,
}

/// The layout changes of one window.
pub struct TerminalLayouts<Element> {
    timers: Rc<dyn Timers>,
    frames: Rc<dyn Frames>,
    trace: Rc<TerminalTrace>,
    /// Whether the window is out of sight now (`document.visibilityState`).
    is_page_hidden: Box<dyn Fn() -> bool>,
    landings: RefCell<Vec<Rc<Landing<Element>>>>,
}

impl<Element: LayoutElement> TerminalLayouts<Element> {
    pub fn new(
        timers: Rc<dyn Timers>,
        frames: Rc<dyn Frames>,
        trace: Rc<TerminalTrace>,
        is_page_hidden: Box<dyn Fn() -> bool>,
    ) -> Rc<Self> {
        Rc::new(Self {
            timers,
            frames,
            trace,
            is_page_hidden,
            landings: RefCell::default(),
        })
    }

    /// Makes a layout change of the user's that resizes terminals inside `scope`, at once, and opens a landing
    /// there. One that is open already takes the change in.
    ///
    /// Nothing holds a frame without a scope or in a window that is out of sight. A change that the user did
    /// not make themselves never comes through here.
    pub fn run_layout_change(self: &Rc<Self>, scope: Option<&Element>, change: impl FnOnce()) {
        let scope = scope.filter(|scope| scope.is_connected() && !(self.is_page_hidden)());
        let Some(scope) = scope else {
            change();
            return;
        };
        let open = {
            let landings = self.landings.borrow();
            landings
                .iter()
                .find(|landing| landing.scope == *scope)
                .cloned()
        };
        if let Some(open) = open {
            open.activity.set(open.activity.get() + 1);
            change();
            return;
        }
        let landing = Rc::new(Landing {
            scope: scope.clone(),
            started_at: self.timers.now(),
            fits: Cell::new(0),
            activity: Cell::new(1),
        });
        self.landings.borrow_mut().push(Rc::clone(&landing));
        let detail = || json!({ "scope": scope.trace_name() });
        self.trace.trace_with(None, "layout-landing-begin", detail);
        change();
        self.settle(landing, Settling::default());
    }

    /// Looks at a landing on each frame until it may end.
    fn settle(self: &Rc<Self>, landing: Rc<Landing<Element>>, mut settling: Settling) {
        let layouts = Rc::clone(self);
        next_frame(&self.timers, &*self.frames, move |frame_time| {
            if frame_time.is_some() {
                settling.drawn_frames += 1;
            }
            let elapsed = layouts.timers.now() - landing.started_at;
            if settling.is_over(&landing, elapsed) {
                layouts.end(&landing);
            } else {
                layouts.settle(landing, settling);
            }
        });
    }

    fn end(&self, landing: &Rc<Landing<Element>>) {
        let mut landings = self.landings.borrow_mut();
        landings.retain(|open| !Rc::ptr_eq(open, landing));
        drop(landings);
        let duration_ms = whole(self.timers.now() - landing.started_at);
        let detail = || json!({ "durationMs": duration_ms });
        self.trace.trace_with(None, "layout-landing-end", detail);
    }

    /// Says that a terminal took a new size: the change has reached it.
    pub fn note_terminal_fit(&self, element: Option<&Element>) {
        let Some(element) = element else {
            return;
        };
        for landing in self.landings.borrow().iter() {
            if landing.scope.contains(element) {
                landing.fits.set(landing.fits.get() + 1);
                landing.activity.set(landing.activity.get() + 1);
            }
        }
    }

    /// Whether a layout change is landing in a scope that holds `element`.
    #[must_use]
    pub fn is_landing_for(&self, element: Option<&Element>) -> bool {
        let landings = self.landings.borrow();
        element.is_some_and(|element| {
            landings
                .iter()
                .any(|landing| landing.scope.contains(element))
        })
    }
}

impl Settling {
    /// Takes one frame in and says whether the landing is over.
    fn is_over<Element: LayoutElement>(
        &mut self,
        landing: &Landing<Element>,
        elapsed: f64,
    ) -> bool {
        let has_fit = landing.fits.get() > 0;
        let may_end = has_fit
            || self.drawn_frames >= LAYOUT_LANDING_MIN_FRAMES
            || elapsed >= LAYOUT_LANDING_STARVED_CAP_MS;
        if elapsed >= LAYOUT_LANDING_CAP_MS && may_end {
            return true;
        }
        let activity = Some(landing.activity.get());
        let layout = Some(landing.scope.terminal_boxes());
        if activity == self.seen_activity && layout == self.seen_layout {
            self.still_frames += 1;
            let least_ms = if has_fit {
                LAYOUT_LANDING_MIN_MS
            } else {
                LAYOUT_LANDING_IDLE_MS
            };
            if self.still_frames >= SETTLED_FRAMES && elapsed >= least_ms && may_end {
                return true;
            }
        } else {
            self.still_frames = 0;
        }
        self.seen_activity = activity;
        self.seen_layout = layout;
        false
    }
}

/// A number of milliseconds as the trace writes it.
#[must_use]
pub fn whole(ms: f64) -> Value {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in one run of the app"
    )]
    let whole = js::round(ms) as i64;
    whole.into()
}
