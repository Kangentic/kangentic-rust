//! Without these the Changes panel can name a file that no longer differs and load it for ever, or say that nothing changed while it
//! still looks.
use serde_json::Value;

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel: a persisted selection missing from the diff > an empty diff clears the stale selection instead of stranding a phantom file on a spinner",
        stale_selection,
    ),
    (
        "Changes panel: a persisted selection missing from the diff > a commit under an open panel lets go of the committed file, so the next change is what shows",
        committed_file,
    ),
    (
        "Changes panel: a persisted selection missing from the diff > the initial fetch paints no empty-diff message beside the rail skeleton",
        first_fetch,
    ),
]);

/// The board with two tasks in Code Review whose work trees are clean.
#[track_caller]
fn open() -> Page {
    let page = launch_seeded(include_str!("seeds/changes_stale_selection.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn changes_toggle(page: &Page) -> Locator {
    page.get_by_test_id("changes-toggle")
}

fn no_changes(page: &Page) -> Locator {
    page.get_by_test_id("diff-no-changes")
}

fn editor_area(page: &Page) -> Locator {
    page.get_by_test_id("diff-editor-area")
}

#[track_caller]
fn open_task(page: &Page, title: &str) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator(&format!("text={title}"))
        .first()
        .click();
    dialog(page).wait_visible(8_000);
}

#[track_caller]
fn close_task(page: &Page) {
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

fn stale_selection() {
    let page = open();
    // The panel was open when the task was left, so it opens with it.
    open_task(&page, "Stale Selection Task");
    let file_tree = page.get_by_test_id("changes-file-tree");
    file_tree.wait_visible(10_000);
    expect(&page.get_by_test_id("changes-list-header")).to_contain_text("0 files");

    // The old selection would open the editor, which then has nothing to load and never ends its spinner.
    expect(&no_changes(&page)).timeout(10_000).to_be_visible();
    expect(&editor_area(&page)).to_have_count(0);
    expect(&page.get_by_text("gone.ts")).to_have_count(0);

    // The words name where it looked. Beside a History full of commits, less would read as a broken panel.
    expect(&no_changes(&page)).to_contain_text("No uncommitted changes");
    page.get_by_test_id("changes-scope-branch").click();
    expect(&no_changes(&page))
        .timeout(10_000)
        .to_contain_text("No changes vs main");
    page.get_by_test_id("changes-scope-working").click();
    expect(&no_changes(&page))
        .timeout(10_000)
        .to_contain_text("No uncommitted changes");

    // It is said once. The list beside it has its count and no such words.
    expect(&file_tree.get_by_text("No changes")).to_have_count(0);

    // The toolbar belongs to the editor, which is not there. The view options stay in reach without it.
    expect(&page.get_by_test_id("diff-toolbar-no-file")).to_be_visible();
    page.get_by_test_id("diff-view-options").click();
    let options = page.get_by_test_id("diff-view-options-menu");
    expect(&options).to_be_visible();
    expect(&options.get_by_test_id("diff-wrap-lines")).to_be_visible();
    expect(&options.get_by_test_id("diff-open-settings")).to_be_visible();
    // Blame is about one file. A grey row would say that there is one.
    expect(&options.get_by_test_id("diff-blame-toggle")).to_have_count(0);
    page.press("Escape");
    expect(&options).not().to_be_visible();

    // The selection is gone from what is saved too, so it does not come back with the task.
    close_task(&page);
    open_task(&page, "Stale Selection Task");
    expect(&no_changes(&page)).timeout(10_000).to_be_visible();
    expect(&editor_area(&page)).to_have_count(0);

    changes_toggle(&page).click();
    close_task(&page);
}

/// Changes what differs in the work tree of the second task, and says so as the core does. Before the first panel opens nobody
/// listens, and then the mock has no such function yet.
#[track_caller]
fn set_diff(page: &Page, paths: &[&str]) {
    page.evaluate_with(
        "(paths) => {
          const files = paths.map((path) => ({
            path, status: 'M', insertions: 1, deletions: 0, binary: false,
          }));
          window.__mockGitDiff = { files, totalInsertions: files.length, totalDeletions: 0 };
          window.__mockFireDiffChanged?.('/mock/worktrees/stale-loading');
        }",
        paths,
    );
}

#[track_caller]
fn selected_file(page: &Page) -> Value {
    page.evaluate(
        "() => window.__zustandStores.session.getState().changesSelectedFile['task-stale-loading']",
    )
}

fn committed_file() {
    let page = open();
    set_diff(&page, &["src/committed.ts"]);
    open_task(&page, "Stale Loading Task");
    changes_toggle(&page).click();
    expect(&editor_area(&page)).timeout(10_000).to_be_visible();
    set_diff(&page, &[]);
    expect(&no_changes(&page)).timeout(10_000).to_be_visible();
    set_diff(&page, &["src/next.ts"]);
    expect(&editor_area(&page)).timeout(10_000).to_be_visible();
    expect(&dialog(&page).get_by_text("committed.ts")).to_have_count(0);
    poll(|| selected_file(&page)).to_be("src/next.ts");

    changes_toggle(&page).click();
    close_task(&page);
}

/// Words about no changes beside rows that still load would be wrong, and nothing else on the screen would say so.
fn first_fetch() {
    let page = open();
    page.evaluate(
        "() => {
          window.__mockGitDiffFilesDeferred = true;
          window.__mockGitDiffFilesResolvers = [];
        }",
    );
    // The panel of this task is closed, so it first asks after this click.
    open_task(&page, "Stale Loading Task");
    changes_toggle(&page).click();

    let skeleton = page.get_by_test_id("changes-file-tree-skeleton");
    expect(&skeleton).timeout(10_000).to_be_visible();
    expect(&no_changes(&page)).to_have_count(0);

    page.evaluate(
        "() => {
          window.__mockGitDiffFilesDeferred = false;
          window.__mockGitDiffFilesResolvers.forEach((resolve) => resolve());
        }",
    );
    expect(&no_changes(&page)).timeout(10_000).to_be_visible();
    expect(&skeleton).to_have_count(0);

    changes_toggle(&page).click();
    close_task(&page);
}
