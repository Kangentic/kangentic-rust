//! Each component as HTML beside what the original draws from the same stores and props. A scenario is the JSON
//! that `fixtures/record/scenarios.ts` and `fixtures/record/debug.ts` write.

#[path = "../examples/pages/app/mod.rs"]
pub mod app;
use crate::pieces;

use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::Path;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{BoardName, Number, OrUnknown};
use kangentic_ui_board::activity::activity_cell_content::{ActivityCellContent, ActivityCellTip};
use kangentic_ui_board::activity::activity_debug_overlay::{ActivityDebugOverlay, SnapshotRow};
use kangentic_ui_board::activity::activity_line::{
    ActivityLine, ActivityLineMark, ActivityLineState, ActivityLineTone,
};
use kangentic_ui_board::activity::activity_reason_tooltip::{
    ActivityReasonTooltip, activity_reason_icon,
};
use kangentic_ui_board::activity::activity_timeline::ActivityTimeline;
use kangentic_ui_board::card::automations_disabled_strip::{
    AutomationsDisabledCardStrip, AutomationsDisabledGlyph, AutomationsDisabledStrip,
};
use kangentic_ui_board::card::card_message_trail::{CardMessageTrail, ExcerptLines, TrailMode};
use kangentic_ui_board::card::context_usage_footer::ContextUsageFooter;
use kangentic_ui_board::card::task_card::TaskCard;
use kangentic_ui_board::card::task_card_view::{
    BrowserAliveGlobe, BrowserHost, CardStatusBar, NoModelFooter, PendingFooter,
    PendingFooterState, TicketNumber, WorkflowWaitingBar, use_task_card_view_model,
};
use kangentic_ui_board::kanban_board::KanbanBoard;
use kangentic_ui_board::lanes::collapsed_lane::CollapsedLane;
use kangentic_ui_board::lanes::column_header_menu::ColumnHeaderMenu;
use kangentic_ui_board::lanes::done_swimlane::DoneSwimlane;
use kangentic_ui_board::lanes::swimlane::Swimlane;
use kangentic_ui_board::task_menus::archived_task_context_menu::ArchivedTaskContextMenu;
use kangentic_ui_board::task_menus::board_dialogs::BoardDialogs;
use kangentic_ui_board::task_menus::delete_task_dialog::DeleteTaskDialog;
use kangentic_ui_board::task_menus::send_to_backlog_dialog::SendToBacklogDialog;
use kangentic_ui_board::task_menus::task_context_menu::{MenuSessionToggle, TaskContextMenu};
use kangentic_ui_board::toolbar::command_terminal_button::CommandTerminalButton;
use kangentic_ui_board::toolbar::host_degraded_strip::HostDegradedStrip;
use kangentic_ui_board::toolbar::prompts_menu::{PromptsFlyout, PromptsPopover};
use kangentic_ui_board::toolbar::view_toggle::ViewToggle;
use kangentic_ui_board::workflow::workflow_menu_items::OpenWorkflowMenuItem;
use kangentic_ui_board::workflow::workflow_task_card_body::WorkflowTaskCardBody;
use kangentic_ui_common::marks::ACTIVITY_MARK_NAMES;
use kangentic_ui_common::overlays::popover_position::PopoverHorizontal;
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_utils_board::board::board_workflow::BoardWorkflow;
use kangentic_ui_utils_text::tasks::session_toggle::{
    SessionToggleDirection, SessionToggleRow, SessionToggleState,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

use app::{read, use_app};
use pieces::pieces;

/// `NOW` of `fixtures/record/scenarios.ts`
const NOW: f64 = 1_767_355_200_000.0;

/// The props of one case.
#[derive(Clone, PartialEq)]
struct Given(Value);

impl Given {
    fn has(&self, name: &str) -> bool {
        self.0.get(name).is_some_and(|value| !value.is_null())
    }

    fn get<T: DeserializeOwned>(&self, name: &str) -> T {
        read(self.0.get(name).unwrap_or(&Value::Null))
    }

    fn or<T: DeserializeOwned>(&self, name: &str, default: T) -> T {
        if self.has(name) {
            self.get(name)
        } else {
            default
        }
    }

    /// A class of the original, which a component takes as a word in the source.
    fn class(&self, name: &str, default: &'static str) -> &'static str {
        if self.has(name) {
            self.get::<String>(name).leak()
        } else {
            default
        }
    }
}

fn activity_line(line: &Given) -> ActivityLine {
    use ActivityLineState::{Finished, NeedsYou, Paused, Queued, Working};
    let state: String = line.get("state");
    let tone: String = line.get("tone");
    let mark: String = line.get("mark");
    ActivityLine {
        state: [NeedsYou, Working, Paused, Queued, Finished]
            .into_iter()
            .find(|each| each.as_str() == state)
            .expect("a state"),
        tone: match tone.as_str() {
            "attention" => ActivityLineTone::Attention,
            "working" => ActivityLineTone::Working,
            "faint" => ActivityLineTone::Faint,
            other => panic!("no tone {other}"),
        },
        mark: ACTIVITY_MARK_NAMES
            .into_iter()
            .find(|each| each.as_str() == mark)
            .map_or(ActivityLineMark::Finished, ActivityLineMark::Mark),
        text: line.get("text"),
        tip_text: line.get("tipText"),
        wait_since: line.or("waitSince", None),
    }
}

fn cell(props: &Given) -> Element {
    let tip = props.has("tip").then(|| {
        let tip = Given(props.get("tip"));
        let rows: Vec<Value> = tip.get("rows");
        let row = |row: Value| {
            let row = Given(row);
            TooltipRow {
                label: row.get("label"),
                keys: row.get("keys"),
                icon: None,
                id: None,
            }
        };
        ActivityCellTip {
            label: tip.get("label"),
            rows: rows.into_iter().map(row).collect(),
        }
    });
    rsx! {
        ActivityCellContent {
            line: activity_line(&Given(props.get("line"))),
            now: props.get::<f64>("now"),
            tip,
            test_id: props.or::<Option<String>>("testId", None),
            show_mark: props.or("showMark", true),
        }
    }
}

fn message_trail(props: &Given) -> Element {
    use ExcerptLines::{Five, Four, One, Three, Two};
    let count: usize = props.get("lines");
    let mode: String = props.get("mode");
    let lines = [One, Two, Three, Four, Five]
        .into_iter()
        .find(|lines| lines.count() == count);
    rsx! {
        CardMessageTrail {
            entries: props.get::<Shared<Vec<_>>>("entries"),
            lines: lines.expect("one to five lines"),
            mode: if mode == "lines" { TrailMode::Lines } else { TrailMode::Latest },
            line_class: props.class("lineClass", ""),
            terminal: props.or("terminal", false),
            test_id: props.or("testId", "task-card-trail".to_owned()),
        }
    }
}

/// The parts at the foot of a card, and the small ones in it.
fn card_part(component: &str, props: &Given) -> Element {
    let divider = props.or("divider", true);
    let test_id: Option<String> = props.or("testId", None);
    match component {
        "BrowserAliveGlobe" => rsx! {
            BrowserAliveGlobe {
                test_id: props.get::<String>("testId"),
                tip: props.or::<Option<String>>("tip", None),
                crash: props.or("crash", None),
                host: if props.or("host", String::new()) == "terminal" { BrowserHost::Terminal } else { BrowserHost::Task },
            }
        },
        "CardStatusBar" => rsx! {
            CardStatusBar {
                test_id: props.get::<String>("testId"),
                tip: props.or::<Option<String>>("tip", None),
                divider,
                tone_class: props.class("toneClass", "text-fg-faint"),
                span { {props.get::<String>("text")} }
            }
        },
        "ContextUsageFooter" => rsx! {
            ContextUsageFooter {
                model_name: props.get::<String>("modelName"),
                percent: props.get::<f64>("percent"),
                occupancy_known: props.or("occupancyKnown", true),
                unknown_label: props.or::<Option<String>>("unknownLabel", None),
                test_id: props.or("testId", "usage-bar".to_owned()),
                class: props.or("className", String::new()),
                divider,
            }
        },
        "NoModelFooter" => rsx! {
            NoModelFooter {
                live_telemetry_unsupported: props.or("liveTelemetryUnsupported", None),
                resuming: props.get::<bool>("resuming"),
                divider,
                test_id,
            }
        },
        "PendingFooter" => {
            let state: String = props.get("state");
            let state = match state.as_str() {
                "starting" => PendingFooterState::Starting,
                "resuming" => PendingFooterState::Resuming,
                "queued" => PendingFooterState::Queued { session_id: None },
                "paused" => PendingFooterState::Paused {
                    start_blocked_reason: props.or("startBlockedReason", None),
                    suspended_by: props.or("suspendedBy", None),
                },
                other => panic!("no footer {other}"),
            };
            rsx! {
                PendingFooter { state, divider, test_id }
            }
        }
        "TicketNumber" => rsx! {
            TicketNumber {
                display_id: props.get::<Number>("displayId"),
                test_id: props.get::<String>("testId"),
                class: props.or("className", String::new()),
            }
        },
        "WorkflowWaitingBar" => rsx! {
            WorkflowWaitingBar { label: props.get::<String>("label"), paused: props.get::<bool>("paused") }
        },
        other => panic!("nothing draws {other}"),
    }
}

/// The card of a workflow's canvas, which its caller gives the view.
#[component]
fn WorkflowCard(given: Given) -> Element {
    let props = given;
    let task: Shared<kangentic_shared_types::Task> = use_hook(|| props.get("task"));
    let view = use_task_card_view_model(&task);
    let density = view.card_density.clone();
    rsx! {
        WorkflowTaskCardBody { task, view, density, interactive: props.get::<bool>("interactive") }
    }
}

fn task_menu(props: &Given) -> Element {
    let offers: Vec<String> = props.or("offers", Vec::new());
    let offers = |name: &str| {
        let is_offered = offers.iter().any(|offer| offer == name);
        is_offered.then(|| EventHandler::new(|()| {}))
    };
    let refusals = props.has("refuses").then(|| Given(props.get("refuses")));
    let move_refusal = refusals.map(|refusals| {
        Callback::new(move |lane_id: String| refusals.or::<Option<String>>(&lane_id, None))
    });
    let session_toggle = props.has("toggles").then(|| {
        let row = Given(props.get("toggles"));
        let (direction, state): (String, String) = (row.get("direction"), row.get("sessionState"));
        MenuSessionToggle {
            row: SessionToggleRow {
                direction: if direction == "pause" {
                    SessionToggleDirection::Pause
                } else {
                    SessionToggleDirection::Resume
                },
                session_state: match state.as_str() {
                    "active" => SessionToggleState::Active,
                    "queued" => SessionToggleState::Queued,
                    "suspended" => SessionToggleState::Suspended,
                    other => panic!("no state {other}"),
                },
                refusal: row.get("refusal"),
            },
            ontoggle: EventHandler::new(|_| {}),
        }
    });
    rsx! {
        TaskContextMenu {
            position: props.get("position"),
            task: props.get("task"),
            swimlanes: props.get("swimlanes"),
            boards: props.get::<Vec<BoardName>>("boards"),
            onedit: |()| {},
            onshowchanges: |()| {},
            onmoveto: |_| {},
            onsendtobacklog: |()| {},
            onarchive: |()| {},
            ondelete: |()| {},
            onclose: |()| {},
            move_refusal,
            send_away_refusal: props.or::<Option<String>>("sendAwayRefusal", None),
            onnewworkflow: offers("workflow"),
            ontoggleautomations: offers("automations"),
            session_toggle,
            test_id: props.class("testId", "task-context-menu"),
        }
    }
}

fn menu(component: &str, props: &Given) -> Element {
    match component {
        "ArchivedTaskContextMenu" => rsx! {
            ArchivedTaskContextMenu {
                position: props.get("position"),
                task: props.get("task"),
                swimlanes: props.get("swimlanes"),
                onopen: |()| {},
                onviewconversation: |()| {},
                onshowchanges: |()| {},
                onrestoreto: |_| {},
                ondelete: |()| {},
                onclose: |()| {},
            }
        },
        "ColumnHeaderMenu" => rsx! {
            ColumnHeaderMenu { swimlane_id: props.get::<String>("swimlaneId") }
        },
        "DeleteTaskDialog" => rsx! {
            DeleteTaskDialog { title: props.get::<String>("title"), onconfirm: |_| {}, oncancel: |()| {} }
        },
        "OpenWorkflowMenuItem" => rsx! {
            OpenWorkflowMenuItem { workflow: board_workflow(&Given(props.get("workflow"))), onopen: |()| {}, onclose: |()| {} }
        },
        "PromptsFlyout" => rsx! {
            PromptsFlyout {
                project_path: props.get::<Option<String>>("projectPath"),
                onpick: |_| {},
                onclose: |()| {},
                test_id_prefix: props.get::<String>("testIdPrefix"),
            }
        },
        "PromptsPopover" => rsx! {
            Popover { given: props.clone() }
        },
        "SendToBacklogDialog" => rsx! {
            SendToBacklogDialog { title: props.get::<String>("title"), onconfirm: |_| {}, oncancel: |()| {} }
        },
        "TaskContextMenu" => task_menu(props),
        other => card_part(other, props),
    }
}

fn board_workflow(workflow: &Given) -> BoardWorkflow {
    BoardWorkflow {
        workflow_id: workflow.get("workflowId"),
        home_project_id: workflow.get("homeProjectId"),
        title: workflow.get("title"),
        color_slot: workflow.get("colorSlot"),
        state: workflow.get::<OrUnknown<_>>("state"),
        waiting_for: workflow.get("waitingFor"),
        has_links: workflow.get("hasLinks"),
        stall_reason: workflow.get("stallReason"),
    }
}

#[component]
fn Popover(given: Given) -> Element {
    let props = given;
    let trigger = use_element_ref();
    let align: String = props.or("align", "right".to_owned());
    rsx! {
        PromptsPopover {
            open: props.get::<bool>("open"),
            onclose: |_| {},
            trigger,
            menu_id: props.get::<String>("menuId"),
            project_path: props.get::<Option<String>>("projectPath"),
            show_heading: props.or("showHeading", false),
            onpick: |_| {},
            test_id: props.get::<String>("testId"),
            option_test_id_prefix: props.get::<String>("optionTestIdPrefix"),
            align: if align == "left" { PopoverHorizontal::Left } else { PopoverHorizontal::Right },
        }
    }
}

fn whole(component: &str, props: &Given) -> Element {
    match component {
        "ActivityCellContent" => cell(props),
        "ActivityDebugOverlay" => rsx! {
            ActivityDebugOverlay {}
        },
        "ActivityReasonIcon" => rsx! {
            div { {activity_reason_icon(&props.get("reason"))} }
        },
        "ActivityReasonTooltip" => rsx! {
            ActivityReasonTooltip { reason: props.get("reason"), now: props.get::<f64>("now") }
        },
        "ActivityTimeline" => rsx! {
            ActivityTimeline {
                snapshot: props.get("snapshot"),
                session_events: props.or("sessionEvents", None),
                poll_now: props.get::<f64>("pollNow"),
            }
        },
        "AutomationsDisabledCardStrip" => rsx! {
            AutomationsDisabledCardStrip { test_id: props.get::<String>("testId") }
        },
        "AutomationsDisabledGlyph" => rsx! {
            AutomationsDisabledGlyph {}
        },
        "AutomationsDisabledStrip" => rsx! {
            AutomationsDisabledStrip { density: props.get("density") }
        },
        "BoardDialogs" => rsx! {
            BoardDialogs {}
        },
        "CardMessageTrail" => message_trail(props),
        "CollapsedLane" => rsx! {
            CollapsedLane { swimlane: props.get("swimlane"), count: props.get::<usize>("count") }
        },
        "CommandTerminalButton" => {
            let collapse = Given(props.get("collapse"));
            rsx! {
                CommandTerminalButton {
                    collapse: ToolbarControlCollapse {
                        button: collapse.class("button", ""),
                        label: collapse.class("label", ""),
                        button_with_count: None,
                    },
                    label_hidden: props.get::<bool>("labelHidden"),
                    panel_open: props.get::<bool>("panelOpen"),
                    ontoggle: |()| {},
                }
            }
        }
        "DoneSwimlane" => rsx! {
            DoneSwimlane { swimlane: props.get("swimlane"), tasks: props.get("tasks") }
        },
        "HostDegradedStrip" => rsx! {
            HostDegradedStrip { project: props.get("project") }
        },
        "KanbanBoard" => rsx! {
            KanbanBoard {}
        },
        "SnapshotRow" => rsx! {
            SnapshotRow {
                snapshot: props.get("snapshot"),
                label: props.get::<String>("label"),
                poll_now: props.get::<f64>("pollNow"),
            }
        },
        "Swimlane" => rsx! {
            Swimlane { swimlane: props.get("swimlane"), tasks: props.get("tasks") }
        },
        "TaskCard" => rsx! {
            TaskCard {
                task: props.get("task"),
                is_drag_overlay: props.or("isDragOverlay", false),
                compact: props.or("compact", false),
            }
        },
        "ViewToggle" => rsx! {
            ViewToggle {
                onlaunchprompt: |_| {},
                ontogglecommandterminal: |()| {},
                command_terminal_open: props.get::<bool>("commandTerminalOpen"),
            }
        },
        "WorkflowTaskCardBody" => rsx! {
            WorkflowCard { given: props.clone() }
        },
        other => menu(other, props),
    }
}

#[component]
fn Shows(scenario: Value) -> Element {
    let time = LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    use_app(&scenario, Some(time));
    let component = scenario
        .get("component")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let props = scenario.get("props").cloned().unwrap_or(Value::Null);
    whole(component, &Given(props))
}

/// What the original drew in each case.
fn originals(name: &str) -> Vec<Vec<String>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("fixtures/{name}.json"));
    let recording: Value =
        serde_json::from_str(&fs::read_to_string(file).expect("a recording")).expect("a recording");
    let cases = recording["cases"].as_array().expect("its cases");
    cases.iter().map(|case| read(&case["output"])).collect()
}

/// Shows where the two part, with a few pieces around it.
fn assert_same(original: &[String], drawn: &[String]) {
    let Some(at) =
        (0..original.len().max(drawn.len())).find(|&at| original.get(at) != drawn.get(at))
    else {
        return;
    };
    let around = |pieces: &[String]| {
        let shown = pieces.iter().skip(at).take(4);
        shown
            .map(|piece| format!("\n    {piece}"))
            .collect::<String>()
    };
    panic!(
        "piece {at}\n  original:{}\n  port:{}",
        around(original),
        around(drawn)
    );
}

/// Leaves out what makes no difference on a page: the order of the styles and of the classes, an empty one of
/// either, and which number the help for a drag has.
fn as_shown(piece: &str) -> String {
    if !piece.starts_with('<') {
        return piece.to_owned();
    }
    let parts = piece
        .split(" | ")
        .filter_map(|part| match part.split_once('=') {
            Some(("class" | "aria-describedby", "")) => None,
            Some(("aria-describedby", id)) if id.starts_with("DndDescribedBy-") => {
                Some("aria-describedby=help".to_owned())
            }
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
            _ => Some(part.to_owned()),
        });
    parts.collect::<Vec<_>>().join(" | ")
}

/// The texts a drag has for a screen reader. The original adds them after its first drawing.
fn without_drag_help(mut pieces: Vec<String>) -> Vec<String> {
    for id in ["id=DndDescribedBy-", "id=DndLiveRegion-"] {
        while let Some(start) = pieces
            .iter()
            .position(|piece| piece.contains(&format!("| {id}")))
        {
            let length = pieces[start..].iter().position(|piece| piece == "</div");
            pieces.drain(start..=start + length.expect("a closed help"));
        }
    }
    pieces
}

fn draws_as_the_original(name: &str) {
    let mut different = Vec::new();
    let cases = load(env!("CARGO_MANIFEST_DIR"), name);
    for (index, (case, original)) in cases.into_iter().zip(originals(name)).enumerate() {
        let scenario: Value = case.argument(0);
        let is_finished_menu = scenario["component"] == "ArchivedTaskContextMenu";
        // Every case that differs is named, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let mut page = VirtualDom::new_with_props(
                Shows,
                ShowsProps {
                    scenario: scenario.clone(),
                },
            );
            page.rebuild_in_place();
            let drawn = without_drag_help(pieces(&dioxus_ssr::render(&page)));
            // A finished task's menu keeps inside the window, and a test has none.
            let placed = |piece: String| match is_finished_menu {
                true => piece.replace("left:-200px;top:-300px", "left:100px;top:120px"),
                false => piece,
            };
            let drawn: Vec<String> = drawn.iter().map(|piece| placed(as_shown(piece))).collect();
            let original: Vec<String> = original.iter().map(|piece| as_shown(piece)).collect();
            assert_same(&original, &drawn);
        }));
        if is_same.is_err() {
            println!("{name} case {index}\n");
            different.push(index);
        }
    }
    assert!(different.is_empty(), "{name}: cases {different:?} differ");
}

/// The drawn parts of a page by their place, each as it was drawn last. One that is drawn again is another one.
fn drawn_parts(page: &VirtualDom) -> Vec<(ScopeId, VNode)> {
    let ids = (0..1_000).map(ScopeId);
    ids.filter_map(|id| Some((id, page.get_scope(id)?.try_root_node()?.clone())))
        .collect()
}

/// A drag draws a card again for its own place and not for what stands in it, as `board-drag-skips-card-content`
/// asks of the original.
#[test]
fn a_card_drawn_again_keeps_its_content() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "draw-cards");
    let scenario: Value = cases
        .get(1)
        .expect("the card of a working agent")
        .argument(0);
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { scenario });
    page.rebuild_in_place();
    page.render_immediate(&mut NoOpMutations);

    let has = |part: &VNode, name: &str| {
        let attributes = part.dynamic_attrs.iter().flat_map(|some| some.iter());
        attributes
            .into_iter()
            .any(|attribute| attribute.name == name)
    };
    let before = drawn_parts(&page);
    let (card, _) = before
        .iter()
        .find(|(_, part)| has(part, "data-task-id"))
        .expect("the card")
        .clone();
    page.mark_dirty(card);
    page.render_immediate(&mut NoOpMutations);
    let after = drawn_parts(&page);
    assert_eq!(before.len(), after.len());
    let again: Vec<ScopeId> = before
        .iter()
        .zip(&after)
        .filter(|(old, new)| old != new)
        .map(|(old, _)| old.0)
        .collect();
    assert_eq!(again, [card]);
}

/// The example pages are what a person looks at, and a page whose data no longer reads shows nothing.
#[test]
fn the_example_pages_draw_their_cards() {
    for name in [
        "board",
        "session-states",
        "board-workflow",
        "activity-overlay",
    ] {
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("examples/pages/{name}.json"));
        let data = fs::read_to_string(file).expect("the data of a page");
        let mut scenario: Value = serde_json::from_str(&data).expect("the data of a page");
        let count = |name: &str| scenario["board"][name].as_array().expect("its tasks").len();
        let tasks = count("tasks") + count("archivedTasks");
        scenario["component"] = Value::from("KanbanBoard");
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { scenario });
        page.rebuild_in_place();
        let cards = dioxus_ssr::render(&page).matches("data-task-id=").count();
        assert_eq!(cards, tasks, "{name}");
    }
}

#[test]
fn a_card_draws_as_in_the_original() {
    draws_as_the_original("draw-cards");
}

/// The start already names a model, and the card would otherwise show an agent that runs at 0%.
#[test]
fn a_card_says_that_its_agent_starts_while_its_shell_is_slow() {
    draws_as_the_original("newer/draw-slow-starts");
}

#[test]
fn the_parts_of_a_card_draw_as_in_the_original() {
    draws_as_the_original("draw-card-parts");
}

#[test]
fn a_lane_draws_as_in_the_original() {
    draws_as_the_original("draw-lanes");
}

#[test]
fn a_board_draws_as_in_the_original() {
    draws_as_the_original("draw-boards");
}

#[test]
fn the_toolbar_draws_as_in_the_original() {
    draws_as_the_original("draw-toolbars");
}

#[test]
fn a_menu_draws_as_in_the_original() {
    draws_as_the_original("draw-menus");
}

/// As the desktop app draws it after 0.74.0.
#[test]
fn the_menu_of_a_task_draws_as_in_the_newer_original() {
    draws_as_the_original("newer/draw-task-menus");
}

/// Its own Done is not offered, because Archive is the row for it. Another board's is.
#[test]
fn the_menu_of_a_task_offers_the_columns_of_its_board_and_each_other_board() {
    draws_as_the_original("newer/draw-task-menus-of-boards");
}

#[test]
fn the_activity_panel_draws_as_in_the_original() {
    draws_as_the_original("draw-debug");
}
