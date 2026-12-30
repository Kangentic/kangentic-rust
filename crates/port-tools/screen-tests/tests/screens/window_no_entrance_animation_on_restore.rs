//! A task window is there at once and does not grow into its place. Without this a switch of the project would play the entrance of
//! each window again, and a terminal that is measured while its window grows would keep too few rows and columns.
use serde_json::{Value, json};

use crate::board::open_also;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "task-detail window entrance animation suppression on restore > a restored window carries the skip-enter flag and paints flat (no overlay-content-in)",
        restored,
    ),
    (
        "task-detail window entrance animation suppression on restore > a freshly opened TERMINAL window also paints flat (fit correctness beats motion)",
        freshly_opened,
    ),
]);

/// A board with one task that never had an agent. The task is on it, because no window comes back for a task that is not.
#[track_caller]
fn open() -> Page {
    let page = OneAgent {
        without_session: true,
        task: json!({ "title": "Animation Test Task", "agent": null }),
        ..OneAgent::default()
    }
    .launch();
    page.locator(&format!("[data-task-id=\"{TASK}\"]"))
        .wait_visible(15_000);
    page
}

/// Waits until there is a window.
#[track_caller]
fn first_frame(page: &Page) -> Locator {
    let frame = page.locator(r#"[data-testid^="window-frame-"]"#).first();
    frame.wait_attached(5_000);
    frame
}

/// There is one window, and it has the word to skip its entrance.
#[track_caller]
fn expect_one_that_skips(page: &Page) {
    let flags = || -> Value {
        page.evaluate(
            "() => Object.values(window.__zustandStores.window.getState().windows)
              .map((one) => one.skipEnterAnimation === true)",
        )
    };
    poll(flags).to_be(json!([true]));
}

fn restored() {
    let page = open();
    // What a switch of the project does with the layout that was saved.
    page.evaluate_with(
        "(workspace) => {
          const { board, window: windows } = window.__zustandStores;
          const { tasks } = board.getState();
          const sessionOf = () => null;
          const isKnown = (anchor) => tasks.some((task) => task.id === anchor);
          windows.getState().applyWorkspace(workspace, sessionOf, isKnown);
        }",
        json!({
            "version": 1,
            "windows": [{
                "taskId": TASK,
                "title": "Animation Test Task",
                "geometry": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 },
                "restoreGeometry": null,
                "state": "floating",
            }],
            "tileTree": null,
            "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
            "focusedTaskId": TASK,
        }),
    );
    let frame = first_frame(&page);
    expect_one_that_skips(&page);
    // The class of the entrance. A window with one has it from its first frame on.
    expect(&frame)
        .not()
        .to_have_class(pattern("overlay-content-in", ""));
}

fn freshly_opened() {
    let page = open();
    open_also(&page, TASK);
    first_frame(&page);
    expect_one_that_skips(&page);
}
