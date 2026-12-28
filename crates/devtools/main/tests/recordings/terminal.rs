use kangentic_agent_common::Platform;
use kangentic_devtools::terminal::composed_width::{composed_matches_pty, measure_composed_cols};
use kangentic_devtools::terminal::trace::{
    TerminalTraceEvent, format_terminal_trace_line, terminal_trace_file_path,
};

use crate::load;

#[test]
fn measures_the_width_an_agent_draws_at() {
    for case in load("measure-composed-cols") {
        let reference: Option<f64> = case.argument(1);
        case.assert_returns(&measure_composed_cols(
            &case.argument::<String>(0),
            reference,
        ));
    }
}

#[test]
fn compares_the_width_with_the_terminal() {
    for case in load("composed-matches-pty") {
        case.assert_returns(&composed_matches_pty(case.argument(0), case.argument(1)));
    }
}

#[test]
fn writes_the_trace_as_the_original_does() {
    for case in load("terminal-trace-line") {
        case.assert_returns(&format_terminal_trace_line(
            &case.argument::<TerminalTraceEvent>(0),
        ));
    }
    for (fixture, platform) in [
        ("terminal-trace-path-windows", Platform::Windows),
        ("terminal-trace-path-linux", Platform::Linux),
    ] {
        for case in load(fixture) {
            case.assert_returns(&terminal_trace_file_path(
                &case.argument::<String>(0),
                platform,
            ));
        }
    }
}
