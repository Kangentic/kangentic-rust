//! Escape closes the open menu of a task window and not the window below it. This menu has a second one inside with an Escape of its
//! own, which no other test of the menu has.
use serde_json::json;

use crate::app::settle_frames;
use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Escape over the open Actions menu closes only the menu, not the task window",
    closes_only_the_menu,
)]);

/// Waits until the page has drawn, and each animation with an end is over.
#[track_caller]
fn wait_until_drawn(page: &Page) {
    settle_frames(page, 2);
    page.evaluate(
        "async () => {
          const running = document.getAnimations().filter((one) => (
            one.playState === 'running' && Number.isFinite(Number(one.effect?.getComputedTiming().endTime))
          ));
          await Promise.allSettled(running.map((one) => one.finished));
        }",
    );
    settle_frames(page, 2);
}

fn closes_only_the_menu() {
    let page = OneAgent {
        task: json!({ "title": "Kebab escape task" }),
        lane: Some("Executing"),
        activity: Some("idle"),
        ..OneAgent::default()
    }
    .launch();
    page.locator(&format!("[data-task-id=\"{TASK}\"]")).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(10_000);

    dialog.locator(r#"button[aria-label="Actions"]"#).click();
    // The menu lies outside the window's own elements.
    let item = page.get_by_test_id("view-conversation-btn");
    expect(&item).to_be_visible();
    page.press("Escape");
    expect(&item).not().to_be_visible();
    // A window that closes can still be seen until its animation is over.
    wait_until_drawn(&page);
    expect(&dialog).to_be_visible();

    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}
