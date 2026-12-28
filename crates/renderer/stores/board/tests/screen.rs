//! What stands between the stores and the screens, in a page with no browser.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_stores_board::screen::{
    Life, SESSIONS, Screens, show_store, use_effect_after_children, use_effect_on, use_shown,
};
use kangentic_ui_stores_board::{SessionState, Store, Subscription};

thread_local! {
    static DRAWN: Cell<u32> = const { Cell::new(0) };
    static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static NAME: RefCell<String> = const { RefCell::new(String::new()) };
}

fn heard() -> Vec<String> {
    HEARD.take()
}

fn hear(text: String) {
    HEARD.with_borrow_mut(|heard| heard.push(text));
}

/// Draws until nothing is left to do.
fn settle(dom: &mut VirtualDom) {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    while std::pin::pin!(dom.wait_for_work())
        .poll(&mut context)
        .is_ready()
    {
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
}

#[component]
fn Count() -> Element {
    DRAWN.set(DRAWN.get() + 1);
    let count = use_shown(&SESSIONS, 0_usize, |state, more| {
        state.mounted_shell_panes.len() + more
    });
    rsx! { "{count}" }
}

#[test]
fn a_screen_is_drawn_again_only_when_its_part_changed() {
    let mut dom = VirtualDom::new(Count);
    let store = Store::<SessionState>::default();
    let shows = dom.in_scope(ScopeId::ROOT, || show_store(&store, &SESSIONS));
    dom.rebuild_in_place();
    assert_eq!((dioxus_ssr::render(&dom), DRAWN.get()), ("0".to_owned(), 1));

    // Another field: nothing is drawn.
    store.set(|state| state.command_bar_visible = true);
    settle(&mut dom);
    assert_eq!(DRAWN.get(), 1);

    // From outside the page's runtime, as a timer or a message does it.
    store.set(|state| state.register_shell_pane_mount("shell"));
    settle(&mut dom);
    assert_eq!((dioxus_ssr::render(&dom), DRAWN.get()), ("1".to_owned(), 2));

    drop(shows);
    store.set(|state| state.release_shell_pane_mount("shell"));
    settle(&mut dom);
    assert_eq!(dioxus_ssr::render(&dom), "1");
}

/// Another store with the same type of state, as the two of the windows are.
static OTHER: GlobalSignal<Rc<SessionState>> = Signal::global(Rc::default);

#[component]
fn Shell(id: String) -> Element {
    let is_there = use_shown(&SESSIONS, id.clone(), |state, id| {
        state.mounted_shell_panes.contains_key(id)
    });
    hear(format!("{id} {is_there}"));
    rsx! {}
}

#[component]
fn Shells() -> Element {
    let has_second = use_shown(&OTHER, (), |state, ()| state.command_bar_visible);
    rsx! {
        Shell { id: "one" }
        if has_second {
            Shell { id: "two" }
        }
    }
}

#[test]
fn only_the_readers_of_a_part_are_drawn_and_one_that_went_hears_nothing() {
    let mut dom = VirtualDom::new(Shells);
    let (store, other) = (
        Store::<SessionState>::default(),
        Store::<SessionState>::default(),
    );
    let _shows = dom.in_scope(ScopeId::ROOT, || {
        (show_store(&store, &SESSIONS), show_store(&other, &OTHER))
    });
    dom.rebuild_in_place();
    assert_eq!(heard(), ["one false"]);

    other.set(|state| state.command_bar_visible = true);
    settle(&mut dom);
    assert_eq!(heard(), ["two false"]);

    store.set(|state| state.register_shell_pane_mount("two"));
    settle(&mut dom);
    assert_eq!(heard(), ["two true"]);

    // Two changes before the page has its turn are one drawing.
    store.set(|state| state.register_shell_pane_mount("one"));
    store.set(|state| state.release_shell_pane_mount("two"));
    settle(&mut dom);
    assert_eq!(heard(), ["one true", "two false"]);

    // In one turn the reader goes, and what it read changes.
    other.set(|state| state.command_bar_visible = false);
    store.set(|state| state.register_shell_pane_mount("two"));
    settle(&mut dom);
    let _ = heard();
    store.set(|state| state.release_shell_pane_mount("two"));
    settle(&mut dom);
    assert_eq!(heard(), [""; 0]);
}

#[component]
fn Chosen() -> Element {
    let is_second = use_shown(&OTHER, (), |state, ()| state.command_bar_visible);
    let id = if is_second { "two" } else { "one" };
    rsx! { Shell { id } }
}

#[test]
fn a_reader_that_asks_for_another_part_hears_of_that_one_only() {
    let mut dom = VirtualDom::new(Chosen);
    let (store, other) = (
        Store::<SessionState>::default(),
        Store::<SessionState>::default(),
    );
    let _shows = dom.in_scope(ScopeId::ROOT, || {
        (show_store(&store, &SESSIONS), show_store(&other, &OTHER))
    });
    dom.rebuild_in_place();
    other.set(|state| state.command_bar_visible = true);
    settle(&mut dom);
    assert_eq!(heard(), ["one false", "two false"]);

    store.set(|state| state.register_shell_pane_mount("one"));
    settle(&mut dom);
    assert_eq!(heard(), [""; 0]);
    store.set(|state| state.register_shell_pane_mount("two"));
    settle(&mut dom);
    assert_eq!(heard(), ["two true"]);
}

#[component]
fn Effect() -> Element {
    let name = NAME.with_borrow(Clone::clone);
    if name.is_empty() {
        return rsx! {};
    }
    rsx! { Inner { name } }
}

#[component]
fn Inner(name: String) -> Element {
    use_effect_on(name, |name| {
        hear(format!("start {name}"));
        let life = Life::default();
        let name = name.clone();
        life.keep(Subscription::new(move || hear(format!("end {name}"))));
        life.end_on_drop()
    });
    rsx! {}
}

#[test]
fn an_effect_runs_again_only_for_another_value() {
    let mut dom = VirtualDom::new(Effect);
    dom.rebuild_in_place();
    let mut show = |name: &str| {
        NAME.set(name.to_owned());
        dom.mark_dirty(ScopeId::APP);
        settle(&mut dom);
        heard()
    };
    assert_eq!(show("a"), ["start a"]);
    assert_eq!(show("a"), [""; 0]);
    assert_eq!(show("b"), ["end a", "start b"]);
    assert_eq!(show(""), ["end b"]);
}

#[test]
fn an_effect_ends_before_it_starts_again_when_two_drawings_come_before_it() {
    let mut dom = VirtualDom::new(Effect);
    NAME.set("a".to_owned());
    dom.rebuild_in_place();
    settle(&mut dom);
    for name in ["b", "c"] {
        NAME.set(name.to_owned());
        dom.mark_dirty(ScopeId::APP);
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    settle(&mut dom);
    assert_eq!(heard(), ["start a", "end a", "start b", "end b", "start c"]);
}

/// Work with a wait in it, which says when it is over.
async fn waits(name: &'static str) {
    let mut has_waited = false;
    std::future::poll_fn(|context| {
        if has_waited {
            return std::task::Poll::Ready(());
        }
        has_waited = true;
        context.waker().wake_by_ref();
        std::task::Poll::Pending
    })
    .await;
    hear(name.to_owned());
}

#[test]
fn work_can_start_from_outside_the_screens() {
    let mut dom = VirtualDom::new(Effect);
    dom.rebuild_in_place();
    let screens = dom.in_scope(ScopeId::ROOT, Screens::here);
    // As the timer of a save does it, or a page that closes.
    screens.spawn(waits("saved"));
    settle(&mut dom);
    assert_eq!(heard(), ["saved"]);
}

fn heard_until_dropped(name: &str, part: &str) -> Subscription {
    hear(format!("start {part} {name}"));
    let end = format!("end {part} {name}");
    Subscription::new(move || hear(end))
}

#[component]
fn Outer() -> Element {
    let name = NAME.with_borrow(Clone::clone);
    use_effect_after_children(name.clone(), |name| heard_until_dropped(name, "last"));
    use_effect_on(name.clone(), |name| heard_until_dropped(name, "first"));
    use_effect_on(name.clone(), |name| heard_until_dropped(name, "second"));
    rsx! { Inner { name } }
}

#[test]
fn effects_end_before_any_starts_and_can_wait_for_the_children() {
    let mut dom = VirtualDom::new(Outer);
    NAME.set("a".to_owned());
    dom.rebuild_in_place();
    settle(&mut dom);
    assert_eq!(
        heard(),
        ["start first a", "start second a", "start a", "start last a"]
    );
    NAME.set("b".to_owned());
    dom.mark_dirty(ScopeId::APP);
    settle(&mut dom);
    let ends = ["end last a", "end first a", "end second a"];
    let starts = [
        "start first b",
        "start second b",
        "end a",
        "start b",
        "start last b",
    ];
    assert_eq!(heard(), [&ends[..], &starts[..]].concat());
}

#[test]
fn a_life_that_is_over_keeps_nothing() {
    let life = Life::default();
    let end = life.clone().end_on_drop();
    assert!(!life.is_over());
    drop(end);
    assert!(life.is_over());
    life.keep(Subscription::new(|| hear("ended".to_owned())));
    assert_eq!(heard(), ["ended"]);
}
