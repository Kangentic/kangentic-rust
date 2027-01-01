use kangentic_port_fixtures::Case;
use kangentic_shared_domain::agent::ModelDisplayGroup;
use kangentic_shared_types::{ModelAliasOption, Number};
use kangentic_ui_utils_board::format::format_session::*;
use kangentic_ui_utils_board::format::format_tokens::*;
use serde_json::Value;

use crate::{cases, check};
use indexmap::IndexMap;

/// The first argument. JSON has no NaN or infinity, and a recording says which it was beside `$js`.
fn number(case: &Case) -> f64 {
    match case.raw_argument(0).and_then(|value| value.get("value")) {
        Some(text) => text.as_str().unwrap().parse().unwrap(),
        None => case.argument(0),
    }
}

#[test]
fn durations_and_costs() {
    check("format-duration", |case| format_duration(number(case)));
    check("format-coarse-duration", |case| {
        format_coarse_duration(number(case))
    });
    check("format-span", |case| format_span(number(case)));
    check("format-span-compact", |case| {
        format_span_compact(number(case))
    });
    check("format-call-duration", |case| {
        format_call_duration(number(case))
    });
    check("format-cost", |case| format_cost(number(case)));
}

fn group(case: &Case) -> ModelDisplayGroup {
    let row: Value = case.argument(0);
    ModelDisplayGroup {
        primary_id: row["primaryId"].as_str().unwrap().to_owned(),
        one_million_id: row["oneMillionId"].as_str().map(str::to_owned),
        primary_is_one_million: row["primaryIsOneMillion"].as_bool().unwrap(),
        pinned_build_ids: Vec::new(),
        is_superseded: false,
    }
}

#[test]
fn token_counts() {
    check("format-token-count", |case| {
        format_token_count(number(case))
    });
    check("format-context-window", |case| {
        format_context_window(number(case))
    });
    check("context-percent", |case| {
        let (size, used, percentage) = (case.argument(0), case.argument(1), case.argument(2));
        (
            Number::new(context_window_display_percent(size, used, percentage)),
            is_context_window_over_budget(size, used),
        )
    });
}

#[test]
fn model_names() {
    let data = &cases("model-names")[0];
    let names: DisplayNames = data.argument(0);
    let aliases: Vec<ModelAliasOption> = data.argument(1);
    let windows: IndexMap<String, Number> = data.argument(2);
    check("model-context-badge", |case| {
        model_context_badge_label(&group(case), &windows)
    });
    check("model-row-label", |case| {
        model_row_label(&case.argument::<String>(0), &names)
    });
    check("alias-row-view", |case| {
        alias_row_view(&case.argument(0), &aliases, &names)
    });
    check("model-headings", |_| {
        [
            model_alias_group_heading(),
            model_version_section_label(true),
            model_version_section_label(false),
        ]
    });
    check("offered-ids-by-name", |case| {
        let ids = build_offered_ids_by_display_name(&case.argument::<Vec<String>>(0), &names);
        let mut lines: Vec<String> = ids
            .iter()
            .map(|(name, id)| format!("{name}: {id}"))
            .collect();
        lines.sort();
        lines
    });
    check("model-alias-title", |case| {
        model_alias_title(&case.argument::<String>(0), &aliases, &names)
    });
}
