//! Who wrote each line, beside the diff. Without these a line can be credited to the wrong person: by the blame of another file, by one
//! that no longer fits the text, or for a file or a commit that has none.
use crate::app::{WINDOW, open_app_after};
use crate::diff_editor::wait_for_diff_to_settle;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::{File, shared};
use crate::steps::set_timeout;

pub const FILE: File = File::sharing(&[
    (
        "DiffViewer: blame gutter > toggling blame renders per-line gutter annotations; toggling off clears them",
        on_and_off,
    ),
    (
        "DiffViewer: blame gutter > blame is unavailable for a deleted file and for a binary file",
        deleted_and_binary,
    ),
    (
        "DiffViewer: blame gutter > blame is unavailable while browsing a historical commit, and re-enables when the commit is deselected",
        in_an_old_commit,
    ),
    (
        "DiffViewer: blame gutter > blame survives a same-file refresh of the open file",
        after_a_refresh,
    ),
    (
        "DiffViewer: blame gutter > a late blame of the file that was left changes nothing beside the next file",
        late_answer,
    ),
]);

/// The board with the task. Each case closes the task's window again, with the changes in it.
#[track_caller]
fn board() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    // History is closed at first. This is a user who has opened it.
    let page = open_app_after(
        &how,
        &["window.__mockConfigOverrides = { changesHistoryOpen: true };"],
        &[include_str!("seeds/changes_blame_gutter.js")],
    );
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn file_tree(page: &Page) -> Locator {
    page.get_by_test_id("changes-file-tree")
}

fn annotations(page: &Page) -> Locator {
    page.locator(".blame-gutter-annotation")
}

/// Opens the task's window with its changes.
#[track_caller]
fn open_changes(page: &Page) {
    // Any case can be the first on its page, where the editor loads.
    set_timeout(45_000);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Blame Gutter Task")
        .first()
        .click();
    dialog(page).wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();
}

/// Closes both for the next case.
#[track_caller]
fn close_changes(page: &Page) {
    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

#[track_caller]
fn choose_file(page: &Page, name: &str) {
    file_tree(page).locator(&format!("text={name}")).click();
}

/// Opens View options, and gives its line for blame.
#[track_caller]
fn open_blame_option(page: &Page) -> Locator {
    page.get_by_test_id("diff-view-options").click();
    let menu = page.get_by_test_id("diff-view-options-menu");
    expect(&menu).timeout(8_000).to_be_visible();
    menu.get_by_test_id("diff-blame-toggle")
}

/// The menu would lie over the editor.
#[track_caller]
fn close_view_options(page: &Page) {
    page.press("Escape");
    expect(&page.get_by_test_id("diff-view-options-menu"))
        .not()
        .timeout(8_000)
        .to_be_visible();
}

/// How many changes the editor has found, or -1 while it does not know.
#[track_caller]
fn change_count(page: &Page) -> i64 {
    page.read(
        "() => window.__monaco?.editor.getDiffEditors()[0]?.getLineChanges?.()?.length ?? -1",
        (),
    )
}

/// The lines on the new side, or -1 without an editor or a text.
#[track_caller]
fn line_count(page: &Page) -> i64 {
    page.read(
        "() => window.__monaco?.editor.getDiffEditors()[0]
          ?.getModifiedEditor().getModel()?.getLineCount() ?? -1",
        (),
    )
}

/// Gives a file another text on the new side, and says so to the page as the watcher of files does.
#[track_caller]
fn change_file(page: &Page, path: &str, text: &str) {
    page.evaluate_with(
        "([path, text]) => {
          const entry = window.__mockGitDiff.files.find((file) => file.path === path);
          if (!entry) throw new Error('the seed has no file ' + path);
          entry.modified = text;
          window.__mockFireDiffChanged();
        }",
        [path, text],
    );
}

fn on_and_off() {
    let page = shared(board);
    open_changes(&page);
    choose_file(&page, "blamed.ts");
    poll(|| change_count(&page))
        .timeout(15_000)
        .until(|count| *count >= 0);

    let blame = open_blame_option(&page);
    expect(&blame).to_be_enabled();
    expect(&blame).to_have_attribute("aria-checked", "false");
    blame.click();
    expect(&blame).to_have_attribute("aria-checked", "true");
    close_view_options(&page);
    poll(|| annotations(&page).count())
        .timeout(10_000)
        .until(|count| *count > 0);

    let blame = open_blame_option(&page);
    blame.click();
    expect(&blame).to_have_attribute("aria-checked", "false");
    close_view_options(&page);
    poll(|| annotations(&page).count()).timeout(10_000).to_be(0);
    close_changes(&page);
}

fn deleted_and_binary() {
    let page = shared(board);
    open_changes(&page);
    for name in ["deleted.ts", "font.woff2"] {
        // Blame is on for a file that has it, so that there is something to turn off.
        choose_file(&page, "blamed.ts");
        let blame = open_blame_option(&page);
        expect(&blame).to_be_enabled();
        blame.click();
        expect(&blame).to_have_attribute("aria-checked", "true");
        close_view_options(&page);

        choose_file(&page, name);
        let blame = open_blame_option(&page);
        expect(&blame).to_be_disabled();
        expect(&blame).to_have_attribute("aria-checked", "false");
        close_view_options(&page);
    }
    close_changes(&page);
}

fn in_an_old_commit() {
    let page = shared(board);
    open_changes(&page);
    // The bar of the chosen commit is in the tree too, and the commit's subject names the same file. So this is the row.
    let blamed_file = file_tree(&page)
        .get_by_test_id("changes-file-row")
        .having_text("blamed.ts")
        .get_by_role(&Role::of("button"))
        .first();

    blamed_file.click();
    let blame = open_blame_option(&page);
    expect(&blame).to_be_enabled();
    blame.click();
    expect(&blame).to_have_attribute("aria-checked", "true");
    close_view_options(&page);

    expect(&page.get_by_test_id("changes-history-toggle"))
        .timeout(10_000)
        .to_have_attribute("aria-expanded", "true");

    // Blame is about the file as it is now, so its lines need not be those of an old commit.
    page.get_by_test_id("commit-graph-row")
        .having_text("touch blamed.ts")
        .click();
    let bar = page.get_by_test_id("commit-selection-bar");
    expect(&bar).timeout(10_000).to_be_visible();
    blamed_file.click();
    let blame = open_blame_option(&page);
    expect(&blame).to_be_disabled();
    expect(&blame).to_have_attribute("aria-checked", "false");
    close_view_options(&page);

    page.get_by_test_id("commit-selection-close").click();
    expect(&bar).timeout(10_000).to_have_count(0);
    blamed_file.click();
    expect(&open_blame_option(&page)).to_be_enabled();
    close_view_options(&page);
    close_changes(&page);
}

/// A refresh puts the new text into the editor that is there, which drops all that stood beside the old text. The app asks for the
/// blame when it is turned on and not again, so it has to draw the same lines beside the new text.
fn after_a_refresh() {
    let page = shared(board);
    open_changes(&page);
    // More lines than the file has yet: three can be drawn at first, and five after the refresh.
    page.evaluate(
        "() => {
          window.__blameBefore = window.__mockBlame;
          window.__mockBlame = {
            lines: [1, 2, 3, 4, 5].map((line) => ({
              line, hash: 'c'.repeat(40), shortHash: 'ccccccc', author: 'Cy', date: new Date().toISOString(),
            })),
          };
        }",
    );

    choose_file(&page, "refreshed.ts");
    poll(|| line_count(&page)).timeout(15_000).to_be(3);
    wait_for_diff_to_settle(&page);
    let blame = open_blame_option(&page);
    expect(&blame).to_be_enabled();
    blame.click();
    expect(&blame).to_have_attribute("aria-checked", "true");
    close_view_options(&page);
    poll(|| annotations(&page).count()).timeout(10_000).to_be(3);

    change_file(
        &page,
        "src/refreshed.ts",
        "alpha\nbeta changed\ngamma\ndelta\nepsilon\nzeta",
    );
    // The first change is on the same line in both texts, so it would not tell them apart.
    poll(|| line_count(&page)).timeout(10_000).to_be(6);
    wait_for_diff_to_settle(&page);
    poll(|| annotations(&page).count()).timeout(10_000).to_be(5);

    page.evaluate(
        "() => {
          window.__mockBlame = window.__blameBefore;
          delete window.__blameBefore;
        }",
    );
    close_changes(&page);
}

/// Nobody may be credited with the lines of another file.
fn late_answer() {
    let page = shared(board);
    open_changes(&page);
    // The blame of one file waits until the test lets it go. That of any other is there at once.
    page.evaluate(
        "() => {
          const git = window.electronAPI.git;
          const answerFor = (author) => ({
            lines: [1, 2].map((line) => ({
              line, hash: 'd'.repeat(40), shortHash: 'ddddddd', author, date: new Date().toISOString(),
            })),
          });
          window.__blameBefore = git.blame;
          git.blame = (request) => {
            if (!request.filePath.includes('blamed')) return Promise.resolve(answerFor('Fresh'));
            return new Promise((resolve) => {
              window.__releaseLateBlame = () => resolve(answerFor('Stale'));
            });
          };
        }",
    );

    choose_file(&page, "blamed.ts");
    poll(|| line_count(&page)).timeout(15_000).to_be(4);
    let blame = open_blame_option(&page);
    blame.click();
    expect(&blame).to_have_attribute("aria-checked", "true");
    close_view_options(&page);
    poll(|| page.evaluate("() => typeof window.__releaseLateBlame")).to_be("function");

    choose_file(&page, "switched.ts");
    poll(|| line_count(&page)).timeout(15_000).to_be(2);
    wait_for_diff_to_settle(&page);
    let blame = open_blame_option(&page);
    blame.click();
    expect(&blame).to_have_attribute("aria-checked", "true");
    close_view_options(&page);
    let fresh = annotations(&page).having_text("Fresh");
    expect(&fresh).timeout(10_000).to_have_count(2);

    // The viewer draws once more after the late answer, so what is read below is later than that answer.
    page.evaluate("() => { window.__releaseLateBlame(); }");
    change_file(&page, "src/switched.ts", "uno\ndos changed\ntres");
    poll(|| line_count(&page)).timeout(10_000).to_be(3);
    wait_for_diff_to_settle(&page);
    expect(&fresh).to_have_count(2);
    expect(&annotations(&page).having_text("Stale")).to_have_count(0);

    page.evaluate("() => { window.electronAPI.git.blame = window.__blameBefore; }");
    close_changes(&page);
}
