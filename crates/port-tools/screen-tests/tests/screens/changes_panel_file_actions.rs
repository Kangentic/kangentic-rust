//! The menu of a right click on a changed file. Without this it can open away from the mouse, miss an item, or show another file in
//! the file manager than the one clicked.
use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Button, Click, Find, Role, pattern};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Changes panel: file context menu > right-click offers open / reveal / copy, and reveal calls showItemInFolder with the absolute path",
    menu_of_a_file,
)]);

fn menu_of_a_file() {
    let page = launch_seeded(include_str!("seeds/changes_panel_file_actions.js"));
    let column = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    column.wait_visible(10_000);
    column.locator("text=File Actions Task").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    let toggle = page.get_by_test_id("changes-toggle");
    let tree = page.get_by_test_id("changes-file-tree");
    if !tree.is_visible() {
        toggle.click();
    }

    let row = tree.get_by_role(&Role::named("button", pattern(r"index\.ts", "")));
    row.wait_visible(8_000);
    let place = row.try_bounding_box();
    assert!(place.is_some(), "the row of the file is drawn nowhere");
    let place = place.expect("it was there one line above");
    let (x, y) = (24.0, place.height / 2.0);
    row.click_with(Click {
        button: Button::Right,
        position: Some((x, y)),
        ..Click::default()
    });
    let menu = page.get_by_test_id("changes-file-context-menu");
    expect(&menu).timeout(8_000).to_be_visible();

    // The menu is fixed to the window and lies inside the file list. Some styles of an element around it, such as a transform, would
    // move it away from the mouse.
    let corner = menu.bounding_box();
    let aside = (corner.x - (place.x + x)).abs();
    assert!(aside < 2.0, "it opened {aside} pixels aside");
    let above_or_below = (corner.y - (place.y + y)).abs();
    assert!(
        above_or_below < 2.0,
        "it opened {above_or_below} pixels above or below"
    );
    expect(&menu.get_by_test_id("context-open-file"))
        .timeout(3_000)
        .to_be_visible();
    let reveal = menu.get_by_test_id("context-reveal-file");
    expect(&reveal).timeout(3_000).to_be_visible();
    expect(&menu.get_by_test_id("context-copy-path"))
        .timeout(3_000)
        .to_be_visible();

    reveal.click();
    expect(&menu).to_be_hidden();
    let revealed = || page.evaluate("() => window.__mockShowItemInFolderCalls?.at(-1) ?? null");
    poll(revealed).to_be("/mock/worktrees/file-actions/src/index.ts");

    toggle.click();
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}
