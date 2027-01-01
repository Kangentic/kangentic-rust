//! Holds the terminals at their size while something is dragged larger or smaller, so each is resized once.
//!
//! A drag opens a gesture and ends it. One that nobody ended would hold every terminal for good, so the gate
//! ends it itself as soon as the pointer shows that its button is up.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::{Microtasks, TimerId, Timers};
use serde_json::{Value, json};

const PRIMARY_BUTTON: u16 = 1;
pub const WINDOW_RESIZE_SETTLE_MS: f64 = 150.0;
/// The edge of the app's own window has no pointer in the page.
const WINDOW_RESIZE_POINTER_ID: i32 = -1;

/// What the gate hears from the page's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateEvent {
    PointerMove,
    PointerOver,
    PointerDown,
    PointerUp,
    PointerCancel,
    Blur,
    Resize,
}

impl GateEvent {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PointerMove => "pointermove",
            Self::PointerOver => "pointerover",
            Self::PointerDown => "pointerdown",
            Self::PointerUp => "pointerup",
            Self::PointerCancel => "pointercancel",
            Self::Blur => "blur",
            Self::Resize => "resize",
        }
    }

    /// Whether it is heard on the way down (`capture`), before whoever it is meant for.
    #[must_use]
    pub const fn is_first(self) -> bool {
        !matches!(self, Self::Blur | Self::Resize)
    }
}

/// The pointer of an event. The button that changed is 0 for the primary one, and -1 for none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatePointer {
    pub id: i32,
    pub buttons: u16,
    pub button: i16,
}

impl GatePointer {
    fn is_primary_held(self) -> bool {
        self.buttons & PRIMARY_BUTTON != 0
    }
}

/// The page's window.
pub trait GatePage {
    /// Calls `run` for each event until what comes back is dropped. An event without a pointer brings none.
    fn listen(&self, event: GateEvent, run: Box<dyn Fn(Option<GatePointer>)>) -> Subscription;
    /// Sends `terminal-panel-resize` to the page: every terminal takes the size of its pane.
    fn resize_terminals(&self);
}

type Call = Box<dyn FnOnce()>;

struct OpenGesture {
    owner: &'static str,
    pointer_id: i32,
    on_abandoned: Cell<Option<Call>>,
    is_open: Cell<bool>,
}

/// A drag that holds the terminals until [`Self::end`]. A clone is the same drag.
#[derive(Clone)]
pub struct ManagerResizeGesture {
    gate: Weak<Gate>,
    gesture: Rc<OpenGesture>,
}

impl ManagerResizeGesture {
    /// Ends it. A second call does nothing.
    pub fn end(&self) {
        if let Some(gate) = self.gate.upgrade() {
            gate.close(&self.gesture);
        }
    }
}

/// The edge of the app's window while it is dragged.
struct WindowDrag {
    gesture: ManagerResizeGesture,
    settle: Option<TimerId>,
}

struct Gate {
    itself: Weak<Self>,
    page: Rc<dyn GatePage>,
    timers: Rc<dyn Timers>,
    microtasks: Rc<dyn Microtasks>,
    trace: Rc<TerminalTrace>,
    gestures: RefCell<Vec<Rc<OpenGesture>>>,
    /// One call only: a newer one takes its place.
    deferred: Cell<Option<Call>>,
    listeners: RefCell<Vec<Subscription>>,
    last_window_resize_at: Cell<f64>,
    window_drag: RefCell<Option<WindowDrag>>,
    window_resizes: RefCell<Option<Subscription>>,
}

impl Drop for Gate {
    /// `dispose`
    fn drop(&mut self) {
        if let Some(settle) = self.window_drag.take().and_then(|drag| drag.settle) {
            self.timers.clear_timeout(settle);
        }
    }
}

/// The one gate of a page. A clone is the same gate, and it stops listening when the last one is gone.
#[derive(Clone)]
pub struct ManagerResizeGate(Rc<Gate>);

impl ManagerResizeGate {
    /// `createManagerResizeGate`, with what the app's own gate is given: after a drag of the app's window every
    /// terminal takes its new size.
    #[must_use]
    pub fn new(
        page: Rc<dyn GatePage>,
        timers: Rc<dyn Timers>,
        microtasks: Rc<dyn Microtasks>,
        trace: Rc<TerminalTrace>,
    ) -> Self {
        let gate = Rc::new_cyclic(|itself| Gate {
            itself: Weak::clone(itself),
            page,
            timers,
            microtasks,
            trace,
            gestures: RefCell::default(),
            deferred: Cell::new(None),
            listeners: RefCell::default(),
            last_window_resize_at: Cell::new(f64::NEG_INFINITY),
            window_drag: RefCell::new(None),
            window_resizes: RefCell::new(None),
        });
        let resizes = gate.page.listen(
            GateEvent::Resize,
            gate.calls(|gate, _| gate.on_window_resize()),
        );
        gate.window_resizes.replace(Some(resizes));
        Self(gate)
    }

    /// Opens a gesture (`beginManagerResize`). `on_abandoned` finishes the drag for its owner when the pointer
    /// let go and the owner did not hear of it.
    pub fn begin(
        &self,
        owner: &'static str,
        pointer_id: i32,
        on_abandoned: impl FnOnce() + 'static,
    ) -> ManagerResizeGesture {
        self.0.begin(owner, pointer_id, Box::new(on_abandoned))
    }

    /// `isManagerResizeInProgress`
    #[must_use]
    pub fn is_in_progress(&self) -> bool {
        !self.0.gestures.borrow().is_empty()
    }

    /// Runs `call` when the last open gesture ends (`deferUntilManagerResizeEnds`). Only the newest call is
    /// kept.
    pub fn defer_until_ends(&self, call: impl FnOnce() + 'static) {
        self.0.deferred.set(Some(Box::new(call)));
    }
}

impl Gate {
    /// `run` with the gate, as long as there is one.
    fn calls<Given: 'static>(&self, run: impl Fn(&Self, Given) + 'static) -> Box<dyn Fn(Given)> {
        let gate = Weak::clone(&self.itself);
        Box::new(move |given| {
            if let Some(gate) = gate.upgrade() {
                run(&gate, given);
            }
        })
    }

    fn begin(
        &self,
        owner: &'static str,
        pointer_id: i32,
        on_abandoned: Call,
    ) -> ManagerResizeGesture {
        let gesture = Rc::new(OpenGesture {
            owner,
            pointer_id,
            on_abandoned: Cell::new(Some(on_abandoned)),
            is_open: Cell::new(true),
        });
        let open = {
            let mut gestures = self.gestures.borrow_mut();
            gestures.push(Rc::clone(&gesture));
            gestures.len()
        };
        self.trace(
            "manager-resize-begin",
            || json!({ "owner": owner, "open": open }),
        );
        if self.listeners.borrow().is_empty() {
            let listeners = self.listen_to_pointers();
            self.listeners.replace(listeners);
        }
        ManagerResizeGesture {
            gate: Weak::clone(&self.itself),
            gesture,
        }
    }

    fn trace(&self, event: &str, detail: impl FnOnce() -> Value) {
        self.trace.trace_with(None, event, detail);
    }

    fn close(&self, gesture: &Rc<OpenGesture>) {
        if !gesture.is_open.replace(false) {
            return;
        }
        // It may hold the gesture itself.
        drop(gesture.on_abandoned.take());
        let is_last = {
            let mut gestures = self.gestures.borrow_mut();
            gestures.retain(|open| !Rc::ptr_eq(open, gesture));
            gestures.is_empty()
        };
        if !is_last {
            return;
        }
        drop(self.listeners.take());
        if let Some(call) = self.deferred.take() {
            call();
        }
    }

    fn abandon(&self, gesture: &Rc<OpenGesture>, reason: GateEvent) {
        if !gesture.is_open.get() {
            return;
        }
        self.trace(
            "manager-resize-abandoned",
            || json!({ "owner": gesture.owner, "reason": reason.name() }),
        );
        if let Some(finish) = gesture.on_abandoned.take() {
            finish();
        }
        self.close(gesture);
    }

    /// The open gestures of a pointer, or all of them without one.
    fn gestures_of(&self, pointer: Option<GatePointer>) -> Vec<Rc<OpenGesture>> {
        let gestures = self.gestures.borrow();
        let of_pointer = gestures
            .iter()
            .filter(|gesture| pointer.is_none_or(|pointer| pointer.id == gesture.pointer_id));
        of_pointer.cloned().collect()
    }

    fn sweep(&self, reason: GateEvent, pointer: Option<GatePointer>) {
        for gesture in self.gestures_of(pointer) {
            self.abandon(&gesture, reason);
        }
    }

    fn listen_to_pointers(&self) -> Vec<Subscription> {
        use GateEvent::{Blur, PointerCancel, PointerDown, PointerMove, PointerOver, PointerUp};
        let without_button = |event| {
            self.calls(move |gate, pointer: Option<GatePointer>| {
                if !pointer.is_some_and(GatePointer::is_primary_held) {
                    gate.sweep(event, pointer);
                }
            })
        };
        // A second button pressed during a drag is no new press of the first.
        let on_press = self.calls(|gate, pointer: Option<GatePointer>| {
            if !pointer.is_some_and(|pointer| pointer.is_primary_held() && pointer.button != 0) {
                gate.sweep(PointerDown, pointer);
            }
        });
        let on_release =
            |event| self.calls(move |gate, pointer| gate.after_release(event, pointer));
        vec![
            self.page.listen(PointerMove, without_button(PointerMove)),
            self.page.listen(PointerOver, without_button(PointerOver)),
            self.page.listen(PointerDown, on_press),
            self.page.listen(PointerUp, on_release(PointerUp)),
            self.page.listen(PointerCancel, on_release(PointerCancel)),
            self.page
                .listen(Blur, self.calls(|gate, _| gate.sweep(Blur, None))),
        ]
    }

    /// The gate hears a release before the owner does, so it looks later whether the owner ended its drag. It
    /// looks only at those that were open then: a fast hand has the next drag open by the time it does.
    fn after_release(&self, event: GateEvent, pointer: Option<GatePointer>) {
        let open = self.gestures_of(pointer);
        if open.is_empty() {
            return;
        }
        let look = self.calls(move |gate, ()| {
            for gesture in &open {
                gate.abandon(gesture, event);
            }
        });
        self.timers.set_timeout(0.0, Box::new(move || look(())));
    }

    /// The app's window has a new size. One such event is a maximize or a snap. More of them in a row are its
    /// edge being dragged, which then holds the terminals as any other drag does.
    fn on_window_resize(&self) {
        let now = self.timers.now();
        let is_run = now - self.last_window_resize_at.replace(now) < WINDOW_RESIZE_SETTLE_MS;
        if self.window_drag.borrow().is_none() {
            if !is_run {
                return;
            }
            let abandoned = self.calls(|gate, ()| {
                if let Some(drag) = gate.window_drag.take() {
                    gate.clear(drag.settle);
                    gate.announce_soon();
                }
            });
            let gesture = self.begin(
                "os-window",
                WINDOW_RESIZE_POINTER_ID,
                Box::new(move || abandoned(())),
            );
            self.window_drag.replace(Some(WindowDrag {
                gesture,
                settle: None,
            }));
        }
        let finish = self.calls(|gate, ()| gate.finish_window_drag());
        let settle = self
            .timers
            .set_timeout(WINDOW_RESIZE_SETTLE_MS, Box::new(move || finish(())));
        let before = self
            .window_drag
            .borrow_mut()
            .as_mut()
            .and_then(|drag| drag.settle.replace(settle));
        self.clear(before);
    }

    fn clear(&self, timer: Option<TimerId>) {
        if let Some(timer) = timer {
            self.timers.clear_timeout(timer);
        }
    }

    fn finish_window_drag(&self) {
        // Its timer is the one that runs now.
        let Some(drag) = self.window_drag.take() else {
            return;
        };
        drag.gesture.end();
        self.announce_soon();
    }

    fn announce_soon(&self) {
        let announce = self.calls(|gate, ()| gate.announce_window_resize_end());
        self.microtasks
            .queue_microtask(Box::new(move || announce(())));
    }

    /// Resizes the terminals, or does so with the drag that is still open.
    fn announce_window_resize_end(&self) {
        if self.gestures.borrow().is_empty() {
            self.page.resize_terminals();
            return;
        }
        let held = self.deferred.take();
        let page = Rc::clone(&self.page);
        self.deferred.set(Some(Box::new(move || {
            if let Some(held) = held {
                held();
            }
            page.resize_terminals();
        })));
    }
}
