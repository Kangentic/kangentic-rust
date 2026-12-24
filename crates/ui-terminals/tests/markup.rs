//! Each component as HTML beside what the original draws from the same stores and props. A scenario is the JSON that
//! `fixtures/record/scenarios.ts` writes.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a case that does not read as expected fails its test"
)]

#[path = "../examples/pages/app.rs"]
#[expect(dead_code, reason = "the walks use the rest of it")]
mod app;
#[path = "../../ui-board/tests/pieces/mod.rs"]
mod pieces;

use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::load;
use kangentic_shared_types::PopOutTaskParams;
use kangentic_shared_types::{EventType, OrUnknown, RateLimitWindow, SessionEvent};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_common::popover_position::PopoverVertical;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::sessions::PaneViewMode;
use kangentic_ui_terminals::activity_log::{ActivityLog, EventLine, is_renderable_event_type};
use kangentic_ui_terminals::by_tool_table::ByToolTable;
use kangentic_ui_terminals::context_bar::ContextBar;
use kangentic_ui_terminals::context_bar_fold::ContextBarFoldId;
use kangentic_ui_terminals::context_bar_overflow::{ContextBarOverflow, ContextBarOverflowItem};
use kangentic_ui_terminals::context_bar_popover::{AliasPopoverOption, ContextBarPopover, PopoverOption};
use kangentic_ui_terminals::elapsed_time::ElapsedTime;
use kangentic_ui_terminals::file_drop_overlay::FileDropOverlay;
use kangentic_ui_terminals::model_effort_picker::{ModelEffortPicker, ModelEffortTarget, PickerMode};
use kangentic_ui_terminals::monitor_body::MonitorBody;
use kangentic_ui_terminals::monitor_card::MonitorCard;
use kangentic_ui_terminals::monitor_summary_cards::MonitorSummaryCards;
use kangentic_ui_terminals::monitor_table::MonitorTable;
use kangentic_ui_terminals::monitor_toolbar::MonitorToolbar;
use kangentic_ui_terminals::open::FileDrop;
use kangentic_ui_terminals::pre_spawn_context_bar::PreSpawnContextBar;
use kangentic_ui_terminals::profile_picker::ProfilePicker;
use kangentic_ui_terminals::queued_context_bar::QueuedContextBar;
use kangentic_ui_terminals::rate_limit_meter::RateLimitTrack;
use kangentic_ui_terminals::shell_pane::ShellPane;
use kangentic_ui_terminals::terminal_panel::TerminalPanel;
use kangentic_ui_terminals::terminal_tab::TerminalTab;
use kangentic_ui_terminals::tool_breakdown_popover::{ToolBreakdownPopover, ToolBreakdownSource};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use app::board::read;
use app::use_terminals_app;
use pieces::pieces;

/// `NOW` of `fixtures/record/scenarios.ts`
const NOW: f64 = 1_767_355_200_000.0;

/// The props of one case.
#[derive(Clone, PartialEq)]
struct Given(Value);

impl Given {
    fn get<T: DeserializeOwned>(&self, name: &str) -> T {
        read(self.0.get(name).unwrap_or(&Value::Null))
    }

    fn or<T: DeserializeOwned>(&self, name: &str, default: T) -> T {
        self.get::<Option<T>>(name).unwrap_or(default)
    }

    fn list(&self, name: &str) -> Vec<Given> {
        let list: Vec<Value> = self.or(name, Vec::new());
        list.into_iter().map(Given).collect()
    }
}

fn options(props: &Given, name: &str) -> Vec<PopoverOption> {
    let option = |option: &Given| PopoverOption {
        value: option.get("value"),
        label: option.get("label"),
        one_million_value: option.get("oneMillionValue"),
        context_label: option.get("contextLabel"),
    };
    props.list(name).iter().map(option).collect()
}

fn alias_options(props: &Given) -> Vec<AliasPopoverOption> {
    let option = |option: &Given| AliasPopoverOption {
        value: option.get("value"),
        label: option.get("label"),
        target: option.get("target"),
        title: option.get("title"),
    };
    props.list("aliasOptions").iter().map(option).collect()
}

#[component]
fn Popover(given: Given) -> Element {
    let props = given;
    let trigger = use_element_ref();
    rsx! {
        ContextBarPopover {
            trigger,
            title: props.get::<String>("title"),
            alias_options: alias_options(&props),
            options: options(&props, "options"),
            pinned_options: options(&props, "pinnedOptions"),
            current_value: props.get::<Option<String>>("currentValue"),
            expand_to_current: props.or("expandToCurrent", true),
            swimlane_default: props.get::<Option<String>>("swimlaneDefault"),
            swimlane_default_label: props.get::<Option<String>>("swimlaneDefaultLabel"),
            onselect: |_| {},
            onclose: |()| {},
            test_id: props.get::<Option<String>>("testId"),
        }
    }
}

#[component]
fn Tools(given: Given) -> Element {
    let props = given;
    let trigger = use_element_ref();
    rsx! {
        ToolBreakdownPopover {
            trigger,
            source: ToolBreakdownSource::Rows(props.get("rows")),
            placement: PopoverVertical::Below,
            onclose: |()| {},
            test_id: props.get::<Option<String>>("testId"),
        }
    }
}

#[component]
fn Overflow(given: Given) -> Element {
    let props = given;
    let button = use_element_ref();
    let ids: Vec<String> = props.get("items");
    let items = ids.into_iter().map(|id| ContextBarOverflowItem {
        id: ContextBarFoldId::from_name(&id).expect("a pill that folds"),
        node: rsx! { span { "{id}" } },
    });
    rsx! {
        ContextBarOverflow {
            button,
            items: items.collect::<Vec<_>>(),
            open: props.get::<bool>("open"),
            onopenchange: |_| {},
        }
    }
}

#[component]
fn Drop(given: Given) -> Element {
    let props = given;
    let drop = FileDrop {
        file_drag_active: props.get("fileDragActive"),
        hovering_overlay: props.get("hoveringOverlay"),
        handle_overlay_drag_enter: use_callback(|_| {}),
        handle_overlay_drag_leave: use_callback(|()| {}),
        handle_overlay_drag_over: use_callback(|_| {}),
        handle_overlay_drop: use_callback(|_| {}),
    };
    rsx! { FileDropOverlay { drop } }
}

fn picker(props: &Given) -> Element {
    let target: Value = props.get("target");
    let target = match target["taskId"].as_str() {
        Some(task_id) => ModelEffortTarget::Task {
            task_id: task_id.to_owned(),
        },
        None => ModelEffortTarget::Session {
            oninject: EventHandler::new(|_| {}),
        },
    };
    let mode: String = props.get("mode");
    rsx! {
        ModelEffortPicker {
            target,
            agent: props.get::<Option<String>>("agent"),
            live_model_name: props.get::<Option<String>>("liveModelName"),
            live_model_id: props.get::<Option<String>>("liveModelId"),
            live_effort: props.get::<Option<String>>("liveEffort"),
            telemetry_landed: props.or("telemetryLanded", false),
            mode: if mode == "live" { PickerMode::Live } else { PickerMode::Prespawn },
        }
    }
}

fn whole(component: &str, props: &Given) -> Element {
    // A handler that is there, or not.
    let handler = |name: &str| props.or(name, false).then(|| EventHandler::new(|()| {}));
    match component {
        "ActivityLog" => rsx! {
            ActivityLog {
                active: props.get::<bool>("active"),
                session_ids: props.get::<Vec<String>>("sessionIds"),
                task_labels: Shared::new(props.get("taskLabels")),
            }
        },
        "ByToolTable" => rsx! { ByToolTable { rows: props.get::<Vec<_>>("rows") } },
        "ContextBar" => rsx! {
            ContextBar {
                session_id: props.get::<String>("sessionId"),
                agent_fallback: props.get::<Option<String>>("agentFallback"),
            }
        },
        "ContextBarOverflow" => rsx! { Overflow { given: props.clone() } },
        "ContextBarPopover" => rsx! { Popover { given: props.clone() } },
        "ElapsedTime" => rsx! {
            ElapsedTime { started_at: props.get::<String>("startedAt"), class: props.or("className", String::new()) }
        },
        "FileDropOverlay" => rsx! { Drop { given: props.clone() } },
        "ModelEffortPicker" => picker(props),
        "MonitorBody" => rsx! { MonitorBody {} },
        "MonitorCard" => rsx! {
            MonitorCard {
                row: Shared::new(props.get("row")),
                label_colors: props.get("labelColors"),
                dense: props.or("dense", false),
                onopen: |_| {},
                hide_project: props.or("hideProject", false),
            }
        },
        "MonitorSummaryCards" => rsx! { MonitorSummaryCards { rows: props.get::<Vec<_>>("rows") } },
        "MonitorTable" => rsx! {
            MonitorTable {
                rows: props.get::<Vec<_>>("rows"),
                onopen: |_| {},
                hide_project_column: props.or("hideProjectColumn", false),
            }
        },
        "MonitorToolbar" => rsx! {
            MonitorToolbar {
                view: Shared::new(props.get("view")),
                rows: props.get::<Vec<_>>("rows"),
                visible_count: props.get::<usize>("visibleCount"),
            }
        },
        "PreSpawnContextBar" => rsx! { PreSpawnContextBar { task_id: props.get::<String>("taskId") } },
        "ProfilePicker" => rsx! { ProfilePicker { task_id: props.get::<String>("taskId") } },
        "QueuedContextBar" => rsx! { QueuedContextBar { task: props.get("task") } },
        "RateLimitTrack" => match props.get::<Option<String>>("className").as_deref() {
            Some("w-24") => rsx! {
                RateLimitTrack { limit_window: props.get::<Option<RateLimitWindow>>("limitWindow"), now: props.get::<f64>("now"), class: "w-24" }
            },
            _ => rsx! {
                RateLimitTrack { limit_window: props.get::<Option<RateLimitWindow>>("limitWindow"), now: props.get::<f64>("now") }
            },
        },
        "ShellPane" => rsx! {
            ShellPane {
                session_id: props.get::<String>("sessionId"),
                panel_mode: props.get::<Option<PaneViewMode>>("panelMode"),
                onexpand: handler("canExpand"),
                oncollapse: handler("canCollapse"),
                pop_out_params: props.get::<Option<PopOutTaskParams>>("popOutParams"),
            }
        },
        "TerminalPanel" => rsx! {
            TerminalPanel {
                collapsed: props.or("collapsed", false),
                show_content: props.or("showContent", true),
                ontogglecollapse: handler("canToggle"),
            }
        },
        "TerminalTab" => rsx! {
            TerminalTab {
                session_id: props.get::<String>("sessionId"),
                task_id: props.get::<String>("taskId"),
                active: props.get::<bool>("active"),
            }
        },
        "ToolBreakdownPopover" => rsx! { Tools { given: props.clone() } },
        other => panic!("nothing draws {other}"),
    }
}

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
    let parts = piece.split(" | ").filter_map(|part| match part.split_once('=') {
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
                    (!value.trim().is_empty()).then(|| format!("{}:{}", name.trim(), value.trim()))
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
        shown.map(|piece| format!("\n    {piece}")).collect::<String>()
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
    for (index, (case, original)) in cases.into_iter().zip(originals::<Vec<String>>(name)).enumerate() {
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
