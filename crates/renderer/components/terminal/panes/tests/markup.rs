//! Each component as HTML beside what the original draws from the same stores and props. A scenario is the JSON that
//! `fixtures/record/scenarios.ts` writes.

#[path = "../examples/pages/app.rs"]
#[expect(dead_code, reason = "the walks use the rest of it")]
pub(crate) mod app;
#[path = "../../../board/tests/pieces/mod.rs"]
mod pieces;

use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{EventType, OrUnknown, SessionEvent};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_terminal::activity_log::{EventLine, is_renderable_event_type};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use app::board::read;
use app::draws::{Given, whole};
use app::use_terminals_app;
use pieces::pieces;

/// `NOW` of `fixtures/record/scenarios.ts`
const NOW: f64 = 1_767_355_200_000.0;

#[component]
fn Shows(scenario: Value) -> Element {
    let time = LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    use_terminals_app(&scenario, Some(time), &Rc::default());
    let component = scenario["component"].as_str().unwrap_or_default();
    whole(component, &Given(scenario["props"].clone()))
}

/// What the original drew in each case.
fn originals<Drawn: DeserializeOwned>(name: &str) -> Vec<Drawn> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("fixtures/{name}.json"));
    let recording: Value =
        serde_json::from_str(&fs::read_to_string(file).expect("a recording")).expect("a recording");
    let cases = recording["cases"].as_array().expect("its cases");
    cases.iter().map(|case| read(&case["output"])).collect()
}

/// Leaves out what makes no difference on a page: the order of the styles and of the classes, an empty one of
/// either, and the value of a `select`, which React never writes down.
fn as_shown(piece: &str) -> String {
    if !piece.starts_with('<') {
        return piece.to_owned();
    }
    let is_select = piece.starts_with("<select ");
    let parts = piece
        .split(" | ")
        .filter_map(|part| match part.split_once('=') {
            Some(("value", _)) if is_select => None,
            Some(("class", "")) => None,
            Some(("class", words)) => {
                let mut words: Vec<&str> = words.split(' ').collect();
                words.sort_unstable();
                Some(format!("class={}", words.join(" ")))
            }
            Some(("style", styles)) => {
                let mut styles: Vec<String> = styles
                    .split(';')
                    .filter_map(|style| {
                        let (name, value) = style.split_once(':')?;
                        (!value.trim().is_empty())
                            .then(|| format!("{}:{}", name.trim(), value.trim()))
                    })
                    .collect();
                styles.sort_unstable();
                (!styles.is_empty()).then(|| format!("style={}", styles.join(";")))
            }
            // An attribute that is there or not. React writes no value for it.
            Some(("inert", "true")) => Some("inert=".to_owned()),
            // HTML reads both.
            Some(("colSpan", columns)) => Some(format!("colspan={columns}")),
            _ => Some(part.to_owned()),
        });
    parts.collect::<Vec<_>>().join(" | ")
}

fn shown(pieces: &[String]) -> Vec<String> {
    pieces.iter().map(|piece| as_shown(piece)).collect()
}

/// The first pieces where the two part.
fn difference(original: &[String], drawn: &[String]) -> Option<String> {
    let at = (0..original.len().max(drawn.len())).find(|&at| original.get(at) != drawn.get(at))?;
    let around = |pieces: &[String]| {
        let shown = pieces.iter().skip(at).take(4);
        shown
            .map(|piece| format!("\n    {piece}"))
            .collect::<String>()
    };
    Some(format!(
        "piece {at}\n  original:{}\n  port:{}",
        around(original),
        around(drawn)
    ))
}

/// Every case that differs is named, not just the first.
fn draws_as_the_original(name: &str) {
    let mut different = Vec::new();
    let cases = load(env!("CARGO_MANIFEST_DIR"), name);
    for (index, (case, original)) in cases
        .into_iter()
        .zip(originals::<Vec<String>>(name))
        .enumerate()
    {
        let scenario: Value = case.argument(0);
        let drawn = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let mut page = VirtualDom::new_with_props(Shows, ShowsProps { scenario });
            page.rebuild_in_place();
            pieces(&dioxus_ssr::render(&page))
        }));
        let found = match drawn {
            Ok(drawn) => difference(&shown(&original), &shown(&drawn)),
            Err(_) => Some("it panics".to_owned()),
        };
        if let Some(found) = found {
            println!("{name} case {index}, {found}\n");
            different.push(index);
        }
    }
    assert!(different.is_empty(), "{name}: cases {different:?} differ");
}

#[component]
fn OneLine(event: Shared<SessionEvent>, show_label: bool) -> Element {
    let time = LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    use_terminals_app(&Value::Object(Map::new()), Some(time), &Rc::default());
    rsx! { EventLine { event, label: "fix-it", color_class: "text-blue-400", show_label } }
}

#[test]
fn each_line_of_the_log_draws_as_in_the_original() {
    let name = "draw-event-lines";
    let cases = load(env!("CARGO_MANIFEST_DIR"), name);
    for (index, (case, original)) in cases
        .into_iter()
        .zip(originals::<Option<Vec<String>>>(name))
        .enumerate()
    {
        let event: Shared<SessionEvent> = case.argument(0);
        let show_label: bool = case.argument(1);
        let mut page = VirtualDom::new_with_props(OneLine, OneLineProps { event, show_label });
        page.rebuild_in_place();
        let drawn = shown(&pieces(&dioxus_ssr::render(&page)));
        // The original gives nothing at all for an event with no line.
        let found = difference(&shown(&original.unwrap_or_default()), &drawn);
        assert!(
            found.is_none(),
            "{name} case {index}, {}",
            found.unwrap_or_default()
        );
    }
}

#[test]
fn an_event_has_a_line_when_it_has_one_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "renderable-event") {
        let r#type: OrUnknown<EventType> = case.argument(0);
        case.assert_returns(&is_renderable_event_type(&r#type));
    }
}

#[test]
fn a_session_in_the_monitor_draws_as_in_the_original() {
    draws_as_the_original("draw-monitor-cards");
}

#[test]
fn the_monitor_draws_as_in_the_original() {
    draws_as_the_original("draw-monitor");
}

#[test]
fn the_bottom_panel_draws_as_in_the_original() {
    draws_as_the_original("draw-panels");
}

#[test]
fn a_terminal_a_shell_and_the_log_draw_as_in_the_original() {
    draws_as_the_original("draw-terminals");
}

#[test]
fn the_bar_under_a_terminal_draws_as_in_the_original() {
    draws_as_the_original("draw-bars");
}

#[test]
fn the_bar_and_the_monitor_say_that_an_agent_starts_while_its_shell_is_slow() {
    draws_as_the_original("newer/draw-slow-starts");
}

#[test]
fn the_tools_of_a_session_draw_as_in_the_original() {
    draws_as_the_original("draw-tables");
}

#[test]
fn the_lists_of_the_bar_draw_as_in_the_original() {
    draws_as_the_original("draw-popovers");
}

#[test]
fn the_model_and_the_effort_draw_as_in_the_original() {
    draws_as_the_original("draw-pickers");
}

#[test]
fn the_other_parts_of_the_bar_draw_as_in_the_original() {
    draws_as_the_original("draw-parts");
}

/// What a component shows from now on, in place of what it began with.
static NEXT: GlobalSignal<Option<Value>> = Signal::global(|| None);

#[component]
fn Changes(first: Value) -> Element {
    let scenario = NEXT.read().clone().unwrap_or(first);
    rsx! { Shows { scenario } }
}

/// An agent gives a waiting task another model while its window is open.
#[test]
fn the_bar_of_a_waiting_task_follows_a_change_of_its_model() {
    let name = "draw-parts";
    let cases = load(env!("CARGO_MANIFEST_DIR"), name).into_iter();
    let cases: Vec<(Value, Vec<String>)> = cases
        .map(|case| case.argument(0))
        .zip(originals(name))
        .collect();
    let with_model = |model: &str| {
        let mut cases = cases.iter();
        let found = cases.find(|(scenario, _)| {
            scenario["component"] == "QueuedContextBar"
                && scenario["props"]["task"]["model_override"] == model
        });
        found.expect("a bar with this model").clone()
    };
    let (first, original) = with_model("claude-opus-5-5");
    let mut page = VirtualDom::new_with_props(Changes, ChangesProps { first });
    page.rebuild_in_place();
    let drawn = |page: &VirtualDom| shown(&pieces(&dioxus_ssr::render(page)));
    assert_eq!(drawn(&page), shown(&original));

    let (next, original) = with_model("unnamed-model");
    page.in_scope(ScopeId::ROOT, || *NEXT.write() = Some(next));
    page.render_immediate(&mut NoOpMutations);
    assert_eq!(drawn(&page), shown(&original));
}
