//! A search that runs while somebody types.
//!
//! 0.74.0 waits until the typing rests before it asks, because each question took the one thread the whole app had.
//! Here the first key asks at once. While that answer is on its way only the newest text is kept, and it is asked
//! when the answer comes. So fast typing costs one search at a time. A text is never asked later than in 0.74.0: once
//! the typing has rested as long as it had to there, it goes out beside a question that still has no answer.
//!
//! Quick Find shows its result 20 ms after the last key. In 0.74.0 that took 218 ms.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::use_hook;
use futures_util::future::LocalBoxFuture;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::page::{TimerId, Timers};

/// Asks the core.
pub type Ask<K, A> = Box<dyn Fn(&K) -> LocalBoxFuture<'static, A>>;
/// Hears the answer to the newest question, once.
pub type Hear<K, A> = Box<dyn Fn(K, A)>;

/// The searches of one field. A clone is the same field. Dropping the last one ends them, and no answer is heard then.
pub struct SearchAsTyped<K, A>(Rc<Field<K, A>>);

impl<K, A> Clone for SearchAsTyped<K, A> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

struct Field<K, A> {
    ask: Ask<K, A>,
    hear: Hear<K, A>,
    /// How long 0.74.0 waits for the typing to rest.
    rest_ms: f64,
    timers: Rc<dyn Timers>,
    spawn: Rc<dyn Spawn>,
    /// What the field asks for now.
    wanted: RefCell<Option<K>>,
    /// Whether `wanted` still has no answer.
    waits: Cell<bool>,
    /// How many questions have no answer yet.
    running: Cell<usize>,
    rest: Cell<Option<TimerId>>,
}

impl<K, A> Drop for Field<K, A> {
    fn drop(&mut self) {
        self.stop_rest();
    }
}

impl<K, A> Field<K, A> {
    fn stop_rest(&self) {
        if let Some(timer) = self.rest.take() {
            self.timers.clear_timeout(timer);
        }
    }
}

impl<K: Clone + PartialEq + 'static, A: 'static> SearchAsTyped<K, A> {
    #[must_use]
    pub fn new(
        rest_ms: f64,
        timers: Rc<dyn Timers>,
        spawn: Rc<dyn Spawn>,
        ask: Ask<K, A>,
        hear: Hear<K, A>,
    ) -> Self {
        Self(Rc::new(Field {
            ask,
            hear,
            rest_ms,
            timers,
            spawn,
            wanted: RefCell::new(None),
            waits: Cell::new(false),
            running: Cell::new(0),
            rest: Cell::new(None),
        }))
    }

    /// Says what the field asks for now. `None` asks nothing, and forgets what was asked.
    pub fn want(&self, key: Option<K>) {
        let field = &self.0;
        if *field.wanted.borrow() == key {
            return;
        }
        field.stop_rest();
        field.waits.set(key.is_some());
        field.wanted.replace(key);
        if !field.waits.get() {
            return;
        }
        if field.running.get() == 0 {
            self.ask_wanted();
            return;
        }
        let waiting = Rc::downgrade(field);
        let ring = move || {
            if let Some(field) = waiting.upgrade() {
                field.rest.set(None);
                Self(field).ask_wanted();
            }
        };
        let timer = field.timers.set_timeout(field.rest_ms, Box::new(ring));
        field.rest.set(Some(timer));
    }

    fn ask_wanted(&self) {
        let field = &self.0;
        field.stop_rest();
        let Some(key) = field.wanted.borrow().clone() else {
            return;
        };
        field.running.set(field.running.get() + 1);
        let answer = (field.ask)(&key);
        let asked = Rc::downgrade(field);
        field.spawn.spawn(Box::pin(async move {
            let answer = answer.await;
            if let Some(field) = asked.upgrade() {
                Self(field).answered(key, answer);
            }
        }));
    }

    fn answered(&self, key: K, answer: A) {
        let field = &self.0;
        field.running.set(field.running.get() - 1);
        if !field.waits.get() {
            return;
        }
        let is_wanted = field.wanted.borrow().as_ref() == Some(&key);
        if is_wanted {
            field.waits.set(false);
            field.stop_rest();
            (field.hear)(key, answer);
        } else if field.running.get() == 0 {
            self.ask_wanted();
        }
    }
}

/// Runs work where the screens run, to its end.
#[derive(Clone)]
pub struct ScreenWork(pub Screens);

impl Spawn for ScreenWork {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.spawn(work);
    }
}

/// The searches of a component's field, for what `key` is each time it is drawn. `ask` and `hear` are those of the
/// first drawing, so they take only what stays the same.
pub fn use_search_as_typed<K: Clone + PartialEq + 'static, A: 'static>(
    key: Option<K>,
    rest_ms: f64,
    timers: impl FnOnce() -> Rc<dyn Timers>,
    ask: impl Fn(&K) -> LocalBoxFuture<'static, A> + 'static,
    hear: impl Fn(K, A) + 'static,
) {
    let search = use_hook(|| {
        let screens = Screens::here();
        let work = Rc::new(ScreenWork(screens.clone()));
        let ask = move |key: &K| {
            // A timer can ask, and it rings where no screen runs.
            let _screens = screens.enter();
            ask(key)
        };
        SearchAsTyped::new(rest_ms, timers(), work, Box::new(ask), Box::new(hear))
    });
    use_effect_on(key, move |key| search.want(key.clone()));
}
