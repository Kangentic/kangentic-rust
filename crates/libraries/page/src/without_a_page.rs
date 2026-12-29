//! What a component gets where there is no page: nothing, and no panic. And what the effects do in cases that a
//! browser does not show by itself. The rest is compared with React in `tests/page/page.spec.ts`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use futures_util::FutureExt;

use crate::effects::{
    Subscription, use_effect_after_children, use_effect_each_drawing, use_effect_on, use_is_gone,
};
use crate::page::{self, ElementRef, Frame, SizeWatch, Timeout};

#[test]
fn there_is_nothing_to_ask() {
    assert!(page::window().is_none());
    assert!(page::document().is_none());
    assert!(page::focused().is_none());
    assert_eq!(page::now().to_bits(), 0.0_f64.to_bits());
    assert_eq!(page::window_size(), (0.0, 0.0));
    page::set_body_user_select("none");
    assert!(!page::is_body_unselectable());
}

#[test]
fn nothing_is_called_back() {
    let calls = Rc::new(Cell::new(0));
    let call = || {
        let calls = Rc::clone(&calls);
        move || calls.set(calls.get() + 1)
    };
    assert!(Timeout::new(0, call()).is_none());
    assert!(Frame::new(call()).is_none());
    assert!(SizeWatch::new(call()).is_none());
    page::next_frame(call());
    page::after_this(call());
    page::reload();
    assert_eq!(calls.get(), 0);
}

#[test]
fn an_element_that_was_never_drawn() {
    let element = ElementRef::default();
    assert!(element.get().is_none());
    element.set(None);
    assert!(!element.contains(None));
    assert!(element == element.clone());
    assert!(element != ElementRef::default());
}

/// A call from outside runs in the component that handed it over, and no more once the app is gone.
#[test]
fn a_call_finds_its_component() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&calls);
    page::here(move |name| heard.borrow_mut().push(name))("with no app");

    let heard = Rc::clone(&calls);
    let dom = VirtualDom::new(VNode::empty);
    let mut call = dom.in_runtime(|| {
        page::here(move |name| {
            assert_eq!(dioxus::core::current_scope_id(), ScopeId::ROOT);
            heard.borrow_mut().push(name);
        })
    });
    call("between two drawings");
    drop(dom);
    call("after the app");
    assert_eq!(*calls.borrow(), ["with no app", "between two drawings"]);
}

type Told = Rc<RefCell<Vec<String>>>;

#[derive(Clone)]
struct Story {
    told: Told,
    after_children: bool,
}

#[component]
fn Counted(count: i32) -> Element {
    let Story {
        told,
        after_children,
    } = use_context();
    let effect = move |of: &i32| {
        told.borrow_mut().push(format!("starts {of}"));
        let of = *of;
        Subscription::new(move || told.borrow_mut().push(format!("ends {of}")))
    };
    if after_children {
        use_effect_after_children(count, effect);
    } else {
        use_effect_on(count, effect);
    }
    VNode::empty()
}

/// Two drawings with no pause between them. The first drawing's effect starts all the same and ends before the next.
#[test]
fn drawn_twice_before_an_effect_had_its_turn() {
    for after_children in [false, true] {
        let told = Told::default();
        let mut dom = VirtualDom::new(|| {
            let count = use_context_provider(|| Signal::new(1));
            rsx! {
                Counted { count: count() }
            }
        })
        .with_root_context(Story {
            told: Rc::clone(&told),
            after_children,
        });
        dom.rebuild_in_place();
        for count in [2, 3, 3] {
            dom.in_scope(ScopeId::APP, || {
                let mut shown: Signal<i32> = consume_context();
                shown.set(count);
            });
            dom.render_immediate(&mut NoOpMutations);
        }
        while dom.wait_for_work().now_or_never().is_some() {
            dom.render_immediate(&mut NoOpMutations);
        }
        assert_eq!(
            *told.borrow(),
            ["starts 1", "ends 1", "starts 2", "ends 2", "starts 3"]
        );
        drop(dom);
        assert_eq!(told.borrow().last().map(String::as_str), Some("ends 3"));
    }
}

/// It asks for an effect and is taken away before that has its turn.
#[test]
fn a_component_that_is_gone_before_its_effect_runs() {
    let told = Told::default();
    let mut dom = VirtualDom::new(|| {
        let count = use_context_provider(|| Signal::new(0));
        rsx! {
            Counted { count: 10 + count() }
            if count() == 1 {
                Counted { count: 1 }
            }
        }
    })
    .with_root_context(Story {
        told: Rc::clone(&told),
        after_children: false,
    });
    dom.rebuild_in_place();
    for count in [1, 2] {
        dom.in_scope(ScopeId::APP, || {
            let mut shown: Signal<i32> = consume_context();
            shown.set(count);
        });
        dom.render_immediate(&mut NoOpMutations);
    }
    while dom.wait_for_work().now_or_never().is_some() {
        dom.render_immediate(&mut NoOpMutations);
    }
    let told = told.borrow();
    assert!(!told.contains(&"starts 1".to_owned()), "{told:?}");
    assert_eq!(told.last().map(String::as_str), Some("starts 12"));
}

#[derive(Clone, PartialEq, Props)]
struct PartProps {
    count: i32,
}

type Part = fn(PartProps) -> Element;

/// What `part` tells for 0 and then for each number, once its effects had their turn. Below zero it is gone.
fn told_by(part: Part, counts: &[i32]) -> Vec<Vec<String>> {
    let told = Told::default();
    let app = |part: Part| {
        let count = use_context_provider(|| Signal::new(0));
        #[expect(non_snake_case, reason = "rsx! takes only such a name for a component")]
        let Drawn = part;
        rsx! {
            if count() >= 0 {
                Drawn { count: count() }
            }
        }
    };
    let mut dom = VirtualDom::new_with_props(app, part).with_root_context(Rc::clone(&told));
    let settle = |dom: &mut VirtualDom| {
        while dom.wait_for_work().now_or_never().is_some() {
            dom.render_immediate(&mut NoOpMutations);
        }
        told.take()
    };
    dom.rebuild_in_place();
    let mut answers = vec![settle(&mut dom)];
    for count in counts {
        dom.in_scope(ScopeId::APP, || {
            let mut shown: Signal<i32> = consume_context();
            shown.set(*count);
        });
        answers.push(settle(&mut dom));
    }
    answers
}

/// What an effect ends with may start a task, which takes a component, before the next run and at the end.
#[test]
fn an_effect_ends_in_its_component() {
    fn part(PartProps { count }: PartProps) -> Element {
        let told: Told = use_context();
        let own = dioxus::core::current_scope_id();
        use_effect_on(count, move |&count| {
            Subscription::new(move || {
                let is_own = dioxus::core::current_scope_id() == own;
                told.borrow_mut().push(format!("ends {count} {is_own}"));
            })
        });
        VNode::empty()
    }
    assert_eq!(
        told_by(part, &[1, -1]),
        [vec![], vec!["ends 0 true"], vec!["ends 1 true"]]
    );
}

/// The effects of Dioxus count too, such as one that places a menu before another fits it in.
#[test]
fn after_children_is_after_every_other_effect() {
    #[component]
    fn Child(count: i32) -> Element {
        let told: Told = use_context();
        use_effect(use_reactive!(|count| {
            told.borrow_mut().push(format!("child {count}"));
        }));
        VNode::empty()
    }
    fn part(PartProps { count }: PartProps) -> Element {
        let told: Told = use_context();
        let (first, last) = (Rc::clone(&told), Rc::clone(&told));
        use_effect_on(count, move |count| {
            first.borrow_mut().push(format!("first {count}"));
        });
        use_effect_after_children(count, move |count| {
            last.borrow_mut().push(format!("last {count}"));
        });
        use_effect(use_reactive!(|count| {
            told.borrow_mut().push(format!("own {count}"));
        }));
        rsx! {
            Child { count }
        }
    }
    for (count, told) in told_by(part, &[1]).iter().enumerate() {
        assert_eq!(told.len(), 4, "{told:?}");
        assert_eq!(told.last(), Some(&format!("last {count}")), "{told:?}");
    }
}

/// A terminal depends on it: it takes its settings, is built, and only then asks for the frame that gives it the
/// keyboard.
#[test]
fn a_components_effects_keep_the_order_in_which_it_names_them() {
    fn part(PartProps { count }: PartProps) -> Element {
        let told: Told = use_context();
        let (first, second) = (Rc::clone(&told), Rc::clone(&told));
        use_effect_on(count, move |count| {
            first.borrow_mut().push(format!("on {count}"))
        });
        use_effect_each_drawing(move || second.borrow_mut().push(format!("each {count}")));
        use_effect_on(count, move |count| {
            told.borrow_mut().push(format!("after {count}"))
        });
        VNode::empty()
    }
    assert_eq!(
        told_by(part, &[1]),
        [["on 0", "each 0", "after 0"], ["on 1", "each 1", "after 1"]]
    );
}

/// Also when the component has another effect after it.
#[test]
fn an_effect_that_ends_knows_whether_its_component_is_gone() {
    fn part(PartProps { count }: PartProps) -> Element {
        let told: Told = use_context();
        let is_gone = use_is_gone();
        use_effect_on(count, move |_| {
            Subscription::new(move || told.borrow_mut().push(format!("gone {}", is_gone.get())))
        });
        use_effect_on((), |()| ());
        VNode::empty()
    }
    assert_eq!(
        told_by(part, &[1, -1]),
        [vec![], vec!["gone false"], vec!["gone true"]]
    );
}

/// Nothing keeps what an effect holds when its component is gone before the effect had its turn.
#[test]
fn an_effect_that_never_ran_is_let_go() {
    #[component]
    fn Holding() -> Element {
        let held: Told = use_context();
        use_effect_on((), move |()| held.borrow_mut().push("ran".to_owned()));
        VNode::empty()
    }
    let held = Told::default();
    let mut dom = VirtualDom::new(|| {
        let is_shown = use_context_provider(|| Signal::new(true));
        rsx! {
            if is_shown() {
                Holding {}
            }
        }
    })
    .with_root_context(Rc::clone(&held));
    let without = Rc::strong_count(&held);
    dom.rebuild_in_place();
    assert!(Rc::strong_count(&held) > without);
    dom.in_scope(ScopeId::APP, || {
        let mut is_shown: Signal<bool> = consume_context();
        is_shown.set(false);
    });
    dom.render_immediate(&mut NoOpMutations);
    assert_eq!(Rc::strong_count(&held), without);
    assert!(held.borrow().is_empty());
}
