//! Between the stores and the screens: what zustand's `useStore` and React's effects are in the original.
//!
//! ```ignore
//! let shows = show_store(sessions.store(), &SESSIONS);        // once, where the app starts
//! let title = use_shown(&BOARD, task_id, |board, task_id| title_of(board, task_id));
//! use_effect_on(project_id, move |project_id| app.hear(...)); // what comes back ends with the effect
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{Runtime, RuntimeGuard, queue_effect};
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

/// Puts a store's state in `shown` now and after every change, until what comes back is dropped.
///
/// Call it where the screens run. A change can come from a timer or a message, where no screen runs, so it
/// brings the screens' runtime along.
#[must_use = "dropping it stops the screens from hearing of a change"]
pub fn show_store<S: State>(store: &Store<S>, shown: &'static GlobalSignal<Rc<S>>) -> Subscription {
    let runtime = Runtime::current();
    let signal = shown.signal();
    let show = move |state| {
        let mut signal = signal;
        signal.set(state);
    };
    show(store.get());
    let source = store.clone();
    store.subscribe(move |_, _| {
        let _screens = RuntimeGuard::new(Rc::clone(&runtime));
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
/// dropped before the next run and when the component goes away.
///
/// It is React's `useEffect` with a list of dependencies. What it reads does not make it run again, which
/// `use_effect` of dioxus does.
pub fn use_effect_on<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
) {
    let last = use_hook(|| Rc::new(RefCell::new(None::<Of>)));
    let ends = use_hook(|| Rc::new(Cell::new(None::<Ends>)));
    if last.borrow().as_ref() == Some(&of) {
        return;
    }
    last.replace(Some(of.clone()));
    queue_effect(move || {
        drop(ends.take());
        ends.set(Some(effect(&of)));
    });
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
