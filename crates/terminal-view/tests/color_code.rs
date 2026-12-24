//! Colors in OSC codes, against what the original reads and answers.

use kangentic_port_fixtures::load;
use kangentic_terminal_view::model::color_code::{parse, report};

#[test]
fn reads_the_same_colors() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "parse-color") {
        case.assert_returns(&parse(&case.argument::<String>(0)));
    }
}

#[test]
fn reports_a_color_the_same_way() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "report-color") {
        case.assert_returns(&report(case.argument(0)));
    }
}
