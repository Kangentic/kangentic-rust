use kangentic_port_fixtures::Case;
use kangentic_ui_helpers_board::format_session::*;

use crate::check;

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
    check("format-span-compact", |case| format_span_compact(number(case)));
    check("format-call-duration", |case| format_call_duration(number(case)));
    check("format-cost", |case| format_cost(number(case)));
}
