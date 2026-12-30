//! What the judge of a recorded layout change lets through and what it does not, on recordings made by hand. `cargo test` plays it, and no
//! browser. A judge that let everything through would keep the tests of the layout green whatever the terminals show.
use std::panic::{AssertUnwindSafe, catch_unwind};

use kangentic_browser_page::Area;

use super::{Frame, Recording};

/// How much of the picture has changed, from 0 to 100: the old layout, the new one with each terminal as it was, and the new one drawn.
const BEFORE: usize = 0;
const HELD: usize = 50;
const DRAWN: usize = 100;

const ACTED_AT: f64 = 1_000.0;

/// Each frame is its time from the change in milliseconds, its picture, and whether a terminal held its frame then.
fn recording(frames: &[(i32, usize, bool)], held: i32, drawn: i32) -> Recording {
    let at = |milliseconds: i32| ACTED_AT + f64::from(milliseconds) / 1000.0;
    Recording {
        frames: frames
            .iter()
            .map(|(milliseconds, bright, is_holding)| Frame {
                at: at(*milliseconds),
                picture: (0..100)
                    .map(|point| if point < *bright { 200 } else { 0 })
                    .collect(),
                is_holding: *is_holding,
            })
            .collect(),
        acted_at: ACTED_AT,
        held_at: at(held),
        drawn_at: at(drawn),
        scope: Area {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 1.0,
        },
    }
}

/// A busy computer paints nothing during the hold, and the first frame after the change comes 3 ms after the terminals have drawn.
fn starved() -> Recording {
    let frames = [
        (-52, BEFORE, false),
        (698, HELD, false),
        (1032, DRAWN, false),
    ];
    recording(&frames, 259, 695)
}

pub fn prove() {
    // The times of the frames say nothing here. Only what was painted with them does.
    starved().expect_hold_then_draw(2);
    let seen_late = [(-20, BEFORE, false), (700, HELD, true), (900, DRAWN, false)];
    recording(&seen_late, 100, 500).expect_hold_then_draw(2);
    // The frame of the panel moves before its terminals hold.
    let panel_first = [
        (-10, BEFORE, false),
        (316, HELD, false),
        (350, HELD, true),
        (651, DRAWN, false),
    ];
    recording(&panel_first, 236, 541).expect_hold_then_draw(2);

    let held_back = [
        (-10, BEFORE, false),
        (120, BEFORE, true),
        (250, BEFORE, true),
        (420, DRAWN, false),
    ];
    let nothing_moved = [(-10, BEFORE, false), (300, BEFORE, false)];
    for (why, wrong) in [
        (
            "the layout waited for the terminals",
            recording(&held_back, 100, 400),
        ),
        ("nothing changed", recording(&nothing_moved, 100, 200)),
    ] {
        let judged = catch_unwind(AssertUnwindSafe(|| wrong.expect_hold_then_draw(2)));
        assert!(judged.is_err(), "it let through that {why}");
    }

    assert_eq!(recording(&seen_late, 100, 500).held_frames(), [1]);
    assert_eq!(starved().held_frames(), [0; 0]);
    let held_before = [(-20, BEFORE, true), (900, DRAWN, false)];
    assert_eq!(recording(&held_before, 100, 500).held_frames(), [0; 0]);
}
