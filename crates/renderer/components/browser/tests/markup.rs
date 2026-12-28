//! The small screens of the pane as they are drawn first, beside what the originals draw, and the two sums of the
//! annotations. `fixtures/record/markup.ts` has the cases.

#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

#[path = "../../common/tests/pieces/mod.rs"]
mod pieces;
#[expect(dead_code, reason = "no screen here plays a step")]
mod support;

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::BrowserAnnotationItem;
use kangentic_ui_browser::annotations::annotation_bar::{
    AnnotationBar, AnnotationBarCorner, nearest_corner,
};
use kangentic_ui_browser::annotations::annotation_composer::{
    AnnotationCalls, AnnotationComposer, annotation_rows_max_height,
};
use kangentic_ui_browser::annotations::use_browser_annotations::AnnotationRowView;
use kangentic_ui_browser::app::{BrowserApp, use_browser_app_provider};
use kangentic_ui_browser::browser_crashed_state::BrowserCrashedState;
use kangentic_ui_browser::browser_empty_state::BrowserEmptyState;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use serde::Deserialize;
use serde_json::Value;

use support::{Scene, app_on, read};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bar {
    corner: AnnotationBarCorner,
    mark_active: bool,
    can_undo: bool,
    faded: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    number: usize,
    note: String,
    active: bool,
    on_page: bool,
    url: String,
    items: Vec<BrowserAnnotationItem>,
}

impl From<Row> for AnnotationRowView {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            number: row.number,
            note: row.note,
            active: row.active,
            on_page: row.on_page,
            url: row.url,
            items: row.items,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Composer {
    rows: Vec<Row>,
    can_start_next: bool,
    at_cap: bool,
    mode_active: bool,
    rows_max_height: f64,
    sending: bool,
    sendable_count: usize,
}

struct Early;
impl Outside for Early {
    fn use_spinner_wait(&self) -> bool {
        false
    }
}

#[component]
fn Shows(app: BrowserApp, screen: String, given: Value) -> Element {
    use_outside_provider(|| Rc::new(Early));
    use_core_provider(|| Core::new(FakeCore::default()));
    use_browser_app_provider(|| app);
    let bar = use_element_ref();
    let calls = AnnotationCalls {
        select: use_callback(|_| {}),
        change_note: use_callback(|_| {}),
        next: use_callback(|()| {}),
        remove: use_callback(|_| {}),
        remove_item: use_callback(|_| {}),
        hover_annotation: use_callback(|_| {}),
        hover_item: use_callback(|_| {}),
    };
    match screen.as_str() {
        "crashed" => rsx! {
            BrowserCrashedState { kind: read(&given), onreload: |()| {} }
        },
        "empty" => rsx! {
            BrowserEmptyState { onsubmit: |_| {} }
        },
        "bar" => {
            let look: Bar = read(&given);
            rsx! {
                AnnotationBar {
                    bar,
                    corner: look.corner,
                    oncornerchange: |_| {},
                    mark_active: look.mark_active,
                    can_undo: look.can_undo,
                    faded: look.faded,
                    ontogglemark: |()| {},
                    onundo: |()| {},
                }
            }
        }
        "composer" => {
            let look: Composer = read(&given);
            rsx! {
                AnnotationComposer {
                    rows: look.rows.into_iter().map(AnnotationRowView::from).collect::<Vec<_>>(),
                    can_start_next: look.can_start_next,
                    at_cap: look.at_cap,
                    mode_active: look.mode_active,
                    rows_max_height: look.rows_max_height,
                    sending: look.sending,
                    sendable_count: look.sendable_count,
                    calls,
                    onhoverlist: |_| {},
                    onclear: |()| {},
                    onsend: |()| {},
                    onactivenotefocused: |_| {},
                }
            }
        }
        other => panic!("no screen {other}"),
    }
}

/// The pieces, with the rules of each style sorted.
fn comparable(html: &str) -> Vec<String> {
    let attribute = |text: &str| {
        // React writes this name as the property has it. A page reads both as one.
        if let Some(value) = text.strip_prefix("spellcheck=") {
            return Some(format!("spellCheck={value}"));
        }
        let Some(style) = text.strip_prefix("style=") else {
            return Some(text.to_owned());
        };
        // Dioxus writes the name of a rule that has no value.
        let rules = style.split(';').map(str::trim);
        let mut rules: Vec<&str> = rules.filter(|rule| !rule.ends_with(':')).collect();
        rules.sort_unstable();
        (!rules.is_empty()).then(|| format!("style={}", rules.join(";")))
    };
    let piece = |piece: String| {
        if !piece.starts_with('<') {
            return piece;
        }
        let attributes: Vec<String> = piece.split(" | ").filter_map(attribute).collect();
        attributes.join(" | ")
    };
    pieces::pieces(html).into_iter().map(piece).collect()
}

#[test]
fn the_small_screens() {
    let mut different = 0;
    for case in cases("markup") {
        let (screen, given): (String, Value) = (case.argument(0), case.argument(1));
        let app = app_on(&Rc::new(Scene::default()), given != "darwin");
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { app, screen, given });
        page.rebuild_in_place();
        let drawn = comparable(&dioxus_ssr::render(&page));
        // Every case that differs is printed, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}

#[test]
fn the_corner_nearest_to_where_the_bar_is_dropped() {
    for case in cases("nearest-corner") {
        let corner = nearest_corner(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            case.argument(3),
        );
        case.assert_returns(&corner);
    }
}

#[test]
fn how_tall_the_list_of_annotations_grows() {
    for case in cases("rows-max-height") {
        case.assert_returns(&annotation_rows_max_height(case.argument(0)));
    }
}
