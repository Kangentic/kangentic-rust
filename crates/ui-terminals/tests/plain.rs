//! The plain functions beside what the original answers. `fixtures/record.ts` has the inputs.

#![expect(
    clippy::expect_used,
    reason = "a recorded value the port cannot read has to fail the test"
)]

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::PerToolStat;
use kangentic_ui_common::data_table::SortDirection;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_terminals::by_tool_table::{SortKey, SortState, format_tool_duration, sorted_rows};
use kangentic_ui_terminals::context_bar_fold::{
    ContextBarFoldId, ContextBarFoldInput, ContextBarFoldItem, resolve_context_bar_fold,
};
use kangentic_ui_terminals::rate_limit_meter::{format_reset_moment, format_reset_time};
use serde::Deserialize;

/// `NOW` of `fixtures/record/scenarios.ts`
const NOW: f64 = 1_767_355_200_000.0;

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
    let time = LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    for case in cases("reset-time") {
        case.assert_returns(&format_reset_time(case.argument(0), &time));
    }
    for case in cases("reset-moment") {
        case.assert_returns(&format_reset_moment(case.argument(0), case.argument(1)));
    }
}
