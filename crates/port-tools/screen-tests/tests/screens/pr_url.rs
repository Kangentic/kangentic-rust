//! The field for the address of a pull request in the form of a task, and the pill that it gives the card.
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "PR URL in Edit Form > PR URL field is hidden in To Do column",
        hidden_in_to_do,
    ),
    (
        "PR URL in Edit Form > saving PR URL persists and shows PR badge on card",
        save_an_address,
    ),
    (
        "PR URL in Edit Form > clearing PR URL removes badge from card",
        clear_the_address,
    ),
    (
        "PR URL in Edit Form > re-pointing PR URL to a different PR nulls the stale pr_state",
        another_address,
    ),
]);

const PULL_50: &str = "https://github.com/owner/repo/pull/50";
const PULL_77: &str = "https://github.com/owner/repo/pull/77";
const PULL_99: &str = "https://github.com/owner/repo/pull/99";

/// Opens a task by its title. It has no session, so it opens in its form.
#[track_caller]
fn open_form(column: &str, title: &str) -> Page {
    let page = launch_seeded(include_str!("seeds/pr_url.js"));
    let column = page.locator(&format!(r#"[data-swimlane-name="{column}"]"#));
    column.wait_visible(15_000);
    column.locator(&format!("text={title}")).first().click();
    page.locator(r#"input[placeholder="Task title"]"#)
        .wait_visible(5_000);
    page
}

fn address(page: &Page) -> Locator {
    page.get_by_test_id("pr-url-input")
}

#[track_caller]
fn save(page: &Page, text: &str) {
    address(page).fill(text);
    page.locator(r#"button:has-text("Save")"#).click();
}

/// The pill on the card of a task in Planning.
fn pill(page: &Page, task: &str) -> Locator {
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .locator(&format!(r#"[data-task-id="{task}"]"#))
        .get_by_test_id("task-card-pr-link")
}

#[track_caller]
fn expect_pill(page: &Page, task: &str, number: u32) {
    let pill = pill(page, task);
    expect(&pill).timeout(5_000).to_be_visible();
    expect(&pill).to_have_text(format!("#{number}"));
    expect(&pill).to_have_accessible_name(format!("PR #{number}"));
}

/// The change of a task that the page has sent to the core with this address, or null.
#[track_caller]
fn sent_change(page: &Page, task: &str, address: Option<&str>) -> Value {
    page.evaluate_with(
        "([task, address]) => window.electronAPI.tasks.__updateCalls
          .find((call) => call.id === task && call.pr_url === address) ?? null",
        json!([task, address]),
    )
}

/// Waits for that change, and reads it once more.
#[track_caller]
fn wait_for_change(page: &Page, task: &str, address: Option<&str>) -> Value {
    poll(|| sent_change(page, task, address))
        .timeout(5_000)
        .until(|change| !change.is_null());
    sent_change(page, task, address)
}

fn hidden_in_to_do() {
    let page = open_form("To Do", "PR URL Todo Task");
    expect(&address(&page)).timeout(3_000).not().to_be_visible();
}

fn save_an_address() {
    let page = open_form("Planning", "PR URL Fill Task");
    expect(&address(&page)).timeout(3_000).to_be_visible();
    save(&page, PULL_99);
    expect_pill(&page, "task-pr-url-planning-fill", 99);
}

/// The state goes with the address. A state that stayed, such as merged, would keep the task from ever being read again.
fn clear_the_address() {
    let page = open_form("Planning", "PR URL Clear Task");
    expect(&address(&page))
        .timeout(3_000)
        .to_have_value(PULL_99);
    save(&page, "");
    let task = "task-pr-url-planning-clear";
    expect(&pill(&page, task))
        .timeout(5_000)
        .not()
        .to_be_visible();
    assert_matches(
        &wait_for_change(&page, task, None),
        &json!({
            "pr_url": null, "pr_number": null, "pr_state": null, "pr_merge_readiness": null, "pr_head_sha": null,
            "pr_head_branch": null, "pr_head_repository": null, "pr_maintainer_can_push": null, "pr_head_local_sha": null,
        }),
    );
}

/// All that was known of the old pull request is sent as null. A field that is left out would stay as it was.
fn another_address() {
    let page = open_form("Planning", "PR URL Repoint Task");
    expect(&address(&page))
        .timeout(3_000)
        .to_have_value(PULL_50);
    save(&page, PULL_77);
    let task = "task-pr-url-planning-repoint";
    expect_pill(&page, task, 77);

    let change = wait_for_change(&page, task, Some(PULL_77));
    assert_matches(&change, &json!({ "pr_url": PULL_77, "pr_number": 77 }));
    assert_eq!(change.get("pr_state"), Some(&Value::Null));
    assert_eq!(change.get("pr_merge_readiness"), Some(&Value::Null));
    // With an old head, Push would go to the fork of the old pull request.
    assert_matches(
        &change,
        &json!({
            "pr_head_sha": null, "pr_head_branch": null, "pr_head_repository": null, "pr_maintainer_can_push": null,
            "pr_head_local_sha": null,
        }),
    );
}
