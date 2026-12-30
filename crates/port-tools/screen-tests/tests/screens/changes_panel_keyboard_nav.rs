//! The keys of the Changes panel: from file to file, and from change to change past the end of a file, which marks that file as viewed.
use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "Changes panel: keyboard navigation > Alt+Shift+Arrow selects the next/previous file",
        from_file_to_file,
    ),
    (
        "Changes panel: keyboard navigation > Alt+Down rolls past a file's last change into the next file and marks it viewed",
        past_the_last_change,
    ),
]);

const COLUMN: &str = r#"[data-swimlane-name="Code Review"]"#;

fn page_with_a_task() -> Page {
    let page = launch_seeded(include_str!("seeds/changes_panel_keyboard_nav.js"));
    page.locator(COLUMN).wait_visible(10_000);
    page
}

fn row(page: &Page, file: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{file}"]"#
    ))
}

fn selected_row(page: &Page, file: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{file}"][data-selected="true"]"#
    ))
}

/// Opens the task and its Changes panel with the first file chosen, and closes both after the case.
#[track_caller]
fn on_first_file(case: impl FnOnce(&Page)) {
    let page = shared(page_with_a_task);
    let card = page.locator(COLUMN).locator("text=KbNav Task").first();
    card.click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    let tree = page.get_by_test_id("changes-file-tree");
    if !tree.is_visible() {
        page.get_by_test_id("changes-toggle").click();
    }
    tree.wait_visible(8_000);
    row(&page, "src/a.ts").click();
    expect(&selected_row(&page, "src/a.ts")).to_be_visible();

    case(&page);

    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}

fn from_file_to_file() {
    on_first_file(|page| {
        page.press("Alt+Shift+ArrowDown");
        expect(&selected_row(page, "src/b.ts"))
            .timeout(3_000)
            .to_be_visible();
        page.press("Alt+Shift+ArrowUp");
        expect(&selected_row(page, "src/a.ts"))
            .timeout(3_000)
            .to_be_visible();
    });
}

fn past_the_last_change() {
    on_first_file(|page| {
        // The editor works the changes out by itself. Before it has, the first key would already leave the file.
        let changes = || {
            page.evaluate(
                "() => window.__monaco?.editor?.getDiffEditors?.()[0]?.getLineChanges?.()?.length ?? 0",
            )
        };
        poll(changes)
            .timeout(10_000)
            .until(|count| count.as_u64().is_some_and(|count| count > 0));

        // The first press goes to the only change, and the second one past it.
        page.press("Alt+ArrowDown");
        page.press("Alt+ArrowDown");
        expect(&selected_row(page, "src/b.ts")).to_be_visible();
        let viewed = page
            .get_by_test_id("changes-file-tree")
            .locator(r#"[data-testid="changes-viewed-toggle"][data-path="src/a.ts"]"#);
        expect(&viewed)
            .timeout(3_000)
            .to_have_attribute("aria-pressed", "true");
    });
}
