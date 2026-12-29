//! The plain functions beside what the original answers. `fixtures/record.ts` has the inputs.

use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot, ColumnWidth, Number, SessionDisplayState,
    SessionStatus, SuspendedBy,
};
use kangentic_ui_board::activity_debug_overlay::{
    compute_grid_layout, format_hhmmss, format_pty_age, format_signal_age, reasons_equal,
    snapshots_content_equal, trigger_explanation,
};
use kangentic_ui_board::activity_line::{
    ActivityLineInput, ActivityLineMark, ActivityLineTone, activity_line, activity_line_mark_class,
    activity_line_sort_value, activity_line_text_class, is_live_line,
};
use kangentic_ui_board::activity_reason_text::format_activity_reason_text;
use kangentic_ui_board::activity_timeline::pick_watchdog;
use kangentic_ui_board::agent_wait::{
    AgentWaitKind, CardTitleMark, agent_activity_mark, agent_wait_kind, card_title_mark,
    is_stall_flagged, is_stopped_reason, title_row_mark, wait_mark_for_reason,
};
use kangentic_ui_board::context_menu_placement::place_context_menu;
use kangentic_ui_board::lane_widths::{
    LaneShape, lane_flex_style, lane_shape, lane_shapes_key, lane_width_range,
};
use kangentic_ui_board::resting_transform::RESTING_TRANSFORM;
use kangentic_ui_board::toolbar_collapse::{
    BACKLOG_TOOLBAR_COLLAPSE, TOOLBAR_COLLAPSE, TOOLBAR_ROW_CLASS, TOOLBAR_SEARCH_ROOM_PX,
    ToolbarCollapseClasses, choose_collapse_step, collapse_step_attributes,
};
use kangentic_ui_board::workflow_links_geometry::{link_paths, link_ports};
use kangentic_ui_common::pr_link::pr_host_mark_id;
use kangentic_ui_common::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_hooks::datetime::LocalTime;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const NOW: f64 = 1_767_355_200_000.0;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn time() -> LocalTime {
    LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    }
}

/// An argument that may be `undefined`, which a recording marks in its own way.
fn optional<T: serde::de::DeserializeOwned>(case: &Case, index: usize) -> Option<T> {
    read(case.raw_argument(index).cloned().unwrap_or(Value::Null))
}

#[expect(
    clippy::expect_used,
    reason = "a recorded value the port cannot read has to fail the test"
)]
fn read<T: serde::de::DeserializeOwned>(value: Value) -> Option<T> {
    if value.get("$js").is_some() {
        return None;
    }
    serde_json::from_value(value).expect("a value the port reads")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    status: SessionStatus,
    #[serde(default)]
    activity: Value,
    #[serde(default)]
    reason: Value,
    #[serde(default)]
    suspended_by: Value,
    #[serde(default)]
    exited_at: Value,
    is_command_terminal: bool,
    reason_started_at: Option<f64>,
    reason_settled: bool,
}

#[test]
fn a_line_says_what_the_session_does() {
    for case in cases("activity-line") {
        let line: Line = case.argument(0);
        let input = ActivityLineInput {
            status: line.status,
            activity: read::<ActivityState>(line.activity),
            reason: read::<ActivityReason>(line.reason),
            suspended_by: read::<SuspendedBy>(line.suspended_by),
            exited_at: read(line.exited_at),
            is_command_terminal: line.is_command_terminal,
            reason_started_at: line.reason_started_at,
            reason_settled: line.reason_settled,
        };
        let shown = activity_line(&input, &time());
        let tone = match shown.tone {
            ActivityLineTone::Attention => "attention",
            ActivityLineTone::Working => "working",
            ActivityLineTone::Faint => "faint",
        };
        let mark = match shown.mark {
            ActivityLineMark::Finished => "finished",
            ActivityLineMark::Mark(mark) => mark.as_str(),
        };
        case.assert_returns(&json!({
            "state": shown.state.as_str(),
            "tone": tone,
            "mark": mark,
            "text": shown.text,
            "tipText": shown.tip_text,
            "waitSince": shown.wait_since,
            "textClass": activity_line_text_class(shown.tone),
            "markClass": activity_line_mark_class(shown.tone),
            "isLive": is_live_line(&shown),
            "sortValue": activity_line_sort_value(&input),
        }));
    }
}

#[test]
fn a_reason_reads_as_in_the_original() {
    for case in cases("activity-reason-text") {
        case.assert_returns(&format_activity_reason_text(&case.argument(0), &time()));
    }
}

#[test]
fn a_wait_has_its_kind_and_its_mark() {
    for case in cases("agent-wait") {
        let activity: Option<ActivityState> = optional(&case, 0);
        let reason: Option<ActivityReason> = optional(&case, 1);
        let kind = agent_wait_kind(activity, reason.as_ref()).map(|kind| match kind {
            AgentWaitKind::Question => "question",
            AgentWaitKind::Approval => "approval",
            AgentWaitKind::Unknown => "unknown",
        });
        let reason_mark = match &reason {
            Some(ActivityReason::Permission { wait_kind, .. }) => {
                Some(wait_mark_for_reason(wait_kind.as_ref()).as_str())
            }
            _ => None,
        };
        case.assert_returns(&json!({
            "kind": kind,
            "stopped": is_stopped_reason(reason.as_ref()),
            "mark": agent_activity_mark(activity, reason.as_ref()).as_str(),
            "reasonMark": reason_mark,
        }));
    }
}

#[test]
fn a_title_has_its_mark() {
    for case in cases("title-marks") {
        let state: SessionDisplayState = case.argument(0);
        let reason: Option<ActivityReason> = case.argument(1);
        let is_on: bool = case.argument(2);
        let row = title_row_mark(&state, reason.as_ref(), is_on);
        let session_mark = CardTitleMark {
            shown: row.is_idle,
            mark: row.mark,
            reason: reason.clone(),
        };
        let card = card_title_mark(&state, is_on, session_mark);
        let mut shown = Map::new();
        shown.insert("shown".to_owned(), json!(card.shown));
        shown.insert("mark".to_owned(), json!(card.mark.as_str()));
        if let Some(reason) = card.reason {
            shown.insert("reason".to_owned(), json!(reason));
        }
        case.assert_returns(&json!({
            "row": {
                "mark": row.mark.as_str(),
                "isThinking": row.is_thinking,
                "isIdle": row.is_idle,
                "toneClass": row.tone_class,
            },
            "stalled": is_stall_flagged(&state, is_on),
            "card": shown,
        }));
    }
}

#[test]
fn a_pull_request_has_the_mark_of_its_own_host() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pr-host-mark") {
        case.assert_returns(&pr_host_mark_id(&case.argument::<String>(0)));
    }
}

#[test]
fn a_menu_stays_in_the_window() {
    for case in cases("context-menu-placement") {
        let placement = place_context_menu(case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&placement);
    }
}

#[test]
fn a_column_has_its_shape_and_width() {
    for case in cases("lane-shape") {
        case.assert_returns(&lane_shape(case.argument(0)));
    }
    for case in cases("lane-flex-style") {
        let range = lane_width_range(case.argument::<ColumnWidth>(1));
        case.assert_returns(
            &json!({ "range": range, "style": lane_flex_style(case.argument(0), range) }),
        );
    }
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        shape: LaneShape,
    }
    for case in cases("lane-shapes-key") {
        let entries: Vec<Entry> = case.argument(0);
        case.assert_returns(&lane_shapes_key(
            entries.iter().map(|entry| (entry.id.as_str(), entry.shape)),
        ));
    }
}

#[test]
fn a_resting_card_is_spelled_as_the_drag_does() {
    for case in cases("resting-transform") {
        case.assert_returns(&RESTING_TRANSFORM);
    }
}

#[test]
fn the_toolbar_gives_way_step_by_step() {
    for case in cases("choose-collapse-step") {
        let room: Option<f64> = case.argument(2);
        case.assert_returns(&choose_collapse_step(
            &case.argument::<Vec<f64>>(0),
            case.argument(1),
            room.unwrap_or(TOOLBAR_SEARCH_ROOM_PX),
        ));
    }
    for case in cases("collapse-step-attributes") {
        let attributes = collapse_step_attributes(case.argument(0));
        let shown = attributes
            .into_iter()
            .filter_map(|(name, value)| Some((name.to_owned(), Value::String(value?))));
        case.assert_returns(&Map::from_iter(shown));
    }
}

fn control(classes: ToolbarControlCollapse) -> Value {
    let mut shown = json!({ "button": classes.button, "label": classes.label });
    if let Some(with_count) = classes.button_with_count {
        shown["buttonWithCount"] = json!(with_count);
    }
    shown
}

fn classes(classes: ToolbarCollapseClasses) -> Value {
    json!({
        "filterControl": control(classes.filter_control),
        "viewSwitcherLabel": classes.view_switcher_label,
        "viewSwitcherIcon": classes.view_switcher_icon,
        "viewSwitcherSpacing": classes.view_switcher_spacing,
        "primaryAction": control(classes.primary_action),
        "commandTerminalControl": control(classes.command_terminal_control),
        "promptsChevron": classes.prompts_chevron,
        "divider": classes.divider,
    })
}

#[test]
fn the_toolbar_has_the_classes_of_the_original() {
    for case in cases("toolbar-classes") {
        case.assert_returns(&json!({
            "row": TOOLBAR_ROW_CLASS,
            "room": TOOLBAR_SEARCH_ROOM_PX,
            "board": classes(TOOLBAR_COLLAPSE),
            "backlog": classes(BACKLOG_TOOLBAR_COLLAPSE),
        }));
    }
}

#[test]
fn the_debug_panel_lays_out_and_compares_as_the_original() {
    for case in cases("grid-layout") {
        let layout = compute_grid_layout(case.argument(0));
        case.assert_returns(&json!({ "cols": layout.cols, "widthPx": layout.width_px }));
    }
    for case in cases("reasons-equal") {
        let (first, second): (ActivityReason, ActivityReason) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&reasons_equal(&first, &second));
    }
    for case in cases("snapshots-equal") {
        let first: ActivityStatsSnapshot = case.argument(0);
        case.assert_returns(&snapshots_content_equal(&first, &case.argument(1)));
    }
}

#[test]
fn the_debug_panel_says_what_the_original_says() {
    for case in cases("trigger-explanation") {
        let trigger: String = case.argument(0);
        case.assert_returns(&trigger_explanation(&trigger, case.argument(1)));
    }
    for case in cases("signal-age") {
        let age: Option<Number> = case.argument(0);
        case.assert_returns(&[format_signal_age(age), format_pty_age(age)]);
    }
    for case in cases("clock") {
        let zone = TimeZone::get("America/New_York").expect("a known zone");
        case.assert_returns(&format_hhmmss(case.argument(0), zone));
    }
    for case in cases("watchdog") {
        let pick = pick_watchdog(&case.argument(0));
        case.assert_returns(&pick.map(
            |pick| json!({ "thresholdMs": Number::from(pick.threshold_ms), "shortLabel": pick.short_label }),
        ));
    }
}

#[test]
fn a_line_runs_from_port_to_port() {
    for case in cases("link-paths") {
        case.assert_returns(&link_paths(&case.argument::<Vec<_>>(0), case.argument(1)));
    }
    for case in cases("link-ports") {
        case.assert_returns(&link_ports(&case.argument::<Vec<_>>(0)));
    }
}
