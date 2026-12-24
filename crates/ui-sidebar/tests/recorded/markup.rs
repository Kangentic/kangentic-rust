//! What each walk starts from, as the original draws it first.

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_kit::drag::provide_drag_help;
use serde_json::Value;

use crate::drawn::drawn;
use crate::load;
use crate::shared::draws::{Draw, Help, fill};
use crate::shared::{self, FakeApp};

struct Around {
    app: FakeApp,
}

impl Outside for Around {
    shared::board_manager_outside!();
}

#[derive(Clone)]
struct Given {
    name: String,
    props: Rc<Value>,
    app: FakeApp,
}

impl PartialEq for Given {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn Shows(given: Given) -> Element {
    use_outside_provider(|| {
        Rc::new(Around {
            app: given.app.clone(),
        })
    });
    given.app.provide();
    let help = use_hook(|| Rc::new(Help::follow()));
    provide_drag_help(help);
    let tell = use_callback(|_| {});
    rsx! {
        Draw { name: given.name, props: given.props, tell }
    }
}

/// The original adds the two texts of a drag area only after its first drawing. The walks compare them.
fn without_drag_texts(pieces: Vec<String>) -> Vec<String> {
    let mut kept = Vec::new();
    let mut is_drag_text = false;
    for piece in pieces {
        is_drag_text |= piece.contains(" | id=Dnd");
        if !is_drag_text {
            // The number is a count of the drag areas so far.
            kept.push(match piece.split_once("DndDescribedBy-") {
                Some((before, after)) => {
                    let after = after.trim_start_matches(|character: char| character.is_ascii_digit());
                    format!("{before}DndDescribedBy-N{after}")
                }
                None => piece,
            });
        } else if piece == "</div" {
            is_drag_text = false;
        }
    }
    kept
}

#[test]
fn every_walk_starts_as_in_the_original() {
    let mut different = 0;
    let cases = load("markup");
    for case in &cases {
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let (name, props, state) = (case.argument(0), case.argument(1), case.argument::<Value>(2));
            // Nothing is asked before the first click.
            let app = FakeApp::new(Box::new(drop));
            fill(&app, &state);
            let props: Rc<Value> = Rc::new(props);
            let given = Given { name, props, app };
            let mut page = VirtualDom::new_with_props(Shows, ShowsProps { given });
            page.rebuild_in_place();
            // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
            page.mark_all_dirty();
            page.render_immediate(&mut NoOpMutations);
            case.assert_returns(&without_drag_texts(drawn(&dioxus_ssr::render(&page))));
        }));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "of {} walks", cases.len());
}
