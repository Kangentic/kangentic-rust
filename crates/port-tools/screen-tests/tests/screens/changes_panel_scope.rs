//! What the Changes panel lists, the work tree or the whole branch, and how wide its list is. Without these a user takes staged files
//! for others, or reads a diff in a sliver because the list keeps its width in a narrow window.
use serde::Deserialize;

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::gestures::press_resize_handle;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel: diff scope selector > Working shows Staged Changes above Changes, and Branch shows one list",
        working_and_branch,
    ),
    (
        "Changes panel: diff scope selector > the file tree panel is drag-resizable",
        drag_the_divider,
    ),
    (
        "Changes panel: diff scope selector > on a narrow window the rail gives ground first, so the diff pane keeps its minimum",
        narrow_window,
    ),
]);

const DIVIDER: &str = r#"[data-testid="changes-tree-resize"]"#;

/// The task window with its Changes panel open.
#[track_caller]
fn open_changes() -> Page {
    let page = launch_seeded(include_str!("seeds/changes_panel_scope.js"));
    let lane = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    lane.wait_visible(10_000);
    lane.locator("text=Scope Task").first().click();
    dialog(&page).wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();
    file_tree(&page).wait_visible(8_000);
    page
}

#[track_caller]
fn close_changes_and_window(page: &Page) {
    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog(page)).timeout(8_000).not().to_be_visible();
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn file_tree(page: &Page) -> Locator {
    page.get_by_test_id("changes-file-tree")
}

fn working_and_branch() {
    let page = open_changes();
    page.get_by_test_id("changes-scope-select")
        .wait_visible(8_000);
    let working = page.get_by_test_id("changes-scope-working");
    let branch = page.get_by_test_id("changes-scope-branch");
    // The bar over the diff has the path of the chosen file too, so each look stays in the list.
    let tree = file_tree(&page);
    let sections = tree.get_by_test_id("changes-section-row");
    let row = |path: &str| {
        tree.locator(&format!(
            r#"[data-testid="changes-file-row"][data-path="{path}"]"#
        ))
    };

    // Staged is a group in Working, and no scope of its own.
    expect(&page.get_by_test_id("changes-scope-staged")).to_have_count(0);
    expect(&working).to_have_attribute("aria-checked", "true");
    expect(&sections).to_have_count(2);
    expect(&sections.nth(0)).to_have_attribute("data-group", "staged");
    expect(&sections.nth(1)).to_have_attribute("data-group", "changes");
    expect(&row("src/staged-only.ts")).to_have_attribute("data-group", "staged");
    expect(&row("src/shared.ts")).to_have_attribute("data-group", "changes");
    expect(&tree.locator("text=branch-only.ts")).to_be_hidden();

    branch.click();
    expect(&branch).to_have_attribute("aria-checked", "true");
    expect(&tree.locator("text=branch-only.ts")).to_be_visible();
    expect(&tree.locator("text=shared.ts")).to_be_visible();
    expect(&tree.locator("text=staged-only.ts")).to_be_hidden();
    expect(&sections).to_have_count(0);

    working.click();
    expect(&working).to_have_attribute("aria-checked", "true");
    close_changes_and_window(&page);
}

fn drag_the_divider() {
    let page = open_changes();
    let tree = file_tree(&page);
    let before = tree.bounding_box().width;

    let handle = press_resize_handle(&page, DIVIDER);
    page.mouse_move_in(handle.x + 120.0, handle.middle().1, 6);
    page.mouse_up();
    expect(&page.locator(DIVIDER)).to_have_attribute("data-resizing", "false");
    // Half of the way is enough, because the width has limits.
    poll(|| tree.bounding_box().width).until(|width| *width > before + 60.0);

    close_changes_and_window(&page);
}

/// The widths beside the divider, and whether the names of both scopes fit.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    list: i64,
    diff: i64,
    scope_fits: bool,
}

#[track_caller]
fn measure(page: &Page) -> Row {
    page.read(
        r#"(selector) => {
          const divider = document.querySelector(selector);
          const width = (element) => Math.round(element.getBoundingClientRect().width);
          const scope = document.querySelector('[data-testid="changes-scope-select"]');
          return {
            list: width(divider.previousElementSibling),
            diff: width(divider.nextElementSibling),
            scopeFits: scope.scrollWidth <= scope.clientWidth + 1,
          };
        }"#,
        DIVIDER,
    )
}

/// Gives the row of the list and the diff this width. The window of the task keeps its own when the page gets another size.
#[track_caller]
fn set_row_width(page: &Page, width: &str) {
    page.evaluate_with(
        "([selector, width]) => {
          document.querySelector(selector).parentElement.style.width = width;
        }",
        [DIVIDER, width],
    );
}

fn narrow_window() {
    let page = open_changes();
    let handle = page.locator(DIVIDER);
    handle.wait_visible(8_000);

    // What a task window of the usual size leaves on a screen 1440 pixels wide.
    set_row_width(&page, "417px");
    poll(|| measure(&page).diff).until(|width| *width >= 239);
    let squeezed = measure(&page);
    assert!(
        squeezed.list < 200,
        "the list is still {} wide",
        squeezed.list
    );
    assert!(squeezed.scope_fits, "a scope's name is cut off");

    // A drag begins where the list is, and not at the width it has in a wide window.
    press_resize_handle(&page, DIVIDER);
    let pressed = measure(&page).list;
    assert!(
        (pressed - squeezed.list).abs() < 2,
        "the press alone made it {pressed} wide, after {}",
        squeezed.list
    );
    page.mouse_up();
    expect(&handle).to_have_attribute("data-resizing", "false");
    // The press may have kept a width, and the usual one is looked at here.
    handle.dblclick();

    // From here on the list has its least width, and the diff gets less.
    set_row_width(&page, "370px");
    poll(|| measure(&page).list).to_be(160);
    assert!(
        measure(&page).scope_fits,
        "a scope's name is cut off at the least width"
    );

    close_changes_and_window(&page);
}
