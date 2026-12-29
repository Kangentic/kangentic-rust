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
/// React runs the effects of a drawing before it draws again. Here two drawings can come before the first effect. Then
/// each effect starts and ends for one drawing after the other, and a component that is gone by then never starts its
/// effects.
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

/// [`use_effect_on`], after each other effect of this component and of those inside it that are drawn with it, a
/// `use_effect` too. Of two effects like this, one inside the other, the outer one still runs first.
pub fn use_effect_after_children<Of: Clone + PartialEq + 'static, Ends: 'static>(
    of: Of,
    effect: impl FnOnce(&Of) -> Ends + 'static,
) {
    use_effect_in_turn(of, effect, true);
}

/// Says whether this component is gone, for an effect that ends: it can end for good, or only to run again. It takes a
/// component with an effect.
pub fn use_is_gone() -> Rc<Cell<bool>> {
    use_own_effects().is_gone
}

/// Ends one effect, if it runs.
type End = Rc<dyn Fn()>;

/// An effect that is about to run, for the first time or again.
struct Waiting {
    round: u64,
    is_after_children: bool,
    scope: ScopeId,
    of: OwnEffects,
    end: End,
    run: Box<dyn FnOnce()>,
}

/// An effect has its turn in no component. What a screen does when it starts or ends needs one, such as for a task.
impl Waiting {
    fn end(&self) {
        Runtime::current().in_scope(self.scope, || (self.end)());
    }

    fn start(self) {
        if !self.of.is_gone.get() {
            Runtime::current().in_scope(self.scope, self.run);
        }
    }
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
        let due: Vec<_> = self.waiting.borrow_mut().extract_if(.., is_due).collect();
        let (late, now): (Vec<_>, Vec<_>) = due
            .into_iter()
            .partition(|waiting| waiting.is_after_children);
        now.iter().chain(&late).for_each(Waiting::end);
        now.into_iter().for_each(Waiting::start);
        if !late.is_empty() {
            // A task has its turn after all effects that wait, those of `use_effect` too.
            Runtime::current().in_scope(ScopeId::ROOT, || {
                spawn(async move { late.into_iter().for_each(Waiting::start) });
            });
        }
    }

    /// Lets go of what a component that is gone still waited for.
    fn forget(&self, own: &OwnEffects) {
        let is_its = |waiting: &mut Waiting| Rc::ptr_eq(&waiting.of.is_gone, &own.is_gone);
        let gone: Vec<_> = self.waiting.borrow_mut().extract_if(.., is_its).collect();
        // With nothing borrowed, because what it holds may end something.
        drop(gone);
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
struct EndsWithComponent {
    own: OwnEffects,
    page: Page,
}

impl Drop for EndsWithComponent {
    fn drop(&mut self) {
        if self.own.is_gone.replace(true) {
            return;
        }
        for end in self.own.ends.take() {
            end();
        }
        self.page.forget(&self.own);
    }
}

fn use_own_effects() -> OwnEffects {
    use_hook(|| has_context().unwrap_or_else(|| provide_context(OwnEffects::default())))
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
    let own = use_own_effects();
    let (end, _) = use_hook(|| {
        let ends = Rc::clone(&ends);
        let end: End = Rc::new(move || drop(ends.take()));
        own.ends.borrow_mut().push(Rc::clone(&end));
        let ends_with_component = EndsWithComponent {
            own: own.clone(),
            page: page.clone(),
        };
        (end, Rc::new(ends_with_component))
    });
    if last.borrow().as_ref() == Some(&of) {
        return;
    }
    last.replace(Some(of.clone()));
    let end_before = Rc::clone(&end);
    let run = move || {
        // Drawn twice before this ran: the run before this one has started again since.
        end_before();
        ends.set(Some(effect(&of)));
    };
    let round = page.round.get();
    page.waiting.borrow_mut().push(Waiting {
        round,
        is_after_children,
        scope: current_scope_id(),
        of: own,
        end,
        run: Box::new(run),
    });
    // Whichever component has its turn first runs them all. One that is gone by then has none.
    queue_effect(move || page.run(round));
}
