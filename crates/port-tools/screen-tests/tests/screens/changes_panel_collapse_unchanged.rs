//! The item of the View options menu that folds the lines nobody changed. Without this it can only change its mark and leave the open
//! file as it is, or lose the folds when the user comes back to a file.
use serde::Deserialize;

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Changes panel: collapse unchanged regions > toggling collapse folds the large unchanged region of an open diff",
    folds,
)]);

/// What the first diff editor of the page shows. A number is -1 while there is none.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Editor {
    changes: i64,
    /// The bars that stand for folded lines.
    folds: i64,
    /// Where the cursor is on the new side.
    cursor_line: i64,
}

#[track_caller]
fn editor(page: &Page) -> Editor {
    page.read(
        "() => {
          const editor = window.__monaco?.editor.getDiffEditors()[0];
          if (!editor) return { changes: -1, folds: 0, cursorLine: -1 };
          return {
            changes: editor.getLineChanges?.()?.length ?? -1,
            folds: document.querySelectorAll('.diff-hidden-lines').length,
            cursorLine: editor.getModifiedEditor?.()?.getPosition?.()?.lineNumber ?? -1,
          };
        }",
        (),
    )
}

#[track_caller]
fn select_file(page: &Page, name: &str) {
    page.get_by_test_id("changes-file-tree")
        .get_by_role(&Role::named("button", pattern(name, "")))
        .click();
}

fn folds() {
    // The editor loads a file four times here, which can take longer than the usual time of a case.
    set_timeout(45_000);
    let page = launch_seeded(include_str!("seeds/changes_panel_collapse_unchanged.js"));
    let column = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    column.wait_visible(10_000);
    column.locator("text=Collapse Task").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    let toggle = page.get_by_test_id("changes-toggle");
    if !page.get_by_test_id("changes-file-tree").is_visible() {
        toggle.click();
    }
    let changes = || editor(&page).changes;
    let folds = || editor(&page).folds;
    let cursor_line = || editor(&page).cursor_line;
    poll(changes).timeout(15_000).to_be(2);

    // Another scope reads the file again and makes a new editor. The menu has to reach that one.
    page.get_by_test_id("changes-scope-working").click();
    poll(changes).timeout(10_000).to_be(2);
    assert_eq!(folds(), 0, "lines were folded before anybody asked");

    let menu = page.get_by_test_id("diff-view-options-menu");
    page.get_by_test_id("diff-view-options").click();
    expect(&menu).to_be_visible();
    let collapse = menu.get_by_test_id("diff-collapse-unchanged");
    collapse.click();
    expect(&collapse).to_have_attribute("aria-checked", "true");
    // The open menu would lie over the buttons that are clicked next.
    page.press("Escape");
    expect(&menu).not().to_be_visible();
    poll(folds).until(|folds| *folds > 0);

    // The two changes are at line 12 and at line 52.
    let next_change = page.get_by_test_id("diff-next-change");
    next_change.click();
    poll(cursor_line).until(|line| *line < 30);
    let first = cursor_line();
    next_change.click();
    poll(cursor_line).until(|line| *line > first + 20);

    // The editor folds only when the option goes from off to on. So a file that loads with it on needs the app to fold it again.
    select_file(&page, r"other\.ts");
    poll(changes).to_be(1);
    select_file(&page, r"big\.ts");
    poll(changes).to_be(2);
    poll(folds).until(|folds| *folds > 0);

    toggle.click();
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}
