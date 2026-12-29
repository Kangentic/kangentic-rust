//! What a page keeps for the inspection server from before its app starts, against what the originals kept.

use std::cell::Cell;

use dioxus::prelude::*;
use kangentic_devtools_screens::preload::component_walker::{Clock, ComponentWalker, TreeNode};
use kangentic_devtools_screens::preload::mutation_observer::{
    MutationEntry, MutationRing, WATCHED, describe_element, describe_other_node,
};
use kangentic_port_fixtures::{Case, load};
use serde::Deserialize;
use serde_json::json;
use tracing::subscriber::DefaultGuard;
use tracing_subscriber::layer::SubscriberExt as _;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Changed {
    #[serde(default)]
    id: String,
    test_id: Option<String>,
    tag: Option<String>,
    #[serde(default)]
    text: bool,
    r#type: String,
    #[serde(default)]
    added: u32,
    #[serde(default)]
    removed: u32,
    attribute: Option<String>,
}

#[derive(Deserialize)]
struct Step {
    at: f64,
    #[serde(default)]
    records: Vec<Changed>,
    times: Option<usize>,
    #[serde(default)]
    ask: Vec<f64>,
}

#[test]
fn the_changes_of_a_page_are_kept_as_the_original_keeps_them() {
    for case in cases("page-mutations") {
        let steps: Vec<Step> = case.argument(0);
        let mut ring = MutationRing::default();
        let mut said = vec![json!(WATCHED)];
        for step in steps {
            for _ in 0..step.times.unwrap_or(1) {
                for changed in &step.records {
                    let tag = changed.tag.as_deref().unwrap_or("DIV");
                    ring.push(MutationEntry {
                        ts: step.at,
                        target: if changed.text {
                            describe_other_node("#text")
                        } else {
                            describe_element(&changed.id, changed.test_id.as_deref(), tag)
                        },
                        kind: changed.r#type.clone(),
                        added_nodes: changed.added,
                        removed_nodes: changed.removed,
                        attribute_name: changed.attribute.clone(),
                    });
                }
            }
            for window in step.ask {
                said.push(json!(ring.since(window, step.at)));
            }
        }
        case.assert_returns(&said);
    }
}

#[test]
fn a_window_that_is_no_number_has_no_changes() {
    let mut ring = MutationRing::default();
    ring.push(MutationEntry {
        ts: 5.0,
        target: "div".to_owned(),
        kind: "childList".to_owned(),
        added_nodes: 1,
        removed_nodes: 0,
        attribute_name: None,
    });
    assert!(ring.since(f64::NAN, 5.0).is_empty());
}

thread_local! {
    static ELAPSED: Cell<f64> = const { Cell::new(0.0) };
}

const NOW: f64 = 1_767_323_045_678.0;

/// A walker that listens on this thread until the guard goes.
fn listening() -> (ComponentWalker, DefaultGuard) {
    let walker = ComponentWalker::new(Clock {
        elapsed: || ELAPSED.get(),
        now: || NOW,
    });
    let subscriber = tracing_subscriber::registry().with(walker.layer());
    kangentic_port_fixtures::keep_every_line();
    let guard = tracing::subscriber::set_default(subscriber);
    (walker, guard)
}

#[test]
fn the_last_drawings_come_back_as_in_the_original() {
    for case in cases("recent-renders") {
        let (count, limits): (u32, Vec<i64>) = (case.argument(0), case.argument(1));
        let (walker, _listening) = listening();
        for index in 0..count {
            // The span of Dioxus.
            let name = format!("Part{index}");
            tracing::trace_span!(target: "dioxus_core::scope_arena", "render", scope = %name)
                .in_scope(|| ELAPSED.set(ELAPSED.get() + f64::from(index) + 0.5));
            tracing::trace_span!("render", scope = "of another crate").in_scope(|| {});
        }
        let renders: Vec<_> = limits
            .iter()
            .map(|limit| walker.recent_renders(*limit))
            .collect();
        case.assert_returns(&renders);
    }
}

static HAS_BOARD: GlobalSignal<bool> = Signal::global(|| true);

#[component]
fn Card() -> Element {
    rsx! { div {} }
}

#[component]
fn Lane(cards: usize) -> Element {
    rsx! {
        div {
            for card in 0..cards {
                Card { key: "{card}" }
            }
        }
    }
}

#[component]
fn Board() -> Element {
    rsx! {
        div {
            Lane { cards: 2 }
            Lane { cards: 0 }
        }
    }
}

#[component]
fn Header() -> Element {
    rsx! { div {} }
}

#[component]
fn Button() -> Element {
    rsx! { div {} }
}

#[component]
fn Footer() -> Element {
    rsx! {
        div { Button {} }
    }
}

#[component]
fn Generic<T: Clone + PartialEq + 'static>(value: T) -> Element {
    rsx! { div {} }
}

fn app() -> Element {
    rsx! {
        div {
            Header {}
            if HAS_BOARD() {
                Board {}
            }
            Footer {}
        }
    }
}

fn children(tree: &TreeNode) -> Vec<&str> {
    tree.children
        .iter()
        .map(|child| child.name.as_str())
        .collect()
}

#[test]
fn the_components_stand_in_the_tree_of_the_original() {
    let (walker, _listening) = listening();
    assert_eq!(walker.tree(20), None);
    let mut page = VirtualDom::new(app);
    page.rebuild_in_place();
    for case in cases("component-tree") {
        let tree = walker.tree(case.argument(1)).unwrap();
        // Dioxus's own name for the app.
        assert_eq!(tree.name, "root");
        case.assert_returns(&TreeNode {
            name: "app".to_owned(),
            ..tree
        });
    }
}

#[test]
fn a_component_that_goes_leaves_the_tree_with_all_below_it() {
    let (walker, _listening) = listening();
    let mut page = VirtualDom::new(app);
    page.rebuild_in_place();
    let drawn = walker.recent_renders(0).len();

    page.in_runtime(|| *HAS_BOARD.write() = false);
    page.render_immediate(&mut dioxus::core::NoOpMutations);
    assert_eq!(children(&walker.tree(20).unwrap()), ["Header", "Footer"]);
    // The app drew itself again, and nothing below it did.
    let again = walker.recent_renders(0).split_off(drawn);
    let again: Vec<_> = again
        .iter()
        .map(|drawn| drawn.fiber_name.as_str())
        .collect();
    assert_eq!(again, ["root"]);

    // What comes back stands before its neighbors, because it is the newest.
    page.in_runtime(|| *HAS_BOARD.write() = true);
    page.render_immediate(&mut dioxus::core::NoOpMutations);
    let app = walker.tree(20).unwrap();
    assert_eq!(children(&app), ["Board", "Header", "Footer"]);
    assert_eq!(children(&app.children[0]), ["Lane", "Lane"]);

    drop(page);
    assert_eq!(walker.tree(20), None);
}

#[test]
fn a_component_drawn_through_a_pointer_has_no_name() {
    fn page() -> Element {
        #[expect(non_snake_case, reason = "a component")]
        let Show: fn() -> Element = Header;
        rsx! { Show {} }
    }
    let (walker, _listening) = listening();
    VirtualDom::new(page).rebuild_in_place();
    let last = walker.recent_renders(1);
    assert_eq!(last[0].fiber_name, "?");
}

#[test]
fn a_generic_component_keeps_its_types() {
    let (walker, _listening) = listening();
    let mut page = VirtualDom::new(|| rsx! { Generic { value: 1_u8 } });
    page.rebuild_in_place();
    let last = walker.recent_renders(1);
    assert_eq!(last[0].fiber_name, "Generic<u8>");
}
