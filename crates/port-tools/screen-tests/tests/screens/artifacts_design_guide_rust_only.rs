//! A task in a window of its own says what its own agent changed in the design guide. The owner looks at the canvas there, so
//! without this they miss that a note of theirs is now a rule for every later design.
use serde_json::json;

use crate::app::{fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Open;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "a task in a window of its own says its own agent changed the design guide, and a click asks the main window for Settings",
    says_what_its_agent_changed,
)]);

fn says_what_its_agent_changed() {
    let seed = fill(
        include_str!("seeds/artifacts_pop_out_saved_view.js"),
        &[("TASK_PATCH", "{}")],
    );
    let in_its_window = include_str!("seeds/artifacts_pop_out_saved_view_window.js");
    let page = open_app(&Open::default(), &[&seed, in_its_window]);
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(15_000);
    // Another task's change and one of a Command Terminal come first, so a notice for either would be the one found.
    page.evaluate_with(
        "(events) => {
          for (const event of events) {
            for (const listener of window.__mockDesignGuideListeners) listener(event);
          }
        }",
        json!([
            { "summary": "From another task", "taskId": "task-other" },
            { "summary": "From a Command Terminal" },
            { "summary": "Boards run top to bottom", "taskId": "task-pop" },
        ]),
    );
    expect(&page.get_by_test_id("toast-body")).to_have_text("Boards run top to bottom");
    let title = page.get_by_test_id("toast-title");
    expect(&title).to_have_text("Design guide updated");

    title.click();
    poll(|| page.evaluate("() => window.__mockArtifactsSettingsOpened ?? false")).to_be(true);
}
