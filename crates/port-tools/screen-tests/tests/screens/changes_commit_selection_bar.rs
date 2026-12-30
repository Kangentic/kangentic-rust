//! The bar that names the chosen commit in the Changes panel. Without these the list of files jumps when a commit is chosen or left,
//! or one Escape closes the whole task window with the commit that was being read.
use crate::app::{WINDOW, open_app_after};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Changes rail: commit selection bar > the bar takes the scope control's slot at its height, so the file list does not move",
        takes_the_place,
    ),
    (
        "Changes rail: commit selection bar > the bar names the commit, and its x says which scope it goes back to",
        names_the_commit,
    ),
    (
        "Changes rail: commit selection bar > Escape lets go of the commit and keeps the window; the next Escape closes the window",
        escape_lets_go,
    ),
    (
        "Changes rail: commit selection bar > Escape with a file menu open closes only the menu, and the commit stays selected",
        escape_in_a_menu,
    ),
    (
        "Changes rail: commit selection bar > Escape in the file filter leaves the commit selected",
        escape_in_the_filter,
    ),
]);

/// The commit of the seed that the cases choose.
const TIP_COMMIT: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
/// Browsers of two systems round a height differently.
const ROUNDING: f64 = 1.0;

/// The task's window with its changes and its commits.
#[track_caller]
fn open_changes() -> Page {
    // The page loads the editor for the first time here, and that can take long.
    set_timeout(30_000);
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    // History is closed at first. This is a user who has opened it.
    let page = open_app_after(
        &how,
        &["window.__mockConfigOverrides = { changesHistoryOpen: true };"],
        &[include_str!("seeds/changes_commit_selection_bar.js")],
    );
    page.wait_for_selector("text=Kangentic", 15_000);

    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Selection Bar Task")
        .first()
        .click();
    dialog(&page).wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();
    file_row(&page, "src/working-one.ts").wait_visible(10_000);
    page.get_by_test_id("commit-graph-row")
        .first()
        .wait_visible(10_000);
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn bar(page: &Page) -> Locator {
    page.get_by_test_id("commit-selection-bar")
}

fn scope_control(page: &Page) -> Locator {
    page.get_by_test_id("changes-scope-select")
}

fn file_row(page: &Page, path: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"]"#
    ))
}

#[track_caller]
fn choose_the_commit(page: &Page) {
    page.get_by_test_id("commit-graph-row")
        .having_text("wire the selection bar")
        .get_by_test_id("commit-graph-row-select")
        .click();
}

/// The commit that the store has as chosen. A window that closes stays in the page until its animation is over, so what is drawn does
/// not tell whether Escape was refused or closed the window. The store does.
#[track_caller]
fn chosen_commit(page: &Page) -> Option<String> {
    page.read(
        "(task) => window.__zustandStores.session.getState().changesSelectedCommit[task] ?? null",
        "task-selection-bar",
    )
}

/// Counts from now on each Escape that comes as far as the task window, which listens on the document to close itself. Whoever
/// takes the key for itself, such as a menu, stops it before. This needs no look at a window that may be closing.
#[track_caller]
fn count_escapes(page: &Page) {
    page.evaluate(
        "() => {
          window.__escapesReachingTheWindow = 0;
          document.addEventListener('keydown', (event) => {
            if (event.key === 'Escape') window.__escapesReachingTheWindow += 1;
          });
        }",
    );
}

#[track_caller]
fn escapes_at_the_window(page: &Page) -> u32 {
    page.read("() => window.__escapesReachingTheWindow", ())
}

/// Where the list begins, with whatever kind of row is the first.
#[track_caller]
fn top_of_the_list(page: &Page) -> f64 {
    let rows = page.locator(
        r#"[data-testid="changes-section-row"], [data-testid="changes-directory-row"], [data-testid="changes-file-row"]"#,
    );
    rows.first().bounding_box().y
}

fn takes_the_place() {
    let page = open_changes();
    let scope_height = scope_control(&page).bounding_box().height;
    let top_before = top_of_the_list(&page);

    choose_the_commit(&page);
    expect(&bar(&page)).timeout(10_000).to_be_visible();
    expect(&file_row(&page, "src/committed.ts"))
        .timeout(10_000)
        .to_be_visible();
    expect(&scope_control(&page)).to_have_count(0);
    let bar_height = bar(&page).bounding_box().height;
    assert!(
        (bar_height - scope_height).abs() <= ROUNDING,
        "the bar is {bar_height} high, and the control was {scope_height}"
    );
    let top = top_of_the_list(&page);
    assert!(
        (top - top_before).abs() <= ROUNDING,
        "the list moved from {top_before} to {top}"
    );

    page.get_by_test_id("commit-selection-close").click();
    expect(&scope_control(&page)).to_be_visible();
    expect(&file_row(&page, "src/working-one.ts")).to_be_visible();
    let top = top_of_the_list(&page);
    assert!(
        (top - top_before).abs() <= ROUNDING,
        "the list came back to {top}, and it was at {top_before}"
    );
}

fn names_the_commit() {
    let page = open_changes();
    // Not the scope that is chosen at first, so that the tip has to name the user's own.
    let branch = page.get_by_test_id("changes-scope-branch");
    branch.click();
    expect(&branch).to_have_attribute("aria-checked", "true");

    choose_the_commit(&page);
    let bar = bar(&page);
    expect(&bar.get_by_test_id("commit-selection-hash"))
        .timeout(10_000)
        .to_have_text("a1b2c3d");
    expect(&bar.get_by_test_id("commit-selection-subject")).to_have_text("wire the selection bar");

    let close = page.get_by_test_id("commit-selection-close");
    expect(&close).to_have_accessible_name("Deselect commit");
    expect(&close).to_have_accessible_description("Back to Branch");

    close.click();
    expect(&branch).to_have_attribute("aria-checked", "true");
}

fn escape_lets_go() {
    let page = open_changes();
    choose_the_commit(&page);
    expect(&bar(&page)).timeout(10_000).to_be_visible();

    count_escapes(&page);
    page.press("Escape");
    expect(&bar(&page)).to_have_count(0);
    // A window that closed with the same key would have no bar either.
    assert_eq!(
        escapes_at_the_window(&page),
        0,
        "the window heard the Escape that left the commit"
    );
    expect(&scope_control(&page)).to_be_visible();
    expect(&file_row(&page, "src/working-one.ts")).to_be_visible();
    expect(&dialog(&page)).to_be_visible();

    // Now the panel has nothing to let go of.
    page.press("Escape");
    expect(&dialog(&page)).timeout(8_000).to_have_count(0);
}

fn escape_in_a_menu() {
    let page = open_changes();
    choose_the_commit(&page);
    expect(&bar(&page)).timeout(10_000).to_be_visible();

    let committed = file_row(&page, "src/committed.ts");
    committed.right_click();
    let menu = page.get_by_test_id("changes-file-context-menu");
    expect(&menu).to_be_visible();

    count_escapes(&page);
    page.press("Escape");
    expect(&menu).to_have_count(0);
    assert_eq!(
        escapes_at_the_window(&page),
        0,
        "the window heard the Escape that closed the menu"
    );
    assert_eq!(
        chosen_commit(&page).as_deref(),
        Some(TIP_COMMIT),
        "the panel let go of the commit"
    );
    expect(&bar(&page)).to_be_visible();
    expect(&committed).to_be_visible();
    expect(&dialog(&page)).to_be_visible();
}

fn escape_in_the_filter() {
    let page = open_changes();
    choose_the_commit(&page);
    expect(&bar(&page)).timeout(10_000).to_be_visible();

    let filter = page.get_by_placeholder("Filter files...");
    filter.click();
    // An empty list without a word would look like a commit with no files.
    let tree = page.get_by_test_id("changes-file-tree");
    let rows = tree.get_by_test_id("changes-file-row");
    let nothing_found = tree.get_by_text("No matching files");
    expect(&rows).not().to_have_count(0);
    filter.fill("no-file-has-this-name");
    expect(&nothing_found).to_be_visible();
    expect(&rows).to_have_count(0);
    filter.fill("committed");
    expect(&nothing_found).to_have_count(0);
    expect(&rows).not().to_have_count(0);

    // The panel leaves the key to a text field only while that has the focus.
    expect(&filter).to_be_focused();
    page.press("Escape");
    // The field does not stop the key either, so the task window closes. What counts here is that the commit is still chosen.
    assert_eq!(
        chosen_commit(&page).as_deref(),
        Some(TIP_COMMIT),
        "the panel let go of the commit"
    );
}
