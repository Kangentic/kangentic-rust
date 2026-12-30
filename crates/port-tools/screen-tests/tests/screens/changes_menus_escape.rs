//! Escape in the Changes panel while a commit is open. The first press closes the menu that is on top, the next one lets go of the
//! commit, and only the one after that is the window's.
use crate::app::launch_seeded;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    ("Escape closes the sort menu before the commit", sort_menu),
    (
        "Escape closes the menu of the diff before the commit",
        view_options,
    ),
    (
        "Escape closes the history of a file before the commit",
        file_history,
    ),
]);

const COMMIT: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

/// The commit that the panel holds. A window that closes keeps its parts on screen for a moment, and this tells at once.
fn open_commit(page: &Page) -> Option<String> {
    page.read(
        "(task) => window.__zustandStores.session.getState().changesSelectedCommit[task] ?? null",
        "task-menus",
    )
}

fn escapes_for_the_window(page: &Page) -> u32 {
    page.read("() => window.__escapesThatReachTheWindow", ())
}

/// Opens the commit and then a menu, and presses Escape three times.
#[track_caller]
fn closes_first(menu: &str, open_menu: impl FnOnce(&Page, &Locator)) {
    let page = launch_seeded(include_str!("seeds/changes_menus_escape.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Menus Task")
        .first()
        .click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();
    page.get_by_test_id("commit-graph-row")
        .having_text("open the menus")
        .get_by_test_id("commit-graph-row-select")
        .click();
    let bar = page.get_by_test_id("commit-selection-bar");
    expect(&bar).timeout(10_000).to_be_visible();
    let row = page.locator(r#"[data-testid="changes-file-row"][data-path="src/committed.ts"]"#);
    expect(&row).timeout(10_000).to_be_visible();

    let menu = page.get_by_test_id(menu);
    open_menu(&page, &row);
    expect(&menu).to_be_visible();
    page.press("Escape");
    expect(&menu).to_have_count(0);
    assert_eq!(
        (open_commit(&page).as_deref(), escapes_for_the_window(&page)),
        (Some(COMMIT), 0),
        "the menu alone takes the first press"
    );
    expect(&bar).to_be_visible();

    page.press("Escape");
    expect(&bar).to_have_count(0);
    assert_eq!(
        (open_commit(&page), escapes_for_the_window(&page)),
        (None, 0),
        "the commit takes the second press"
    );
    expect(&window).to_be_visible();

    page.press("Escape");
    expect(&window).timeout(8_000).to_have_count(0);
    // So the count does count, and the zeros above say something.
    assert_eq!(
        escapes_for_the_window(&page),
        1,
        "the window takes the third press"
    );
}

fn sort_menu() {
    closes_first("changes-sort-menu", |page, _| {
        page.get_by_test_id("changes-sort").click();
    });
}

fn view_options() {
    closes_first("diff-view-options-menu", |page, row| {
        row.click();
        page.get_by_test_id("diff-view-options").click();
    });
}

fn file_history() {
    closes_first("changes-file-history", |page, row| {
        row.right_click();
        page.get_by_test_id("context-file-history").click();
        expect(&page.get_by_test_id("changes-file-history-row")).to_have_count(1);
    });
}
