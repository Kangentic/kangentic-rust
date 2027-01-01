//! Builds a pane's terminal once the pane has room for it, on a frame that builds no other terminal.
//!
//! The drawing that shows a pane costs enough by itself, and a tab that is not shown has no size to build for.
//! Whose turn it is comes from the window's [`TerminalInitQueue`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::queue_effect;
use dioxus::prelude::{use_context, use_hook};
use kangentic_ui_stores::Subscription;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use web_sys::HtmlElement;

use crate::reactive::Effect;
use crate::terminal::page_element::SizedElement;

/// What happens around a terminal of a pane. The newest one counts.
#[derive(Clone, Default)]
pub struct TerminalInitCallbacks {
    /// Runs right after the terminal was built, in the same frame.
    pub on_init: Option<Rc<dyn Fn()>>,
    /// Runs when the pane goes away or its terminal is built anew. No build waits any more then.
    pub on_cleanup: Option<Rc<dyn Fn()>>,
    /// Whether a terminal that the user opened goes first, as nobody asked for this one.
    pub steps_back: bool,
}

struct Waiting<Pane> {
    pane: Pane,
    queue: Rc<TerminalInitQueue>,
    is_initialized: Rc<Cell<bool>>,
    build: Box<dyn Fn()>,
    on_init: Box<dyn Fn()>,
    steps_back: bool,
    turn: RefCell<Option<Subscription>>,
    resizes: RefCell<Option<Subscription>>,
}

impl<Pane: SizedElement> Waiting<Pane> {
    fn stop_watching(&self) {
        let resizes = self.resizes.take();
        drop(resizes);
    }

    fn schedule(self: &Rc<Self>) {
        if self.is_initialized.get() || self.turn.borrow().is_some() {
            return;
        }
        let waits = Rc::downgrade(self);
        let take_turn = move || {
            if let Some(waiting) = waits.upgrade() {
                waiting.take_turn();
            }
        };
        let turn = if self.steps_back {
            self.queue.enqueue_behind(take_turn)
        } else {
            self.queue.enqueue(take_turn)
        };
        self.turn
            .replace(Some(Subscription::new(move || drop(turn))));
    }

    fn take_turn(&self) {
        let turn = self.turn.take();
        drop(turn);
        // A pane with no room waits for its size to change.
        if self.is_initialized.get() || !self.pane.has_room() {
            return;
        }
        (self.build)();
        self.is_initialized.set(true);
        self.stop_watching();
        (self.on_init)();
    }
}

/// Builds the terminal of `pane` when it can be: `runDeferredTerminalInit`. Dropping what comes back takes a
/// build that waits out of the queue, and `is_initialized` is false again.
#[must_use = "dropping it takes the terminal's turn away"]
pub fn run_deferred_terminal_init(
    queue: &Rc<TerminalInitQueue>,
    pane: impl SizedElement,
    is_initialized: &Rc<Cell<bool>>,
    build: Box<dyn Fn()>,
    on_init: Box<dyn Fn()>,
    steps_back: bool,
) -> Subscription {
    let waiting = Rc::new(Waiting {
        pane,
        queue: Rc::clone(queue),
        is_initialized: Rc::clone(is_initialized),
        build,
        on_init,
        steps_back,
        turn: RefCell::default(),
        resizes: RefCell::default(),
    });
    let waits = Rc::downgrade(&waiting);
    let resizes = waiting.pane.on_resize(Box::new(move |_| {
        let Some(waiting) = waits.upgrade() else {
            return;
        };
        if waiting.is_initialized.get() {
            waiting.stop_watching();
        } else {
            waiting.schedule();
        }
    }));
    waiting.resizes.replace(Some(resizes));
    waiting.schedule();
    Subscription::new(move || {
        let turn = waiting.turn.take();
        drop(turn);
        waiting.stop_watching();
        waiting.is_initialized.set(false);
    })
}

/// The terminal of one pane that comes and goes with it. `MadeWith` is what the terminal was built from: a
/// different font builds another one.
pub struct DeferredTerminalInit<Pane, MadeWith> {
    queue: Rc<TerminalInitQueue>,
    is_initialized: Rc<Cell<bool>>,
    callbacks: Rc<RefCell<TerminalInitCallbacks>>,
    running: Effect<(Option<Pane>, MadeWith)>,
}

impl<Pane: SizedElement, MadeWith: PartialEq> DeferredTerminalInit<Pane, MadeWith> {
    #[must_use]
    pub fn new(queue: Rc<TerminalInitQueue>) -> Self {
        Self {
            queue,
            is_initialized: Rc::default(),
            callbacks: Rc::default(),
            running: Effect::default(),
        }
    }

    /// Whether the terminal is there now. The same cell for as long as the pane lives.
    #[must_use]
    pub fn is_initialized(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.is_initialized)
    }

    /// Call it after each drawing. `pane` is `None` while the element is not there.
    pub fn after_draw(
        &self,
        pane: Option<Pane>,
        made_with: MadeWith,
        build: Box<dyn Fn()>,
        callbacks: TerminalInitCallbacks,
    ) {
        let steps_back = callbacks.steps_back;
        self.callbacks.replace(callbacks);
        let (queue, is_initialized) = (&self.queue, &self.is_initialized);
        let newest = &self.callbacks;
        self.running.update((pane, made_with), |(pane, _)| {
            let pane = pane.clone()?;
            let (shows, cleans) = (Rc::clone(newest), Rc::clone(newest));
            let on_init = Box::new(move || {
                let on_init = shows.borrow().on_init.clone();
                if let Some(on_init) = on_init {
                    on_init();
                }
            });
            let waiting =
                run_deferred_terminal_init(queue, pane, is_initialized, build, on_init, steps_back);
            Some(Subscription::new(move || {
                drop(waiting);
                let on_cleanup = cleans.borrow().on_cleanup.clone();
                if let Some(on_cleanup) = on_cleanup {
                    on_cleanup();
                }
            }))
        });
    }
}

/// Builds a pane's terminal when it can be, and gives whether it is there: `useDeferredTerminalInit`.
///
/// `pane` is the element of the page, `None` until it is mounted. The terminal is built anew when `made_with` is
/// another value. The queue is a context of the root.
pub fn use_deferred_terminal_init<MadeWith: PartialEq + 'static>(
    pane: Option<HtmlElement>,
    made_with: MadeWith,
    build: impl Fn() + 'static,
    callbacks: TerminalInitCallbacks,
) -> Rc<Cell<bool>> {
    let queue = use_context::<Rc<TerminalInitQueue>>();
    let init = use_hook(|| Rc::new(DeferredTerminalInit::<HtmlElement, MadeWith>::new(queue)));
    let is_initialized = init.is_initialized();
    queue_effect(move || init.after_draw(pane, made_with, Box::new(build), callbacks));
    is_initialized
}
