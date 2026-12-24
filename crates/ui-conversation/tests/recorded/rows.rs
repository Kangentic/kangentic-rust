use indexmap::IndexSet;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{ConversationSessionMeta, TaskReportRouteColumn, TranscriptEntry};
use kangentic_ui_conversation::conversation::display_rows::*;
use kangentic_ui_conversation::conversation::entry::Entry;
use kangentic_ui_conversation::conversation::route_slice::*;
use kangentic_ui_conversation::conversation::scrollbar_math::*;
use kangentic_ui_conversation::conversation::settle_scroll::*;
use kangentic_ui_conversation::conversation::tui_anchor::match_tui_viewport_to_row;
use kangentic_ui_hooks::datetime::LocalTime;
use serde_json::{Value, json};

use crate::{check, entries};

#[test]
fn keeps_the_rows_that_did_not_change() {
    check("display-rows", |case| {
        let pool = entries(case, 0);
        let steps: Vec<Vec<usize>> = case.argument(1);
        let mut previous = DisplayRows::default();
        let place = |entry: &Entry| pool.iter().position(|known| known == entry);
        let answers: Vec<Value> = steps
            .into_iter()
            .map(|step| {
                let step: Vec<Entry> = step.into_iter().map(|index| pool[index].clone()).collect();
                let rows = reconcile_display_rows(&previous, &step);
                let shown = rows.iter().map(|row| {
                    let kept = previous.iter().position(|known| known == row);
                    json!({
                        "uuid": row.uuid,
                        "kept": kept.map_or(json!(-1), |kept| json!(kept)),
                        "entry": place(&row.entry),
                        "results": row.results.by_use_id(),
                        "estimatedHeight": row.estimated_height,
                        "searchText": row.search_text(),
                        "searchSegments": row.search().segments,
                        "signature": row.signature,
                    })
                });
                let answer = json!({ "sameList": rows == previous, "rows": shown.collect::<Vec<_>>() });
                previous = rows;
                answer
            })
            .collect();
        case.assert_returns(&answers);
    });
}

#[test]
fn tells_a_slash_command() {
    check("is-slash-command-row", |case| {
        let entry = TranscriptEntry::User {
            uuid: "u".to_owned(),
            ts: 1.into(),
            ts_precision: None,
            text: case.argument(0),
            origin: None,
            interrupt: None,
        };
        case.assert_returns(&is_slash_command_row(&entry));
    });
}

#[test]
fn tells_who_speaks() {
    check("speaker-group", |case| {
        case.assert_returns(&speaker_group(&case.argument(0)).as_str());
    });
}

fn local_time(now: &str, zone: &str) -> LocalTime {
    let now: Timestamp = now.parse().unwrap();
    LocalTime {
        now: now.as_millisecond() as f64,
        zone: TimeZone::get(zone).unwrap(),
        locale: Locale::En,
    }
}

fn check_slice(case: &Case, time: &LocalTime) {
    let turns = entries(case, 0);
    let route: Vec<TaskReportRouteColumn> = case.argument(1);
    let isolated: Option<IndexSet<String>> = case.argument(3);
    let slice = slice_conversation_by_route(
        &turns,
        &route,
        &case.argument::<String>(2),
        &isolated.unwrap_or_default(),
        case.argument(4),
        time,
    );
    let shown = slice.entries.iter().map(|entry| {
        let place = turns.iter().position(|known| known == entry);
        place.map_or_else(|| json!(**entry), |place| json!(place))
    });
    let first_of = |stay: &TaskReportRouteColumn| {
        let visits = stay.visits.iter();
        visits
            .map(|visit| first_entry_of_stay(&slice, &stay.swimlane_id, &visit.started_at))
            .collect::<Vec<_>>()
    };
    case.assert_returns(&json!({
        "entries": shown.collect::<Vec<_>>(),
        "dividerColumns": slice.divider_columns,
        "isolatedDividers": slice.isolated_dividers,
        "firstOfStays": route.iter().map(first_of).collect::<Vec<_>>(),
    }));
}

#[test]
fn cuts_a_conversation_by_column() {
    let time = local_time("2026-10-21T10:00:00Z", "UTC");
    check("slice-by-route", |case| check_slice(case, &time));
    let time = local_time("2026-01-01T01:00:00Z", "Asia/Kolkata");
    check("slice-by-route-kolkata", |case| check_slice(case, &time));
}

#[test]
fn knows_when_the_task_was_in_a_column() {
    let time = local_time("2026-10-21T10:00:00Z", "UTC");
    check("column-time-ranges", |case| {
        let route: Vec<TaskReportRouteColumn> = case.argument(0);
        let ranges = column_time_ranges(&route, &case.argument::<String>(1), &time);
        let shown = ranges.iter().map(|range| {
            let end = if range.end.is_finite() {
                json!(range.end)
            } else {
                json!("Infinity")
            };
            json!({ "start": range.start, "end": end })
        });
        case.assert_returns(&shown.collect::<Vec<_>>());
    });
}

#[test]
fn names_the_isolated_columns() {
    check("isolated-swimlane-ids", |case| {
        let ids: Vec<Option<String>> = case.argument(0);
        let sessions: Vec<ConversationSessionMeta> = ids
            .into_iter()
            .map(|id| {
                serde_json::from_value(json!({
                    "sessionId": "s", "agentName": "claude", "startedAt": "", "exitedAt": null,
                    "isolatedSwimlaneId": id, "status": "running",
                }))
                .unwrap()
            })
            .collect();
        let key = isolated_swimlane_ids_key(&sessions);
        case.assert_returns(&json!([key, isolated_swimlane_ids_from_key(&key)]));
    });
}

#[test]
fn knows_the_end() {
    check("is-scrolled-to-bottom", |case| {
        let geometry: Value = case.argument(0);
        let number = |name: &str| geometry[name].as_f64().unwrap();
        let geometry = ScrollGeometry {
            scroll_top: number("scrollTop"),
            scroll_height: number("scrollHeight"),
            client_height: number("clientHeight"),
        };
        case.assert_returns(&is_scrolled_to_bottom(geometry, case.argument(1)));
    });
}

#[test]
fn places_the_thumb_and_reads_it_back() {
    check("thumb-geometry", |case| {
        let (total, viewport, rail) = (case.argument(1), case.argument(2), case.argument(3));
        let thumb = compute_thumb_geometry(case.argument(0), total, viewport, rail);
        let back = thumb_position_to_offset(thumb, total, viewport, rail);
        case.assert_returns(&json!({ "thumb": thumb, "back": back }));
    });
}

const ROWS: [MeasuredRow; 4] = [
    row(0, 10.0, 100.0),
    row(1, 110.0, 50.0),
    row(2, 160.0, 0.0),
    row(3, 160.0, 240.0),
];

const fn row(index: usize, start: f64, size: f64) -> MeasuredRow {
    MeasuredRow { index, start, size }
}

fn item_at(index: usize) -> Option<MeasuredRow> {
    ROWS.get(index).copied()
}

#[test]
fn goes_between_pixels_and_the_transcript() {
    check("logical-at-offset", |case| {
        let logical: Vec<f64> = case.argument(1);
        let item_for = |offset: f64| ROWS.iter().rfind(|row| row.start <= offset).copied();
        let at = logical_at_offset(case.argument(0), &logical, item_at, item_for, 2600.0);
        case.assert_returns(&at);
    });
    check("offset-at-logical", |case| {
        let logical: Vec<f64> = case.argument(1);
        let rows = LoadedRows {
            row_logical: &logical,
            logical_end: 2600.0,
            start_loaded: case.argument(2),
            end_loaded: case.argument(3),
            max_offset: case.argument(4),
        };
        case.assert_returns(&offset_at_logical(case.argument(0), rows, item_at));
    });
}

#[test]
fn scrolls_a_row_into_view() {
    check("settle-scroll-top", |case| {
        let align = match case.argument::<String>(0).as_str() {
            "center" => SettleAlign::Center,
            _ => SettleAlign::Start,
        };
        let index = case.argument(1);
        let heights: Vec<f64> = case.argument(2);
        let height = |index: usize| heights.get(index).copied();
        let measured: Option<Value> = case.argument(3);
        let measured = measured.map(|row| MeasuredRow {
            index,
            start: row["start"].as_f64().unwrap(),
            size: row["size"].as_f64().unwrap(),
        });
        case.assert_returns(&json!([
            estimated_offset_for_index(height, index),
            compute_settle_scroll_top(align, index, height, measured, case.argument(4)),
        ]));
    });
}

#[test]
fn finds_the_turn_the_terminal_shows() {
    check("match-tui-viewport", |case| {
        let lines: Vec<String> = case.argument(0);
        let rows = reconcile_display_rows(&DisplayRows::default(), &entries(case, 1));
        case.assert_returns(&match_tui_viewport_to_row(&lines, &rows));
    });
}
