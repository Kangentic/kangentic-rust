//! A database can hold a column with a role that the app no longer knows. Without these the Column Manager breaks on such a column,
//! and the whole board goes blank with it.
use crate::app::launch_seeded;
use crate::expect::expect;
use crate::locator::Find;
use crate::page::{Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "BoardManagerDialog - out-of-union column role > opens on a column whose role is outside the union without throwing",
        unknown_role,
    ),
    (
        "BoardManagerDialog - out-of-union column role > still resolves the role default icon for a column with a valid role",
        known_role,
    ),
]);

#[track_caller]
fn open_seeded() -> Page {
    let page = launch_seeded(include_str!("seeds/board_manager_legacy_role.js"));
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(15_000);
    page
}

/// Opens the Column Manager by a click on the name of a column.
#[track_caller]
fn open_manager(page: &Page, column: &str) {
    page.locator(&format!(r#"[data-swimlane-name="{column}"]"#))
        .locator(&format!("text={column}"))
        .click();
}

fn unknown_role() {
    let page = open_seeded();
    open_manager(&page, "Planning");
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();

    let icon = page.get_by_test_id("board-manager-icon");
    expect(&icon).to_be_visible();
    // No icon belongs to this role, so the button has the dot in the color of the column.
    expect(&icon.locator("div.rounded-full")).to_have_count(1);

    // This is what the app shows in place of a board that broke.
    expect(&page.locator("h1").having_text("Something went wrong")).to_have_count(0);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

/// Without this one, an app that shows the icon of no role at all would pass.
fn known_role() {
    let page = open_seeded();
    open_manager(&page, "To Do");
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();

    let icon = page.get_by_test_id("board-manager-icon");
    expect(&icon).to_be_visible();
    expect(&icon.locator("div.rounded-full")).to_have_count(0);
    // The name of the role, and not the id that is stored.
    expect(&icon).to_contain_text("Default (To Do)");
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}
