//! The history of one file. Without this a user cannot find the commits that changed a file, or picks one and sees the diff of another.
use crate::app::launch_seeded;
use crate::expect::expect;
use crate::locator::{Find, Role, pattern};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Changes panel: per-file history popover > View history lists the commits that touched the file; selecting one scopes the detail to that commit",
    history_of_a_file,
)]);

fn history_of_a_file() {
    // Several steps wait for an answer of the core, the first of them while the window still opens.
    set_timeout(45_000);
    let page = launch_seeded(include_str!("seeds/changes_file_history.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=File History Task")
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();

    let tree = page.get_by_test_id("changes-file-tree");
    tree.wait_visible(15_000);
    let file = tree.get_by_role(&Role::named("button", pattern(r"index\.ts", "")));
    file.wait_visible(15_000);
    file.right_click();
    let menu = page.get_by_test_id("changes-file-context-menu");
    expect(&menu).timeout(8_000).to_be_visible();
    let view_history = menu.get_by_test_id("context-file-history");
    expect(&view_history).timeout(3_000).to_be_visible();
    view_history.click();
    expect(&menu).to_be_hidden();

    let popover = page.get_by_test_id("changes-file-history");
    expect(&popover).timeout(15_000).to_be_visible();
    let rows = popover.get_by_test_id("changes-file-history-row");
    expect(&rows).timeout(15_000).to_have_count(2);
    expect(&rows.nth(0)).to_contain_text("refine index");
    expect(&rows.nth(1)).to_contain_text("introduce index");

    // The panel now shows what this commit changed.
    rows.having_text("introduce index").click();
    expect(&popover).to_be_hidden();
    let bar = page.get_by_test_id("commit-selection-bar");
    expect(&bar).timeout(10_000).to_be_visible();
    expect(&bar.get_by_test_id("commit-selection-subject")).to_have_text("introduce index");

    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}
