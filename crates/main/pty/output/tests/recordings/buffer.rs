use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;

use kangentic_pty_output::buffer::backpressure::{
    self, BackpressureController, BackpressureLimits, PauseResume,
};
use kangentic_pty_output::buffer::mode_reset::{
    TerminalCursor, TerminalModeReset, build_terminal_mode_reset,
};
use kangentic_pty_output::buffer::output_peek::{
    PEEK_LINE_COUNT, collect_peek_lines, extract_peek_lines,
};
use kangentic_pty_output::buffer::spawn_handoff::{
    find_spawn_handoff_clear, has_printable_output, spawn_clear_shape_of, strip_ansi_sequences,
    strip_designation_escapes,
};
use serde_json::{Value, json};

use crate::each_case;

/// What each session's terminal does when it is paused or resumed.
#[derive(Default)]
struct Programs {
    behavior: HashMap<String, String>,
    calls: Vec<String>,
}

impl Programs {
    fn act(&mut self, action: &str, session_id: &str) -> bool {
        let behavior = self
            .behavior
            .get(session_id)
            .map_or("works", String::as_str);
        if behavior != "gone" {
            self.calls.push(format!("{action} {session_id}"));
        }
        behavior == "works"
    }
}

impl PauseResume for Programs {
    fn pause(&mut self, session_id: &str) -> bool {
        self.act("pause", session_id)
    }

    fn resume(&mut self, session_id: &str) {
        self.act("resume", session_id);
    }
}

fn limits(options: &Value) -> BackpressureLimits {
    let usual = BackpressureLimits::default();
    let amount =
        |name: &str, usual: usize| options[name].as_u64().map_or(usual, |value| value as usize);
    BackpressureLimits {
        high_water: amount("highWater", usual.high_water),
        low_water: amount("lowWater", usual.low_water),
        pending_high_water: amount("pendingHighWater", usual.pending_high_water),
        pending_low_water: amount("pendingLowWater", usual.pending_low_water),
        stale_pause_ms: options["stalePauseMs"]
            .as_i64()
            .unwrap_or(usual.stale_pause_ms),
        released_high_water: amount("releasedHighWater", usual.released_high_water),
    }
}

#[test]
fn holds_a_program_up_as_the_original_does() {
    each_case("backpressure", |case| {
        let mut controller =
            BackpressureController::new(Programs::default(), limits(&case.argument(0)));
        let mut now = 1_000;
        let events: Vec<Vec<Value>> = case.argument(1);
        let steps: Vec<Value> = events
            .iter()
            .map(|event| {
                let text =
                    |index: usize| event.get(index).and_then(Value::as_str).unwrap_or_default();
                let amount = event.get(2).and_then(Value::as_u64).unwrap_or_default() as usize;
                let session_id = text(1);
                let mut released = Vec::new();
                match text(0) {
                    "emitted" => controller.record_emitted(session_id, amount, now),
                    "taken" => controller.acknowledge(session_id, amount, now),
                    "pending" => controller.record_pending(session_id, amount, now),
                    "program" => {
                        let behavior = text(2).to_owned();
                        controller
                            .programs_mut()
                            .behavior
                            .insert(session_id.to_owned(), behavior);
                    }
                    "wait" => now += event[1].as_i64().unwrap(),
                    "sweep" => released = controller.release_stale_pauses(now),
                    "release" => controller.release(session_id),
                    "reset" => controller.reset(),
                    other => panic!("an event the test does not know: {other}"),
                }
                let sessions = ["a", "b", "c"]
                    .map(|id| json!([controller.is_paused(id), controller.in_flight(id)]));
                let released: Vec<Value> = released
                    .iter()
                    .map(|release| {
                        json!({
                            "sessionId": release.session_id,
                            "inFlight": release.in_flight,
                            "idleMs": release.idle_ms,
                        })
                    })
                    .collect();
                json!({
                    "calls": std::mem::take(&mut controller.programs_mut().calls),
                    "released": released,
                    "anyPaused": controller.has_paused_session(),
                    "sessions": sessions,
                })
            })
            .collect();
        case.assert_returns(&steps);
    });
}

#[test]
fn has_the_original_marks() {
    each_case("backpressure-constants", |case| {
        case.assert_returns(&json!([
            backpressure::BACKPRESSURE_HIGH_WATER,
            backpressure::BACKPRESSURE_LOW_WATER,
            backpressure::PENDING_HIGH_WATER,
            backpressure::PENDING_LOW_WATER,
            backpressure::STALE_PAUSE_MS,
            backpressure::STALE_PAUSE_CHECK_MS,
            backpressure::RELEASED_HIGH_WATER,
        ]));
    });
}

#[test]
fn peeks_at_the_lines_the_original_does() {
    each_case("extract-peek-lines", |case| {
        let lines: Vec<String> = case.argument(0);
        let count = case.argument::<Option<usize>>(2).unwrap_or(PEEK_LINE_COUNT);
        case.assert_returns(&extract_peek_lines(&lines, case.argument(1), count));
    });
}

#[test]
fn reads_only_the_rows_the_original_reads() {
    each_case("collect-peek-lines", |case| {
        let lines: Vec<String> = case.argument(0);
        let read = RefCell::new(Vec::new());
        let read_line = |row: usize| {
            read.borrow_mut().push(row);
            lines.get(row)
        };
        let collected = collect_peek_lines(
            read_line,
            case.argument(1),
            case.argument(2),
            case.argument(3),
        );
        case.assert_returns(&json!({ "read": *read.borrow(), "collected": collected }));
    });
}

#[test]
fn resets_a_terminal_with_the_original_codes() {
    each_case("terminal-mode-reset", |case| {
        let options: Value = case.argument(0);
        let place = |name: &str| options["cursor"][name].as_u64().unwrap() as usize;
        case.assert_returns(&build_terminal_mode_reset(TerminalModeReset {
            keep_input_modes: options["keepInputModes"] == true,
            leave_alt_screen: options["leaveAltScreen"] == true,
            cursor: TerminalCursor {
                row: place("row"),
                col: place("col"),
            },
        }));
    });
}

#[test]
fn finds_where_the_shell_hands_over() {
    each_case("spawn-handoff", |case| {
        let text: String = case.argument(0);
        let units = |byte: usize| text[..byte].encode_utf16().count();
        let place =
            |clear: Option<Range<usize>>| clear.map(|clear| [units(clear.start), units(clear.end)]);
        case.assert_returns(&json!({
            "stripped": strip_ansi_sequences(&text),
            "printable": has_printable_output(&text),
            "clear": place(find_spawn_handoff_clear(&text, false)),
            "clearAfterText": place(find_spawn_handoff_clear(&text, true)),
            "shape": spawn_clear_shape_of(&text).as_str(),
            "withoutDesignations": strip_designation_escapes(&text),
        }));
    });
}
