//! A working session whose recording is shorter than its live tail opens at its first byte: working, with nothing in its terminal and
//! nothing in the Monitor's peek. A still that showed the end of it would not be the frame that the live one opens with, and the card,
//! the count and the Monitor would change as the poster lifts.
//!
//! Which sessions those are is read from the sample install and its recordings, so that a list here cannot grow old.
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::expect::expect;
use crate::frame::Demo;
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::{fixture, id, list, text};

pub const FILE: File = File::free(&[
    (
        "the sample install has a working session whose recording is shorter than its tail",
        there_is_one,
    ),
    (
        "a still opens a short recording at its first byte, working with an empty terminal and peek",
        short_recording,
    ),
    (
        "a long recording that opens mid-run keeps its own opening frame and peek",
        long_recording,
    ),
])
.lasting(Duration::from_secs(30));

struct Recording {
    duration: f64,
    tail: f64,
    /// The agent came to its own end, and there is no frame to open with.
    is_whole: bool,
}

#[track_caller]
fn recording_of(session: &str) -> Recording {
    let manifest = fixture("manifest.json");
    let captures = manifest["captures"].as_array().expect("the recordings");
    let capture = captures
        .iter()
        .find(|capture| capture["sessionId"] == session)
        .unwrap_or_else(|| panic!("the manifest has no recording of {session}"));
    let recording = fixture(capture["file"].as_str().expect("the name of its file"));
    let own = list("sessions")
        .iter()
        .find(|one| one["id"] == session)
        .and_then(|one| one["liveTailMs"].as_f64());
    let tail = own
        .or(capture["liveTailMs"].as_f64())
        .or(manifest["liveTailMs"].as_f64());
    Recording {
        duration: recording["durationMs"].as_f64().expect("how long it is"),
        tail: tail.expect("the tail of all recordings"),
        is_whole: matches!(recording["stopReason"].as_str(), Some("idle" | "exited"))
            && recording["openFrame"].is_null(),
    }
}

fn short_sessions() -> Vec<&'static str> {
    list("sessions")
        .iter()
        .filter(|session| session["activity"] == "thinking")
        .map(|session| text(&session["id"]))
        .filter(|session| {
            let recording = recording_of(session);
            recording.is_whole && recording.duration <= recording.tail
        })
        .collect()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    activity: String,
    peek_lines: usize,
    /// Nothing where the page has no text for the terminal at all.
    scrollback_length: Option<usize>,
}

#[track_caller]
fn open_monitor_still() -> Demo {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "monitor"), ("embed", "1"), ("still", "1")]);
    expect(&demo.page.get_by_test_id("monitor-page")).to_be_visible();
    demo
}

#[track_caller]
fn shown(demo: &Demo, session: &str) -> Shown {
    let row: Option<Shown> = demo.page.read(
        "(id) => {
          const row = (window.__mockMonitorRows ?? []).find((one) => one.sessionId === id);
          if (!row) return null;
          const scrollback = window.__demoScrollback?.[id];
          return {
            activity: row.activity,
            peekLines: (row.outputPeek ?? []).length,
            scrollbackLength: typeof scrollback === 'string' ? scrollback.length : null,
          };
        }",
        Value::from(session),
    );
    row.unwrap_or_else(|| panic!("{session} is no row of the Monitor"))
}

fn there_is_one() {
    // Without one the next case would pass and look at nothing.
    assert!(!short_sessions().is_empty());
}

fn short_recording() {
    let demo = open_monitor_still();
    for session in short_sessions() {
        let shown = shown(&demo, session);
        assert_eq!(shown.activity, "thinking", "{session}");
        assert_eq!(shown.peek_lines, 0, "{session}");
        assert_eq!(shown.scrollback_length, Some(0), "{session}");
    }
}

fn long_recording() {
    let session = id("SESSION_MIDDLEWARE");
    let recording = recording_of(session);
    assert!(recording.duration > recording.tail);
    let demo = open_monitor_still();
    let shown = shown(&demo, session);
    assert_eq!(shown.activity, "thinking");
    assert!(shown.peek_lines > 0);
    assert!(shown.scrollback_length > Some(0));
}
