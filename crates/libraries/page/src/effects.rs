//! React's effects: work that begins when a component is drawn, and what ends it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{Runtime, current_scope_id, has_context, queue_effect};
use dioxus::prelude::*;

/// Ends the subscription when it is dropped.
pub struct Subscription(Option<Box<dyn FnOnce()>>);

impl Subscription {
    /// `end` runs once, when this is dropped.
    #[must_use = "dropping it ends the subscription"]
    pub fn new(end: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(end)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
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
