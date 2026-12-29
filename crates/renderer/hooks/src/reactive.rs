//! How a component reads a store, and how it does something after it was drawn.
//!
//! The store crates know no screen library. This is the one place where their [`Store`] meets `dioxus`.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::{schedule_update, use_hook};
use kangentic_ui_stores::{State, Store, Subscription};

/// Reads a part of a store, and draws the component again when that part is another value:
/// `useSessionStore((state) => state.commandBarVisible)`.
///
/// `select` can use what the component was given, and its newest version counts. The store has to stay the
/// same one as long as the component lives.
pub fn use_store<S: State, T: Clone + PartialEq + 'static>(
    store: &Store<S>,
    select: impl Fn(&S) -> T + 'static,
) -> T {
    let read = store.clone();
    use_followed(
        |changed| vec![store.subscribe(move |_, _| changed())],
        move || select(&read.get()),
    )
}

/// The value `read` gives, kept up to date: `useSyncExternalStore`, for what comes from several stores or from
/// no store.
///
/// `subscribe` runs once, when the component is first drawn, and calls back whenever the value may be another.
pub fn use_followed<T: Clone + PartialEq + 'static>(
    subscribe: impl FnOnce(Rc<dyn Fn()>) -> Vec<Subscription>,
    read: impl Fn() -> T + 'static,
) -> T {
    let follower = use_hook(|| {
        let follower = Rc::new(Follower {
            read: RefCell::new(None),
            shown: RefCell::new(None),
            subscriptions: RefCell::default(),
        });
        let (follows, redraw) = (Rc::downgrade(&follower), schedule_update());
        follower.subscriptions.replace(subscribe(Rc::new(move || {
            if follows
                .upgrade()
                .is_some_and(|follower| follower.is_stale())
            {
                redraw();
            }
        })));
        follower
    });
    let value = read();
    follower.read.replace(Some(Rc::new(read)));
    follower.shown.replace(Some(value.clone()));
    value
}

struct Follower<T> {
    read: RefCell<Option<Rc<dyn Fn() -> T>>>,
    shown: RefCell<Option<T>>,
    /// Ends with the component.
    subscriptions: RefCell<Vec<Subscription>>,
}

impl<T: PartialEq> Follower<T> {
    fn is_stale(&self) -> bool {
        let read = self.read.borrow().clone();
        read.is_some_and(|read| {
            let now = read();
            self.shown.borrow().as_ref() != Some(&now)
        })
    }
}

/// Something that runs as long as what it was started with stays the same: `useEffect` with its list.
pub struct Effect<D>(RefCell<Option<(D, Option<Subscription>)>>);

impl<D> Default for Effect<D> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<D: PartialEq> Effect<D> {
    /// Ends what runs and starts it again when `with` is another value than the last time. Dropping the effect
    /// ends it too.
    pub fn update(&self, with: D, start: impl FnOnce(&D) -> Option<Subscription>) {
        if self.runs_with(&with) {
            return;
        }
        // It ends before the next one starts, and neither runs while this is borrowed.
        let before = self.0.take();
        drop(before);
        let running = start(&with);
        self.0.replace(Some((with, running)));
    }

    /// Ends what runs. The next [`Self::update`] starts it again.
    pub fn end(&self) {
        let running = self.0.take();
        drop(running);
    }

    fn runs_with(&self, with: &D) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|(known, _)| known == with)
    }
}

/// Runs `start` after the component was drawn the first time and each time `with` is another value: `useEffect`.
/// What it gives back is dropped before the next start and with the component.
pub fn use_effect_with<D: PartialEq + 'static>(
    with: D,
    start: impl FnOnce(&D) -> Option<Subscription> + 'static,
) {
    let effect = use_hook(|| Rc::new(Effect::default()));
    // Another drawing can come before this one's turn, so what runs now says nothing yet.
    use_effect_each_drawing(move || effect.update(with, start));
}

/// Keeps what `compute` gave until `with` is another value: `useMemo` with its list.
pub fn use_memo_with<D: PartialEq + 'static, T: Clone + 'static>(
    with: D,
    compute: impl FnOnce(&D) -> T,
) -> T {
    let kept = use_hook(|| Rc::new(RefCell::new(None::<(D, T)>)));
    if let Some((known, value)) = &*kept.borrow()
        && *known == with
    {
        return value.clone();
    }
    let value = compute(&with);
    kept.replace(Some((with, value.clone())));
    value
}

/// A single value as a store, for what a hook keeps by itself: `useState`, where more than one place reads it.
pub type Live<T> = Store<Whole<T>>;

/// See [`Live`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Whole<T>(pub T);

impl<T: Clone + Default + PartialEq + 'static> State for Whole<T> {
    type Field = ();

    fn changes_since(&self, before: &Self) -> Vec<()> {
        if self == before { Vec::new() } else { vec![()] }
    }
}

/// Reads all of a [`Live`].
#[must_use]
pub fn use_live<T: Clone + Default + PartialEq + 'static>(live: &Live<T>) -> T {
    use_store(live, |whole| whole.0.clone())
}
