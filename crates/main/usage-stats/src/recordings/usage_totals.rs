//! The usage totals.

use crate::{compute_period_cutoff, leg_deltas, merge_tool_breakdowns, sum_tool_result_tokens};
use jiff::tz::TimeZone;

use super::load;

#[test]
fn period_cutoff() {
    for zone in [
        "utc",
        "new-york",
        "kolkata",
        "lord-howe",
        "santiago",
        "kathmandu",
    ] {
        for case in load(&format!("period-cutoff-{zone}")) {
            let time_zone = TimeZone::get(&case.argument::<String>(0)).unwrap();
            case.assert_returns(&compute_period_cutoff(
                case.argument(2),
                case.argument(1),
                &time_zone,
            ));
        }
    }
}

#[test]
fn each_run_costs_what_it_added() {
    for case in load("leg-deltas") {
        case.assert_returns(&leg_deltas(&case.argument::<Vec<_>>(0)));
    }
}

#[test]
fn tool_breakdowns() {
    for case in load("merge-tool-breakdowns") {
        case.assert_returns(&merge_tool_breakdowns(&case.argument::<Vec<_>>(0)));
    }
}

#[test]
fn tool_result_tokens() {
    for case in load("sum-tool-result-tokens") {
        case.assert_returns(&sum_tool_result_tokens(&case.argument::<Vec<_>>(0)));
    }
}
