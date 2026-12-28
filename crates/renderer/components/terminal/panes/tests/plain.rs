//! The plain functions beside what the original answers. `fixtures/record.ts` has the inputs.

#![expect(
    clippy::expect_used,
    reason = "a recorded value the port cannot read has to fail the test"
)]

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{MonitorSessionRow, MonitorView, PerToolStat, SerializedWorkspace};
use kangentic_ui_board::activity_line::{ActivityLineMark, ActivityLineTone, activity_line};
use kangentic_ui_common::data_table::SortDirection;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_terminal::by_tool_table::{SortKey, SortState, format_tool_duration, sorted_rows};
use kangentic_ui_terminal::context_bar_fold::{
    ContextBarFoldId, ContextBarFoldInput, ContextBarFoldItem, resolve_context_bar_fold,
};
use kangentic_ui_terminal::monitor_view_model::{
    MonitorGroup, MonitorRenderUnit, MonitorRow, apply_project_scope, bucket_of, filter_rows,
    group_rows, is_live_bucket, monitor_activity_mark, monitor_activity_sort_value,
    monitor_line_input, monitor_slot_kind, needs_user, sort_rows, summarize, to_render_units,
};
use kangentic_ui_terminal::monitor_workspace_restore::{
    MonitorWorkspaceRestoreInput, plan_monitor_workspace_restore, should_persist_monitor_workspace,
};
use kangentic_ui_terminal::rate_limit_meter::{format_reset_moment, format_reset_time};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// `NOW` of `fixtures/record/scenarios.ts`
const NOW: f64 = 1_767_355_200_000.0;

fn time() -> LocalTime {
    LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    }
}

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[derive(Deserialize)]
struct Item {
    id: String,
    width: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Widths {
    available: f64,
    fixed_width: f64,
    items: Vec<Item>,
    more_width: f64,
    #[serde(default)]
    meter_comfort: BTreeMap<String, f64>,
}

fn fold_id(name: &str) -> ContextBarFoldId {
    ContextBarFoldId::from_name(name).expect("a pill that folds")
}

#[test]
fn a_bar_folds_the_pills_the_original_folds() {
    for case in cases("context-bar-fold") {
        let widths: Widths = case.argument(0);
        let comfort = widths.meter_comfort.iter();
        let folded = resolve_context_bar_fold(&ContextBarFoldInput {
            available: widths.available,
            fixed_width: widths.fixed_width,
            items: widths
                .items
                .iter()
                .map(|item| ContextBarFoldItem {
                    id: fold_id(&item.id),
                    width: item.width,
                })
                .collect(),
            more_width: widths.more_width,
            meter_comfort: comfort.map(|(id, width)| (fold_id(id), *width)).collect(),
        });
        let mut folded: Vec<&str> = folded.into_iter().map(ContextBarFoldId::as_str).collect();
        folded.sort_unstable();
        case.assert_returns(&folded);
    }
}

#[test]
fn the_run_time_of_a_tool_reads_as_in_the_original() {
    for case in cases("tool-duration") {
        case.assert_returns(&format_tool_duration(case.argument(0)));
    }
}

#[test]
fn the_tools_sort_as_in_the_original() {
    let keys = [
        SortKey::Tool,
        SortKey::Calls,
        SortKey::Time,
        SortKey::Avg,
        SortKey::Tokens,
        SortKey::Cost,
        SortKey::InputTokens,
        SortKey::OutputTokens,
    ];
    for case in cases("tool-order") {
        let rows: Vec<PerToolStat> = case.argument(0);
        let key: String = case.argument(1);
        let direction: String = case.argument(2);
        let sort = SortState {
            key: keys
                .into_iter()
                .find(|each| each.as_str() == key)
                .expect("a column"),
            direction: if direction == "asc" {
                SortDirection::Asc
            } else {
                SortDirection::Desc
            },
        };
        let sorted = sorted_rows(&rows, sort);
        let names: Vec<&str> = sorted.iter().map(|row| row.tool_name.as_str()).collect();
        case.assert_returns(&names);
    }
}

#[test]
fn a_usage_window_says_when_it_starts_over() {
    let time = time();
    for case in cases("reset-time") {
        case.assert_returns(&format_reset_time(case.argument(0), &time));
    }
    for case in cases("reset-moment") {
        case.assert_returns(&format_reset_moment(case.argument(0), case.argument(1)));
    }
}

#[test]
fn a_row_of_the_monitor_is_in_the_state_the_original_gives_it() {
    for case in cases("monitor-row") {
        let row: MonitorSessionRow = case.argument(0);
        let bucket = bucket_of(&row);
        let mark = |needs_you| monitor_activity_mark(&row, needs_you).as_str();
        let slot =
            |shows_trail, has_trail| monitor_slot_kind(&row, shows_trail, has_trail).as_str();
        let line = activity_line(
            &monitor_line_input(&row, case.argument(1), case.argument(2)),
            &time(),
        );
        case.assert_returns(&json!({
            "bucket": bucket,
            "isLive": is_live_bucket(bucket),
            "marks": [mark(false), mark(true)],
            // The trail as lines, the latest message, and the description.
            "slots": [
                slot(true, false), slot(true, true), slot(true, false), slot(true, true),
                slot(false, false), slot(false, true),
            ],
            "sortValue": monitor_activity_sort_value(&row),
            "needsUser": needs_user(&row),
            "line": {
                "state": line.state.as_str(),
                "tone": match line.tone {
                    ActivityLineTone::Attention => "attention",
                    ActivityLineTone::Working => "working",
                    ActivityLineTone::Faint => "faint",
                },
                "text": line.text,
                "tipText": line.tip_text,
                "waitSince": line.wait_since,
                "mark": match line.mark {
                    ActivityLineMark::Finished => "finished",
                    ActivityLineMark::Mark(mark) => mark.as_str(),
                },
            },
        }));
    }
}

fn ids(rows: &[MonitorRow]) -> Vec<&str> {
    rows.iter().map(|row| row.session_id.as_str()).collect()
}

/// The view a new app has, with some of its parts changed.
fn view(changes: Map<String, Value>) -> MonitorView {
    let start = kangentic_shared_types::AppConfig::default().monitor;
    let mut view = serde_json::to_value(start).expect("the view as JSON");
    view.as_object_mut().expect("an object").extend(changes);
    serde_json::from_value(view).expect("a view")
}

#[test]
fn the_monitor_filters_sorts_and_groups_as_the_original() {
    for case in cases("monitor-lines") {
        let rows: Vec<MonitorRow> = case.argument(0);
        let view = view(case.argument(1));
        let left = filter_rows(&rows, &view);
        let groups = group_rows(&sort_rows(&left, &view.sort), &view.group_by);
        let scope = apply_project_scope(&rows, &view.project_filter);
        let summary = summarize(&scope);
        let units = to_render_units(&groups, case.argument(2));
        let group = |group: &MonitorGroup| {
            json!({
                "key": group.key, "label": group.label.text(), "rows": ids(&group.rows),
            })
        };
        let unit = |unit: &MonitorRenderUnit| match unit {
            MonitorRenderUnit::Header { key, label, count } => {
                json!({ "key": key, "label": label.text(), "count": count })
            }
            MonitorRenderUnit::Row { key, rows } => json!({ "key": key, "rows": ids(rows) }),
        };
        case.assert_returns(&json!({
            "left": ids(&left),
            "scope": ids(&scope),
            "summary": {
                "counts": {
                    "needs-you": summary.needs_you,
                    "working": summary.working,
                    "idle": summary.idle,
                    "finished": summary.finished,
                },
                "projectCount": summary.project_count,
                "oldestNeedsYouSince": summary.oldest_needs_you_since,
                "workingProjectCount": summary.working_project_count,
                "lastActiveAt": summary.last_active_at,
            },
            "groups": groups.iter().map(group).collect::<Vec<_>>(),
            "units": units.iter().map(unit).collect::<Vec<_>>(),
        }));
    }
}

#[test]
fn a_filter_keeps_the_rows_themselves() {
    let case = cases("monitor-lines").remove(0);
    let rows: Vec<MonitorRow> = case.argument(0);
    let left = filter_rows(&rows, &view(Map::new()));
    // Two of these are equal only when they are the same one.
    assert!(left == rows);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Restore {
    workspace: Option<SerializedWorkspace>,
    owned_elsewhere: Vec<String>,
    board_task_ids: Vec<String>,
    live_task_ids: Vec<String>,
}

#[test]
fn the_monitor_takes_back_the_windows_the_original_takes_back() {
    for case in cases("monitor-restore") {
        let restore: Restore = case.argument(0);
        let plan = plan_monitor_workspace_restore(MonitorWorkspaceRestoreInput {
            workspace: restore.workspace.as_ref(),
            owned_elsewhere: &restore.owned_elsewhere,
            board_task_ids: &restore.board_task_ids,
            live_task_ids: &restore.live_task_ids,
        });
        let mut restorable: Vec<&String> = plan.restorable.iter().collect();
        restorable.sort_unstable();
        case.assert_returns(&json!({ "restorable": restorable, "skipped": plan.skipped }));
    }
    // `shouldPersistMonitorWorkspace` of tests/unit/monitor-workspace-restore.test.ts
    assert!(should_persist_monitor_workspace(1, false));
    assert!(!should_persist_monitor_workspace(0, false));
    assert!(should_persist_monitor_workspace(0, true));
}
