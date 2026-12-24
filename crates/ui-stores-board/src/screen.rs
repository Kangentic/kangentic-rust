//! Between the stores and the screens: what zustand's `useStore` and React's effects are in the original.
//!
//! ```ignore
//! let shows = show_store(sessions.store(), &SESSIONS);        // once, where the app starts
//! let title = use_shown(&BOARD, task_id, |board, task_id| title_of(board, task_id));
//! use_effect_on(project_id, move |project_id| app.hear(...)); // what comes back ends with the effect
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{Runtime, RuntimeGuard, current_scope_id, has_context, queue_effect, spawn_forever};
use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::{Failure, Request};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_ui_kit::link::Core;

use crate::{BoardState, Running, SessionState, State, Store, Subscription, start};

/// The board, as the screens draw it.
pub static BOARD: GlobalSignal<Rc<BoardState>> = Signal::global(Rc::default);
/// The sessions, as the screens draw them.
pub static SESSIONS: GlobalSignal<Rc<SessionState>> = Signal::global(Rc::default);

/// Where the screens run. A key, a timer or a message comes from outside, and whatever reads a signal or calls a
/// [`Callback`] then has to go in first.
#[derive(Clone)]
pub struct Screens(Rc<Runtime>);

impl Screens {
    /// Those of the component, or of the effect, that calls it.
    #[must_use]
    pub fn here() -> Self {
        Self(Runtime::current())
    }

    /// Is inside until what comes back is dropped.
    #[must_use = "dropping it goes out again"]
    pub fn enter(&self) -> RuntimeGuard {
        RuntimeGuard::new(Rc::clone(&self.0))
    }

    /// Runs work to its end, also when the component that started it goes away. It goes in by itself, so a timer
    /// or a page that closes can call it.
    pub fn spawn(&self, work: impl Future<Output = ()> + 'static) {
        let _screens = self.enter();
        spawn_forever(work);
    }
}

/// Puts a store's state in `shown` now and after every change, until what comes back is dropped.
///
/// Call it where the screens run. A change can come from a timer or a message, where no screen runs, so it
/// brings the screens' runtime along.
#[must_use = "dropping it stops the screens from hearing of a change"]
pub fn show_store<S: State>(store: &Store<S>, shown: &'static GlobalSignal<Rc<S>>) -> Subscription {
    let screens = Screens::here();
    let signal = shown.signal();
    let show = move |state| {
        let mut signal = signal;
        signal.set(state);
    };
    show(store.get());
    let source = store.clone();
    store.subscribe(move |_, _| {
        let _screens = screens.enter();
        // A listener before this one may have changed the store again.
        show(source.get());
    })
}

/// One part of a shown state. The component is drawn again only when `pick` gives another value.
pub fn use_shown<S: 'static, Of: Clone + PartialEq + 'static, Part: Clone + PartialEq + 'static>(
    shown: &'static GlobalSignal<Rc<S>>,
    of: Of,
    pick: impl Fn(&S, &Of) -> Part + 'static,
) -> Part {
    use_picked(of, move |of| pick(&shown.read(), of))
}

/// What `pick` reads from signals. The component is drawn again only when it gives another value.
pub fn use_picked<Of: Clone + PartialEq + 'static, Part: Clone + PartialEq + 'static>(
    of: Of,
    pick: impl Fn(&Of) -> Part + 'static,
) -> Part {
    use_memo(use_reactive((&of,), move |(of,)| pick(&of)))()
}

/// Runs `effect` once the component is drawn, and again whenever `of` is another value. What it gives back is
/// dropped before the next run and when the component goes away. When more than one effect of a component runs
/// again, all of them end before the first one starts.
///
/// It is React's `useEffect` with a list of dependencies. What it reads does not make it run again, which
/// `use_effect` of dioxus does.
///
/// The effects of a component run before those of the components inside it, and in React after them. Where that
/// matters, take [`use_effect_after_children`].
pub fn use_effect_on<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
) {
    use_effect_in_turn(of, effect, |run| run());
}

/// [`use_effect_on`], after each `use_effect_on` of the components inside this one that are drawn with it. Of two
/// effects like this, one inside the other, the outer one still runs first.
pub fn use_effect_after_children<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
) {
    // The task gets its turn after the effects that wait, unless one of them changes what is drawn.
    use_effect_in_turn(of, effect, |run| {
        spawn(async move { run() });
    });
}

/// Ends the effects of one component that are about to run again.
#[derive(Clone, Default)]
struct Ending(Rc<RefCell<Vec<Subscription>>>);

impl Ending {
    fn end_all(&self) {
        // In the order they were added, with nothing borrowed.
        let ending = self.0.take();
        drop(ending);
    }
}

fn use_effect_in_turn<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
    start: impl FnOnce(Box<dyn FnOnce()>) + 'static,
) {
    let last = use_hook(|| Rc::new(RefCell::new(None::<Of>)));
    let ends = use_hook(|| Rc::new(Cell::new(None::<Ends>)));
    let ending = use_hook(|| has_context().unwrap_or_else(|| provide_context(Ending::default())));
    if last.borrow().as_ref() == Some(&of) {
        return;
    }
    last.replace(Some(of.clone()));
    let scope = current_scope_id();
    let old = Rc::clone(&ends);
    ending
        .0
        .borrow_mut()
        .push(Subscription::new(move || drop(old.take())));
    let run = move || {
        ending.end_all();
        // Drawn twice before this ran: the run before this one took both ends, and started again since.
        drop(ends.take());
        ends.set(Some(effect(&of)));
    };
    // An effect runs in no component of its own, and needs one to start a task.
    queue_effect(move || Runtime::current().in_scope(scope, || start(Box::new(run))));
}

/// Whether the effect or the window that started some work is still there, and what ends with it: an
/// `AbortSignal`, or the `cancelled` of an effect. Clones are the same life.
#[derive(Clone, Default)]
pub struct Life(Rc<LifeState>);

#[derive(Default)]
struct LifeState {
    is_over: Cell<bool>,
    ends_with_it: RefCell<Vec<Subscription>>,
}

/// Ends a [`Life`] when it is dropped.
#[must_use = "dropping it ends the life"]
pub struct EndOfLife(Life);

impl Life {
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.0.is_over.get()
    }

    /// Drops the subscription when this ends.
    pub fn keep(&self, subscription: Subscription) {
        if !self.is_over() {
            self.0.ends_with_it.borrow_mut().push(subscription);
        }
    }

    pub fn end_on_drop(self) -> EndOfLife {
        EndOfLife(self)
    }
}

impl Drop for EndOfLife {
    fn drop(&mut self) {
        self.0.0.is_over.set(true);
        // Dropped one by one with nothing borrowed, in the order they were kept.
        let ended = self.0.0.ends_with_it.take();
        drop(ended);
    }
}

/// Asks the core at once, not when somebody awaits the answer. `spawn` runs the wait.
pub fn ask<Message: Request>(
    core: &Core,
    spawn: impl FnOnce(LocalBoxFuture<'static, ()>),
    message: Message,
) -> Running<Result<Message::Answer, CaughtError>> {
    let core = core.clone();
    start(spawn, async move { core.request(&message).await.map_err(caught) })
}

/// A failure of the core, as the stores know one.
#[must_use]
pub fn caught(failure: Failure) -> CaughtError {
    CaughtError {
        name: Some(failure.name),
        message: failure.message,
        code: failure.code.map(ErrorCode::Text),
        ..CaughtError::default()
    }
}
