//! The mark on a file of the Changes panel that says it was looked at. Without this test a reviewer loses track of which files are
//! still to read.
use crate::app::launch_seeded;
use crate::expect::expect;
use crate::locator::{Find, pattern};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Changes panel: viewed marks > toggling a file viewed flips its checkbox and updates the viewed count",
    mark_and_unmark,
)]);

fn mark_and_unmark() {
    let page = launch_seeded(include_str!("seeds/changes_panel_viewed.js"));
    let lane = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    lane.wait_visible(10_000);
    lane.locator("text=Viewed Task").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();

    let tree = page.get_by_test_id("changes-file-tree");
    let mark = tree.locator(r#"[data-testid="changes-viewed-toggle"][data-path="src/a.ts"]"#);
    let count = tree.get_by_test_id("changes-viewed-count");
    let progress = tree.get_by_test_id("changes-viewed-progress");
    mark.wait_visible(8_000);

    // The count is there before the first mark, so that a user finds out about the marks. The list is too narrow for the word, so
    // only the tip has it.
    expect(&count).to_contain_text("0/2");
    expect(&count).to_have_accessible_description(pattern("files viewed", ""));
    expect(&mark).to_have_attribute("aria-pressed", "false");
    expect(&progress).to_have_count(0);

    mark.click();
    expect(&mark)
        .timeout(3_000)
        .to_have_attribute("aria-pressed", "true");
    expect(&count).timeout(3_000).to_contain_text("1/2");
    expect(&progress).to_have_count(1);

    mark.click();
    expect(&mark)
        .timeout(3_000)
        .to_have_attribute("aria-pressed", "false");
    expect(&count).timeout(3_000).to_contain_text("0/2");
    expect(&progress).timeout(3_000).to_have_count(0);

    // One line of text takes about 29 pixels, so the header of the list has not wrapped to a second one.
    let header = tree.get_by_test_id("changes-list-header").bounding_box();
    assert!(
        header.height < 40.0,
        "the header of the list is {} high",
        header.height
    );

    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog).timeout(8_000).not().to_be_visible();
}
