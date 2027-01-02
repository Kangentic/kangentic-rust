//! What each walk starts from, as the original draws it first.

use std::cell::Cell;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use dioxus_html::{SerializedFocusData, SerializedMouseData, SerializedPointerData};
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::Case;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_kit::drag::provide_drag_help;
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;
use serde_json::{Value, json};

use crate::drawn::drawn;
use crate::load;
use crate::send::send;
use crate::shared::draws::{Draw, Help, fill};
use crate::shared::{self, FakeApp};

pub struct Around {
    pub app: FakeApp,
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
pub fn without_drag_texts(pieces: Vec<String>) -> Vec<String> {
    let mut kept = Vec::new();
    let mut is_drag_text = false;
    for piece in pieces {
        is_drag_text |= piece.contains(" | id=Dnd");
        if !is_drag_text {
            // The number is a count of the drag areas so far.
            kept.push(match piece.split_once("DndDescribedBy-") {
                Some((before, after)) => {
                    let after =
                        after.trim_start_matches(|character: char| character.is_ascii_digit());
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

/// The original's rows of projects get this when their list is drawn anew and they stay where they are, and mostly keep it.
/// The port's have it at once.
fn without_still_rows(pieces: Vec<String>) -> Vec<String> {
    let without = |piece: String| {
        if !piece.contains("data-testid=project-block-") {
            return piece;
        }
        let still = ";transition:transform 0ms linear";
        assert!(piece.contains(still), "a row whose color fades: {piece}");
        piece.replacen(still, "", 1)
    };
    pieces.into_iter().map(without).collect()
}

fn check_starts(fixture: &str) {
    let mut different = 0;
    let cases = load(fixture);
    for case in &cases {
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let (name, props, state) = (
                case.argument(0),
                case.argument(1),
                case.argument::<Value>(2),
            );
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
            let pieces = drawn(&dioxus_ssr::render(&page));
            case.assert_returns(&without_still_rows(without_drag_texts(pieces)));
        }));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "of {} walks", cases.len());
}

#[test]
fn every_walk_starts_as_in_the_original() {
    check_starts("markup");
}

#[test]
fn every_walk_of_all_columns_starts_as_in_the_original() {
    check_starts("newer/all-columns-markup");
}

#[test]
fn every_walk_of_the_sidebar_starts_as_in_the_original() {
    check_starts("newer/sidebar-markup");
}

/// Draws what waits for it, and says how often that was. Ends once nothing waits.
fn draws_until_it_rests(page: &mut VirtualDom) -> usize {
    let mut draws = 0;
    while page.wait_for_work().now_or_never().is_some() {
        page.render_immediate(&mut NoOpMutations);
        draws += 1;
        assert!(draws < 50, "the sidebar never comes to rest");
    }
    draws
}

/// The stores change with each word of an agent, and a sidebar can have a hundred rows.
#[test]
fn an_event_of_an_agent_that_changes_no_number_draws_no_row() {
    let cases = load("newer/sidebar-markup");
    let with_boards = cases
        .iter()
        .find(|case| case.argument::<Value>(2).get("boards").is_some());
    let case = with_boards.expect("a recording with the rows of boards");
    let app = FakeApp::new(Box::new(drop));
    let state: Value = case.argument(2);
    fill(&app, &state);
    let given = Given {
        name: "sidebar".to_owned(),
        props: Rc::new(json!({})),
        app: app.clone(),
    };
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { given });
    page.rebuild_in_place();
    draws_until_it_rests(&mut page);
    let before = dioxus_ssr::render(&page);

    // New lists with other rows in them, and the same numbers.
    let mut pushed = json!({
        "sessions": state["sessions"], "paused": state["paused"], "boards": state["boards"],
    });
    for session in pushed["sessions"].as_array_mut().unwrap() {
        session["pid"] = json!(4343);
    }
    fill(&app, &pushed);
    assert_eq!(draws_until_it_rests(&mut page), 0);

    // An agent that ends is another number.
    for session in pushed["sessions"].as_array_mut().unwrap() {
        session["status"] = json!("exited");
    }
    fill(&app, &pushed);
    assert!(draws_until_it_rests(&mut page) > 0);
    assert_ne!(dioxus_ssr::render(&page), before);
}

/// An app that writes down when the icons outside the program's own few are asked for.
struct Counted {
    app: FakeApp,
    loads: Rc<Cell<usize>>,
}

struct Counting(Rc<Cell<usize>>);

impl IconCatalogSource for Counting {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        self.0.set(self.0.get() + 1);
        async { Ok(String::new()) }.boxed_local()
    }
}

impl Outside for Counted {
    shared::board_manager_outside!();

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        Rc::new(Counting(self.loads.clone()))
    }
}

/// The Column Manager as this recording starts, and how often the icons were asked for.
fn counted_manager(case: &Case) -> (VirtualDom, Rc<Cell<usize>>) {
    let app = FakeApp::new(Box::new(drop));
    fill(&app, &case.argument(2));
    let props: Rc<Value> = Rc::new(case.argument(1));
    let loads = Rc::new(Cell::new(0));
    let counted = (app, props, loads.clone());
    let mut page = VirtualDom::new(|| {
        let (app, props, loads) = use_context::<(FakeApp, Rc<Value>, Rc<Cell<usize>>)>();
        use_outside_provider(|| {
            Rc::new(Counted {
                app: app.clone(),
                loads,
            })
        });
        app.provide();
        let help = use_hook(|| Rc::new(Help::follow()));
        provide_drag_help(help);
        let tell = use_callback(|_| {});
        rsx! {
            Draw { name: "boardManager", props, tell }
        }
    });
    page.insert_any_root_context(Box::new(counted));
    page.rebuild_in_place();
    (page, loads)
}

/// A pointer that is somewhere. The crate gives this event no default.
fn pointer() -> SerializedPointerData {
    let mut data = serde_json::to_value(SerializedMouseData::default()).unwrap();
    let own = json!({
        "pointer_id": 1, "width": 1.0, "height": 1.0, "pressure": 0.0, "tangential_pressure": 0.0, "tilt_x": 0,
        "tilt_y": 0, "twist": 0, "pointer_type": "mouse", "is_primary": true,
    });
    data.as_object_mut()
        .unwrap()
        .extend(own.as_object().unwrap().clone());
    serde_json::from_value(data).unwrap()
}

/// "hovering the Icon button starts the map without opening the picker" and the case of the focus, of
/// `tests/ui/column-icon-catalog.spec.ts`.
#[test]
fn pointing_at_the_icon_button_or_focusing_it_loads_the_icons_once() {
    let button = ("data-testid", "board-manager-icon");
    let cases = load("markup");
    let shows_button = |case: &&Case| {
        case.argument::<String>(0) == "boardManager"
            && dioxus_ssr::render(&counted_manager(case).0).contains(button.1)
    };
    let case = cases
        .iter()
        .find(shows_button)
        .expect("a recording of a column's page");
    for event in ["pointerenter", "focus"] {
        let (mut page, loads) = counted_manager(case);
        // The dialog alone asks for nothing.
        assert_eq!(loads.get(), 0);
        for _ in 0..2 {
            match event {
                "focus" => send(&page, button, event, SerializedFocusData::default()),
                _ => send(&page, button, event, pointer()),
            }
        }
        assert_eq!(loads.get(), 1, "{event}");
        // An open picker is in the markup only once it is drawn.
        page.render_immediate(&mut NoOpMutations);
        assert!(
            !dioxus_ssr::render(&page).contains("icon-picker"),
            "{event}"
        );
    }
}
