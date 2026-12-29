//! React's effects: work that begins when a component is drawn, and what ends it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{Runtime, current_scope_id, has_context, provide_root_context, queue_effect};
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
/// dropped before the next run and when the component goes away. When more than one effect runs again after a
/// drawing, in one component or in several, all of them end before the first one starts.
///
/// It is React's `useEffect` with a list of dependencies. What it reads does not make it run again, which
/// `use_effect` of dioxus does.
///
/// The effects of a component run before those of the components inside it, and in React after them. Where that
/// matters, take [`use_effect_after_children`]. When a component goes away, the ones inside it end first, and in
/// React last.
pub fn use_effect_on<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
) {
    use_effect_in_turn(of, effect, false);
}

/// [`use_effect_on`], after each `use_effect_on` of the components inside this one that are drawn with it. Of two
/// effects like this, one inside the other, the outer one still runs first.
pub fn use_effect_after_children<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
) {
    use_effect_in_turn(of, effect, true);
}

/// Ends one effect, if it runs.
type End = Rc<dyn Fn()>;

/// An effect that is about to run, for the first time or again.
struct Waiting {
    round: u64,
    is_after_children: bool,
    of: OwnEffects,
    end: End,
    run: Box<dyn FnOnce()>,
}

/// The effects of the whole page that wait for their drawing to be done. React runs all of one drawing before it
/// draws again, and Dioxus draws as soon as one of its effects has changed something.
#[derive(Clone, Default)]
struct Page {
    waiting: Rc<RefCell<Vec<Waiting>>>,
    /// Which drawing this is. The next one begins when the effects of this one run.
    round: Rc<Cell<u64>>,
}

impl Page {
    /// Runs all that were drawn up to this round, and nothing that one of them draws meanwhile. Nothing is borrowed
    /// then.
    fn run(&self, round: u64) {
        self.round.set(self.round.get().max(round + 1));
        let is_due = |waiting: &mut Waiting| waiting.round <= round;
        let mut due: Vec<_> = self.waiting.borrow_mut().extract_if(.., is_due).collect();
        due.sort_by_key(|waiting| waiting.is_after_children);
        for waiting in &due {
            (waiting.end)();
        }
        for waiting in due {
            if !waiting.of.is_gone.get() {
                (waiting.run)();
            }
        }
    }
}

/// The effects of one component, in the order in which it names them.
#[derive(Clone, Default)]
struct OwnEffects {
    ends: Rc<RefCell<Vec<End>>>,
    is_gone: Rc<Cell<bool>>,
}

/// Dioxus drops the hooks of a component from the last to the first, and React ends its effects from the first to
/// the last. So whichever goes first ends all.
struct EndsWithComponent(OwnEffects);

impl Drop for EndsWithComponent {
    fn drop(&mut self) {
        self.0.is_gone.set(true);
        for end in self.0.ends.take() {
            end();
        }
    }
}

fn use_effect_in_turn<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
    is_after_children: bool,
) {
    let last = use_hook(|| Rc::new(RefCell::new(None::<Of>)));
    let ends = use_hook(|| Rc::new(Cell::new(None::<Ends>)));
    let page = use_hook(|| {
        let known = try_consume_context::<Page>();
        known.unwrap_or_else(|| provide_root_context(Page::default()))
    });
    let own = use_hook(|| has_context().unwrap_or_else(|| provide_context(OwnEffects::default())));
    let (end, _) = use_hook(|| {
        let ends = Rc::clone(&ends);
        let end: End = Rc::new(move || drop(ends.take()));
        own.ends.borrow_mut().push(Rc::clone(&end));
        (end, Rc::new(EndsWithComponent(own.clone())))
    });
    if last.borrow().as_ref() == Some(&of) {
        return;
    }
    last.replace(Some(of.clone()));
    let scope = current_scope_id();
    let end_before = Rc::clone(&end);
    let run = move || {
        // Drawn twice before this ran: the run before this one has started again since.
        end_before();
        // An effect runs in no component of its own, and needs one to start a task.
        let started = Runtime::current().in_scope(scope, || effect(&of));
        ends.set(Some(started));
    };
    let round = page.round.get();
    page.waiting.borrow_mut().push(Waiting {
        round,
        is_after_children,
        of: own,
        end,
        run: Box::new(run),
    });
    // Whichever component has its turn first runs them all. One that is gone by then has none.
    queue_effect(move || page.run(round));
}
