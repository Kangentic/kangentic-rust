//! Where a diff stands when it is opened, left, refreshed and opened again. Without these a user loses the place in the file with each
//! look at another one, and with each line that an agent writes.
//!
//! The editor draws only the lines that are on screen. So a line that is in the page tells where the file stands.
use serde::Deserialize;

use crate::app::launch_seeded;
use crate::diff_editor::{first_change_line, scroll_to_bottom, wait_for_diff_to_settle};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Page, unexpected_errors};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Changes view: diff scroll memory > first open reveals the first change centered; revisit restores scroll",
        first_change_and_back,
    ),
    (
        "Changes view: diff scroll memory > restoring a deep position onto a diff that folds stays in range and does not throw",
        deep_place_in_a_fold,
    ),
    (
        "Changes view: diff scroll memory > refolding an asymmetric diff leaves the original viewport inside its own model",
        old_side_in_a_fold,
    ),
    (
        "Changes view: diff scroll memory > revisiting a file restores the deep position it was left at",
        deep_place,
    ),
    (
        "Changes view: diff scroll memory > revisiting a file whose deleted block sits above the saved position restores that position",
        below_deleted_lines,
    ),
    (
        "Changes view: diff scroll memory > a same-file refresh keeps the first visible line while the new diff computes",
        refresh_keeps_the_line,
    ),
    (
        "Changes view: diff scroll memory > a same-file refresh keeps the lines opened in a folded region",
        refresh_keeps_opened_lines,
    ),
    (
        "Changes view: diff scroll memory > switching to a file with identical text still reveals its own first change",
        same_text_in_two_files,
    ),
]);

const TOP_TOKEN: &str = "TOP_OF_FILE_TOKEN_AAA";
const MID_TOKEN: &str = "MID_CHANGE_TOKEN_ZZZ";
const DELTA_TAIL_TOKEN: &str = "DELTA_TAIL_TOKEN_QQQ";
const GAMMA_TAIL_TOKEN: &str = "GAMMA_TAIL_TOKEN_WWW";

/// The line on the new side where the first change of each file of the seed begins.
const BETA_CHANGE: i64 = 2;
const DELTA_CHANGE: i64 = 5;
const GAMMA_CHANGE: i64 = 11;
const TWIN_CHANGE: i64 = 650;
/// The lines after it are gone, so the editor names the one before them.
const EPSILON_CHANGE: i64 = 800;
/// A line below those that are gone.
const EPSILON_ANCHOR: i64 = 1_200;

/// The height of a line, which the app sets.
const LINE_HEIGHT: f64 = 18.0;
/// About a line, because browsers of two systems do not draw to the pixel alike.
const ONE_LINE: f64 = 20.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scroll {
    top: f64,
    /// All of the text, or -1 without an editor.
    height: f64,
    view_height: f64,
}

/// What the old side of the diff says of itself.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldSide {
    line_count: i64,
    last_visible_line: i64,
    visible_ranges: i64,
    has_thrown: bool,
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn view_lines(page: &Page, words: &str) -> Locator {
    page.locator(".view-line").having_text(words)
}

fn folds(page: &Page) -> Locator {
    page.locator(".diff-hidden-lines")
}

/// The app with the task's changes open, on the first file.
#[track_caller]
fn open_changes() -> Page {
    // The page loads the editor for the first time here, and then waits for several diffs.
    set_timeout(45_000);
    let page = launch_seeded(include_str!("seeds/changes_diff_scroll_memory.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Diff Scroll Task")
        .first()
        .click();
    dialog(&page).wait_visible(5_000);
    page.get_by_test_id("changes-toggle").click();
    page.get_by_test_id("diff-editor-area").wait_visible(10_000);
    page.locator(".view-line").first().wait_visible(10_000);
    page
}

/// The same, once the diff of the first file is done.
#[track_caller]
fn open_settled_changes() -> Page {
    let page = open_changes();
    wait_for_diff_to_settle(&page);
    page
}

#[track_caller]
fn close_task(page: &Page) {
    // Escape would go to the editor, which can have the focus.
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

#[track_caller]
fn choose_file(page: &Page, name: &str) {
    page.locator("button").having_text(name).click();
}

/// Waits until the editor has the diff of the file whose first change is on this line, and has nothing left to work out. Its first
/// diff moves the file to that change, so a test that scrolls before would be moved away again.
#[track_caller]
fn wait_for_diff_of(page: &Page, change: i64) {
    poll(|| first_change_line(page))
        .timeout(10_000)
        .to_be(change);
    wait_for_diff_to_settle(page);
}

/// Goes to the small file, which keeps the place of the one before.
#[track_caller]
fn leave_for_beta(page: &Page) {
    choose_file(page, "beta.ts");
    expect(&view_lines(page, "const b = 2;"))
        .timeout(10_000)
        .to_be_visible();
    wait_for_diff_of(page, BETA_CHANGE);
}

#[track_caller]
fn expect_no_errors() {
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

#[track_caller]
fn scroll(page: &Page) -> Scroll {
    page.read(
        "() => {
          const side = window.__monaco?.editor.getDiffEditors()[0]?.getModifiedEditor();
          if (!side) return { top: -1, height: -1, viewHeight: -1 };
          return {
            top: side.getScrollTop(), height: side.getScrollHeight(), viewHeight: side.getLayoutInfo().height,
          };
        }",
        (),
    )
}

/// Waits until the new side stands further down than this.
#[track_caller]
fn wait_until_below(page: &Page, top: f64) {
    poll(|| scroll(page).top)
        .timeout(10_000)
        .until(|seen| *seen > top);
}

/// The first line on screen, or -1 without an editor.
#[track_caller]
fn first_visible_line(page: &Page) -> i64 {
    page.read(
        "() => window.__monaco?.editor.getDiffEditors()[0]
          ?.getModifiedEditor().getVisibleRanges()[0]?.startLineNumber ?? -1",
        (),
    )
}

#[track_caller]
fn is_on_screen(page: &Page, line: i64) -> bool {
    page.read(
        "(line) => {
          const side = window.__monaco?.editor.getDiffEditors()[0]?.getModifiedEditor();
          const ranges = side?.getVisibleRanges() ?? [];
          return ranges.some((range) => range.startLineNumber <= line && line <= range.endLineNumber);
        }",
        line,
    )
}

#[track_caller]
fn line_count(page: &Page) -> i64 {
    page.read(
        "() => window.__monaco?.editor.getDiffEditors()[0]
          ?.getModifiedEditor().getModel()?.getLineCount() ?? -1",
        (),
    )
}

/// Where a line begins, once it has stood still for three frames. The editor moves its lines a frame after a fold, so one look can
/// come in the middle of it. It answers with what it saw last after three seconds.
#[track_caller]
fn top_of_line(page: &Page, line: i64) -> f64 {
    page.read(
        "(line) => new Promise((resolve) => {
          const side = window.__monaco?.editor.getDiffEditors()[0]?.getModifiedEditor();
          if (!side) {
            resolve(-1);
            return;
          }
          const end = performance.now() + 3000;
          let last = side.getTopForLineNumber(line);
          let still = 0;
          const look = () => {
            const top = side.getTopForLineNumber(line);
            still = top === last ? still + 1 : 0;
            last = top;
            if (still >= 3 || performance.now() > end) resolve(top);
            else requestAnimationFrame(look);
          };
          requestAnimationFrame(look);
        })",
        line,
    )
}

/// Scrolls to the top, lets the editor draw there, and gives the middle of the lower edge of the first fold on screen. All in one
/// step, so that no frame comes between the drawing and the look.
#[track_caller]
fn first_fold_edge(page: &Page) -> Option<[f64; 2]> {
    page.read(
        "() => new Promise((resolve) => {
          const side = window.__monaco?.editor.getDiffEditors()[0]?.getModifiedEditor();
          if (!side) {
            resolve(null);
            return;
          }
          side.setScrollTop(0);
          requestAnimationFrame(() => requestAnimationFrame(() => {
            const editor = document.querySelector('.monaco-diff-editor .editor.modified')?.getBoundingClientRect();
            if (!editor) {
              resolve(null);
              return;
            }
            const edges = [...document.querySelectorAll('.monaco-diff-editor .diff-hidden-lines .bottom')]
              .map((edge) => edge.getBoundingClientRect())
              .filter((box) => box.width > 0 && box.height > 0)
              .map((box) => [box.left + box.width / 2, box.top + box.height / 2])
              .filter(([, y]) => y > editor.top && y < editor.bottom)
              .sort(([, one], [, other]) => one - other);
            resolve(edges[0] ?? null);
          }));
        })",
        (),
    )
}

/// The editor moves the old side by itself, along with the new one. To ask it for its lines goes the way that throws when it was
/// moved past its end.
#[track_caller]
fn old_side(page: &Page) -> OldSide {
    page.read(
        "() => {
          const nothing = { lineCount: -1, lastVisibleLine: -1, visibleRanges: -1, hasThrown: false };
          const side = window.__monaco?.editor.getDiffEditors()[0]?.getOriginalEditor();
          if (!side) return nothing;
          try {
            const ranges = side.getVisibleRanges();
            return {
              lineCount: side.getModel()?.getLineCount() ?? -1,
              lastVisibleLine: Math.max(0, ...ranges.map((range) => range.endLineNumber)),
              visibleRanges: ranges.length,
              hasThrown: false,
            };
          } catch {
            return { ...nothing, hasThrown: true };
          }
        }",
        (),
    )
}

/// Folds the unchanged lines or shows them, by the menu of the diff.
#[track_caller]
fn set_folding(page: &Page, is_on: bool) {
    let options = page.get_by_test_id("diff-view-options");
    let menu = page.get_by_test_id("diff-view-options-menu");
    let wanted = is_on.to_string();
    options.click();
    menu.wait_visible(5_000);
    let item = menu.get_by_test_id("diff-collapse-unchanged");
    item.wait_visible(5_000);
    if item.get_attribute("aria-checked").as_deref() != Some(wanted.as_str()) {
        item.click();
        expect(&item).to_have_attribute("aria-checked", &wanted);
    }
    // The menu stays open after a choice. Its own button closes it, because Escape is also a key of the task's window.
    options.click();
    menu.wait_hidden(5_000);
}

/// Without it, a test would look at the lines before they are folded.
#[track_caller]
fn wait_for_folds(page: &Page) {
    poll(|| folds(page).count())
        .timeout(10_000)
        .until(|count| *count > 0);
}

/// Adds a line at the end of a file, and says so to the page as the watcher of files does.
#[track_caller]
fn add_line(page: &Page, path: &str, line: &str) {
    page.evaluate_with(
        r"([path, line]) => {
          const entry = window.__mockGitDiff.files.find((file) => file.path === path);
          if (!entry) throw new Error('the seed has no file ' + path);
          entry.modified += '\n' + line;
          window.__mockFireDiffChanged();
        }",
        [path, line],
    );
}

/// Leaves a file at its end, looks at another one, and comes back. Gives the place it was left at and the one it came back to.
#[track_caller]
fn leave_at_the_end_and_return(page: &Page, name: &str, change: i64) -> (f64, f64) {
    choose_file(page, name);
    wait_for_diff_of(page, change);
    scroll_to_bottom(page);
    wait_until_below(page, 1_000.0);
    let left_at = scroll(page).top;

    choose_file(page, "beta.ts");
    wait_for_diff_of(page, BETA_CHANGE);

    choose_file(page, name);
    wait_for_diff_of(page, change);
    (left_at, scroll(page).top)
}

fn first_change_and_back() {
    let page = open_changes();
    let middle = view_lines(&page, MID_TOKEN);
    let top = view_lines(&page, TOP_TOKEN);
    expect(&middle).timeout(10_000).to_be_visible();
    expect(&top).to_have_count(0);

    // Another place than the one that a first look goes to.
    middle.click();
    page.press("Control+Home");
    // Both sides have it.
    expect(&top.first()).timeout(10_000).to_be_visible();

    choose_file(&page, "beta.ts");
    expect(&view_lines(&page, "const b = 2;"))
        .timeout(10_000)
        .to_be_visible();
    choose_file(&page, "alpha.ts");
    expect(&top.first()).timeout(10_000).to_be_visible();
    expect(&middle).to_have_count(0);
    close_task(&page);
}

fn deep_place_in_a_fold() {
    let page = open_changes();
    choose_file(&page, "delta.ts");
    view_lines(&page, "delta line").first().wait_visible(10_000);
    // All 3000 lines are shown, so there is far to scroll.
    poll(|| scroll(&page).height)
        .timeout(10_000)
        .until(|height| *height > 15_000.0);
    wait_for_diff_of(&page, DELTA_CHANGE);

    scroll_to_bottom(&page);
    expect(&view_lines(&page, DELTA_TAIL_TOKEN).first())
        .timeout(10_000)
        .to_be_visible();
    wait_until_below(&page, 1_000.0);

    // The lines are folded while another file is open. So the place that was kept is far below the end of the folded file.
    leave_for_beta(&page);
    set_folding(&page, true);
    choose_file(&page, "delta.ts");
    view_lines(&page, "delta").first().wait_visible(10_000);
    wait_for_folds(&page);
    wait_for_diff_of(&page, DELTA_CHANGE);

    let is_in_range = || {
        let seen = scroll(&page);
        let lowest = (seen.height - seen.view_height).max(0.0);
        seen.height >= 0.0 && seen.top <= lowest + ONE_LINE
    };
    poll(is_in_range).timeout(10_000).to_be(true);
    expect_no_errors();

    set_folding(&page, false);
    close_task(&page);
}

/// The editor moves the old side as far down as the new one, which is twice as long here.
fn old_side_in_a_fold() {
    let page = open_changes();
    choose_file(&page, "gamma.ts");
    view_lines(&page, "gammaAdded").first().wait_visible(10_000);
    wait_for_diff_of(&page, GAMMA_CHANGE);

    scroll_to_bottom(&page);
    expect(&view_lines(&page, GAMMA_TAIL_TOKEN).first())
        .timeout(10_000)
        .to_be_visible();
    wait_until_below(&page, 1_000.0);

    // To come back then folds the file and goes to the place that was kept, both at once.
    leave_for_beta(&page);
    set_folding(&page, true);
    choose_file(&page, "gamma.ts");
    view_lines(&page, "gamma").first().wait_visible(10_000);
    wait_for_folds(&page);
    wait_for_diff_of(&page, GAMMA_CHANGE);

    // Before it is drawn the old side has no line on screen, which would look like one that is in range.
    let seen = poll(|| old_side(&page))
        .timeout(10_000)
        .until(|side| side.visible_ranges > 0);
    assert!(!seen.has_thrown, "the old side threw: {seen:?}");
    assert!(seen.line_count > 0, "the old side has no text: {seen:?}");
    assert!(
        seen.last_visible_line <= seen.line_count,
        "the old side shows a line after its last: {seen:?}"
    );
    expect_no_errors();

    set_folding(&page, false);
    close_task(&page);
}

/// This file has only new lines, so its place can be reached before its diff is there too.
fn deep_place() {
    let page = open_settled_changes();
    let (left_at, back_at) = leave_at_the_end_and_return(&page, "gamma.ts", GAMMA_CHANGE);
    assert!(
        (back_at - left_at).abs() <= ONE_LINE,
        "it was left at {left_at} and came back to {back_at}"
    );
    expect_no_errors();
    close_task(&page);
}

/// The lines that are gone are drawn once the diff is there. Until then the file is shorter, and its end cannot be reached.
fn below_deleted_lines() {
    let page = open_settled_changes();
    let (left_at, back_at) = leave_at_the_end_and_return(&page, "epsilon.ts", EPSILON_CHANGE);
    // The 1700 lines of the new side are not enough to come this far down.
    assert!(
        left_at > 1_700.0 * LINE_HEIGHT,
        "it was left at {left_at}, where the lines that are gone do not count"
    );
    assert!(
        (back_at - left_at).abs() <= ONE_LINE,
        "it was left at {left_at} and came back to {back_at}"
    );
    expect_no_errors();
    close_task(&page);
}

/// Between the new text and its diff the lines that are gone are not drawn, so the same place in pixels is another line. A user would
/// see the text jump for as long as the diff takes.
fn refresh_keeps_the_line() {
    let page = open_settled_changes();
    choose_file(&page, "epsilon.ts");
    wait_for_diff_of(&page, EPSILON_CHANGE);

    // The look comes right after the new text is in the editor, and before its diff, which is worked out elsewhere.
    page.evaluate_with(
        "(line) => {
          const editor = window.__monaco.editor.getDiffEditors()[0];
          const side = editor.getModifiedEditor();
          side.setScrollTop(side.getTopForLineNumber(line));
          window.__diffResultsAfterSwap = 0;
          side.onDidChangeModel(() => {
            if (side.getModel() === null || window.__firstLineAfterSwap !== undefined) return;
            queueMicrotask(() => {
              window.__firstLineAfterSwap = side.getVisibleRanges()[0]?.startLineNumber ?? -1;
            });
          });
          editor.onDidUpdateDiff(() => {
            if (window.__firstLineAfterSwap !== undefined && editor.getLineChanges() !== null) {
              window.__diffResultsAfterSwap += 1;
            }
          });
        }",
        EPSILON_ANCHOR,
    );
    poll(|| first_visible_line(&page)).to_be(EPSILON_ANCHOR);

    add_line(&page, "epsilon.ts", "// refreshed below the viewport");
    poll(|| page.evaluate("() => window.__firstLineAfterSwap ?? null"))
        .timeout(10_000)
        .to_be(EPSILON_ANCHOR);
    wait_for_diff_to_settle(&page);
    poll(|| first_visible_line(&page)).to_be(EPSILON_ANCHOR);
    let diffs = page.evaluate("() => window.__diffResultsAfterSwap");
    assert_eq!(diffs, 1, "one refresh is worked out once");
    expect_no_errors();
    close_task(&page);
}

/// The opened lines are above the change and push it down. So the place of the change tells whether they are still open.
fn refresh_keeps_opened_lines() {
    let page = open_settled_changes();
    choose_file(&page, "epsilon.ts");
    wait_for_diff_of(&page, EPSILON_CHANGE);
    set_folding(&page, true);
    poll(|| {
        page.locator(".monaco-diff-editor .diff-hidden-lines")
            .count()
    })
    .timeout(10_000)
    .until(|count| *count > 0);
    wait_for_diff_to_settle(&page);
    let folded_top = top_of_line(&page, EPSILON_CHANGE);

    // A click on the lower edge of a fold opens 20 lines. It can come while the editor still draws the fold in its old place, and then
    // it opens nothing. So this looks first, and clicks again only while nothing is open.
    let is_opened = || {
        if top_of_line(&page, EPSILON_CHANGE) - folded_top > 10.0 * LINE_HEIGHT {
            return true;
        }
        if let Some([x, y]) = first_fold_edge(&page) {
            page.mouse_click(x, y);
        }
        false
    };
    poll(is_opened).timeout(20_000).to_be(true);
    let opened_top = top_of_line(&page, EPSILON_CHANGE);

    let lines_before = line_count(&page);
    add_line(&page, "epsilon.ts", "// refreshed again");
    poll(|| line_count(&page))
        .timeout(10_000)
        .to_be(lines_before + 1);
    wait_for_diff_to_settle(&page);
    // The new line is below the change, so it does not move it.
    poll(|| (top_of_line(&page, EPSILON_CHANGE) - opened_top).abs())
        .timeout(10_000)
        .until(|moved| *moved <= LINE_HEIGHT);
    expect_no_errors();

    set_folding(&page, false);
    close_task(&page);
}

/// The second file is a first look, so it has to go to its own first change and not stay where the first one was left.
fn same_text_in_two_files() {
    let page = open_settled_changes();
    choose_file(&page, "twin-one.ts");
    wait_for_diff_of(&page, TWIN_CHANGE);
    scroll_to_bottom(&page);
    wait_until_below(&page, 850.0 * LINE_HEIGHT);
    assert!(
        !is_on_screen(&page, TWIN_CHANGE),
        "the end of the first file shows its change"
    );

    // The diffs of the two are the same, so only the place tells that the second file is there. The wait for its diff comes after that.
    choose_file(&page, "twin-two.ts");
    poll(|| is_on_screen(&page, TWIN_CHANGE))
        .timeout(10_000)
        .to_be(true);
    wait_for_diff_to_settle(&page);
    assert!(
        is_on_screen(&page, TWIN_CHANGE),
        "the second file did not stay on its first change"
    );
    expect_no_errors();
    close_task(&page);
}
