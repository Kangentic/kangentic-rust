//! How long a spinner is held back, on a clock the test moves.

use kangentic_ui_app::frame::spinner_wait::{SPINNER_STREAK_GAP_MS, SPINNER_WAIT_MS, SpinnerWaits};
use serde_json::{Value, json};

use crate::cases;
use crate::page::{number, step_name};

#[test]
fn holds_a_spinner_back() {
    for case in cases("spinner-waits") {
        let waits = SpinnerWaits::default();
        let steps: Vec<Value> = case.argument(0);
        let run = |step: &Value| {
            let now = number(&step[1]);
            match step_name(step) {
                "begin" => return waits.begin(now),
                "end" => waits.end(now),
                _ => {}
            }
            waits.remaining_ms(now)
        };
        case.assert_returns(&steps.iter().map(run).collect::<Vec<_>>());
    }
}

#[test]
fn waits_as_long_as_the_original() {
    for case in cases("spinner-constants") {
        case.assert_returns(&json!({
            "spinnerWaitMs": SPINNER_WAIT_MS,
            "spinnerStreakGapMs": SPINNER_STREAK_GAP_MS,
        }));
    }
}
