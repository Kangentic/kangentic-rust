//! Draws a component that calls one hook, with no page.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;

/// Draws what is to be drawn, and runs what waits for that.
pub fn settle(dom: &mut VirtualDom) {
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut NoOpMutations);
    }
}

#[derive(Clone)]
struct OneHook {
    hook: Rc<dyn Fn()>,
    draws: Rc<Cell<u32>>,
}

#[expect(non_snake_case, reason = "a component")]
fn WithOneHook() -> Element {
    let OneHook { hook, draws } = use_context();
    hook();
    draws.set(draws.get() + 1);
    rsx! {}
}

/// Draws a component that calls `hook`, draws it again, and takes it away. `provide` gives the contexts.
///
/// `dioxus` catches a panic of a component and goes on, so this counts the drawings that came to their end.
pub fn draw_twice(provide: impl FnOnce(VirtualDom) -> VirtualDom, hook: impl Fn() + 'static) {
    let draws = Rc::new(Cell::new(0));
    let one_hook = OneHook {
        hook: Rc::new(hook),
        draws: Rc::clone(&draws),
    };
    let mut dom = provide(VirtualDom::new(WithOneHook).with_root_context(one_hook));
    dom.rebuild_in_place();
    assert_eq!(draws.get(), 1, "the first drawing did not come to its end");
    settle(&mut dom);
    let before = draws.get();
    dom.mark_dirty(ScopeId::APP);
    settle(&mut dom);
    assert!(
        draws.get() > before,
        "the second drawing did not come to its end"
    );
}
