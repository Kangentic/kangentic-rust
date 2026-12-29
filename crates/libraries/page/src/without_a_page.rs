//! What a component gets where there is no page: nothing, and no panic. And what the effects do in cases that a
//! browser does not show by itself. The rest is compared with React in `tests/page/page.spec.ts`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use futures_util::FutureExt;

use crate::effects::{Subscription, use_effect_after_children, use_effect_on};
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
