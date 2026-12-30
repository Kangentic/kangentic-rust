//! The Changes panel in the window of a task: beside the terminal, over the whole window, and closed. Without this a user can get stuck in one
//! of them, because the button in the header is the only way to close it.
use serde_json::json;

use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Task Detail Changes panel: expand / collapse > controls toggle between split and expanded; the pill closes the panel",
    split_expanded_and_closed,
)]);

/// The first look after a click can wait for the whole panel to be drawn.
const FIRST_DRAWING: u64 = 10_000;

fn expand(page: &Page) -> Locator {
    page.get_by_test_id("changes-expand")
}

fn collapse(page: &Page) -> Locator {
    page.get_by_test_id("changes-collapse")
}

/// The panel is open beside the terminal, where it can be expanded.
#[track_caller]
fn expect_split(page: &Page) {
    expect(&expand(page)).timeout(FIRST_DRAWING).to_be_visible();
    expect(&collapse(page))
        .not()
        .timeout(FIRST_DRAWING)
        .to_be_visible();
}

#[track_caller]
fn expect_closed(page: &Page) {
    expect(&expand(page)).not().to_be_visible();
    expect(&collapse(page)).not().to_be_visible();
}

fn split_expanded_and_closed() {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": "/mock/worktrees/changes-panel",
            "branch_name": "feature/changes-panel",
            "base_branch": "main",
        }),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=The one task")
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);

    let pill = page.get_by_test_id("changes-toggle");
    // The panel has no button of its own that closes it.
    let close = page.get_by_test_id("changes-close");
    expect(&pill).to_be_visible();
    expect_closed(&page);
    expect(&close).to_have_count(0);

    pill.click();
    expect_split(&page);
    expect(&close).to_have_count(0);

    expand(&page).click();
    expect(&collapse(&page)).to_be_visible();
    expect(&expand(&page)).not().to_be_visible();

    collapse(&page).click();
    expect_split(&page);

    pill.click();
    expect_closed(&page);
    expect(&pill).to_be_visible();

    // It opens beside the terminal again.
    pill.click();
    expect_split(&page);

    pill.click();
    // Escape could go to the terminal.
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}
