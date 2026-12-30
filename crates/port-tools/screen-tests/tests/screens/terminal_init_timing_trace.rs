//! Each terminal notes how long it took to open. Developers find a slow start with that, so the note has to be there for each terminal, add
//! up, and leave out the time in which the terminal loads what was said before.
use serde_json::json;

use crate::expect::poll;
use crate::layout_change::{TerminalEvent, read_terminal_trace};
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Terminal init-timing renderer trace > a session-backed mount emits a paired, consistent, correctly ordered init-timing event per mount cycle",
    notes_each_opening,
)]);

const LANE: &str = r#"[data-swimlane-name="Code Review"]"#;
/// What a terminal notes of its opening, all in milliseconds.
const TIMES: [&str; 7] = [
    "constructMs",
    "webglMs",
    "fitMs",
    "reusableMs",
    "syncTotalMs",
    "startedAtMs",
    "endedAtMs",
];

/// What the terminals of the agent noted, in its order, but only what this test reads.
#[track_caller]
fn trace(page: &Page) -> Vec<TerminalEvent> {
    let events = [
        "mount",
        "init-timing",
        "replay-start",
        "replay-write",
        "replay-done",
    ];
    let mut trace = read_terminal_trace(page, 0, &events);
    trace.retain(|one| one.session_id.as_deref() == Some(SESSION));
    trace
}

/// Opens the window of the task and waits until a terminal has loaded what was said before.
#[track_caller]
fn launch() -> Page {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "description": "Task used to verify the init-timing renderer trace event",
            "worktree_path": "/mock/worktrees/init-timing-trace",
            "branch_name": "feature/init-timing-trace",
            "base_branch": "main",
        }),
        after: include_str!("seeds/terminal_init_timing_trace.js").to_owned(),
        ..OneAgent::default()
    }
    .launch();
    let lane = page.locator(LANE);
    lane.wait_visible(15_000);
    lane.locator("text=The one task").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
        .locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);
    poll(|| trace(&page))
        .timeout(15_000)
        .until(|trace| trace.iter().any(|one| one.event == "replay-done"));
    page
}

/// The panel below the board opens a terminal first and gives it up for the one in the window. So there are usually two, and each has to be
/// right.
fn notes_each_opening() {
    set_timeout(45_000);
    let trace = trace(&launch());
    let of = |event: &str| -> Vec<&TerminalEvent> {
        trace.iter().filter(|one| one.event == event).collect()
    };

    let mut loads = of("replay-start");
    loads.retain(|one| one.detail["trigger"] == "mount");
    assert!(!loads.is_empty());
    // One that loads behind the cover writes nothing, and then there is no order to look at below.
    assert!(loads.iter().any(|one| one.detail["suppressed"] == false));

    let (mounts, timings) = (of("mount"), of("init-timing"));
    assert!(!mounts.is_empty(), "{trace:?}");
    assert_eq!(timings.len(), mounts.len(), "{trace:?}");
    let is_of_session = |one: &&TerminalEvent| one.detail["branch"] == "session";
    assert!(timings.iter().all(is_of_session), "{timings:?}");
    assert!(
        timings.iter().all(|one| are_times_right(one)),
        "{timings:?}"
    );

    let mut has_written = false;
    // What comes before the first `mount` belongs to none.
    let cycles = trace.chunk_by(|_, next| next.event != "mount");
    let mut are_in_order = true;
    for cycle in cycles.filter(|cycle| cycle[0].event == "mount") {
        let place_of = |event: &str| cycle.iter().position(|one| one.event == event);
        let (noted, written) = (place_of("init-timing"), place_of("replay-write"));
        has_written |= written.is_some();
        are_in_order &= noted.is_some_and(|noted| written.is_none_or(|written| noted < written));
    }
    assert!(are_in_order, "{trace:?}");
    assert!(has_written, "{trace:?}");
}

/// All times are there and fit together.
fn are_times_right(timing: &TerminalEvent) -> bool {
    let times = TIMES.map(|name| timing.detail[name].as_f64().unwrap_or(f64::NAN));
    let [construct, webgl, _, reusable, _, started_at, _] = times;
    times.iter().all(|time| time.is_finite())
        // Each is rounded to a tenth by itself.
        && (reusable - (construct + webgl)).abs() <= 0.11
        // It counts from the start of the page, as the browser's own notes of slow frames do. A date would be far more.
        && started_at < 1e11
}
