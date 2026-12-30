//! A comment on picked lines of a diff goes to the agent with just those lines. Without these it can carry other lines than the ones
//! picked, the text can get lost while the agent writes or while another comment is on its way, or dictation cannot reach the field.
use serde_json::{Value, json};

use crate::app::{open_app, open_app_after, settle_frames};
use crate::board::let_any_close_finish;
use crate::diff_editor::wait_for_diff_to_settle;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::{File, shared};
use crate::steps::set_timeout;
use crate::values::assert_matches;

pub const FILE: File = File::sharing(&[
    (
        "Changes panel: comments on picked lines > a line number click opens the field, a drag or shift-click widens it, and Enter sends the picked diff",
        picks_a_range,
    ),
    (
        "Changes panel: comments on picked lines > a removed line in the inline view is picked through its gutter",
        picks_a_removed_line,
    ),
    (
        "Changes panel: comments on picked lines > Shift+Enter adds a line, the field stacks once it wraps, and Escape closes it while the window stays",
        second_line_and_escape,
    ),
    (
        "Changes panel: comments on picked lines > a click away closes an empty field",
        click_away,
    ),
    (
        "Changes panel: comments on picked lines > an agent rewriting the open file keeps the pick and the unsent text",
        file_changes_meanwhile,
    ),
    (
        "Changes panel: comments on picked lines > a held comment says so",
        held_comment,
    ),
    (
        "Changes panel: comments on picked lines > other lines picked while a comment is on its way stay picked, with their field and its text",
        next_pick_while_sending,
    ),
    (
        "Changes panel: dictating a comment > push-to-talk fills the focused field and auto-submit sends it",
        dictated_comment,
    ),
]);

const SEED: &str = include_str!("seeds/changes_line_comment.js");
/// The new side of the file in the seed.
const MODIFIED: &str = "one\nTWO\nthree\nfive\nsix\n";
const SIZE: Option<(u32, u32)> = Some((1600, 1000));
/// A microphone that hums, and no question whether the page may use it.
const FAKE_MICROPHONE: &[&str] = &[
    "--use-fake-device-for-media-stream",
    "--use-fake-ui-for-media-stream",
    "--autoplay-policy=no-user-gesture-required",
];

/// The diff is drawn in one column, because the panel is too narrow for two sides.
#[track_caller]
fn make_page() -> Page {
    let how = Open {
        size: SIZE,
        ..Open::default()
    };
    let page = open_app(&how, &[SEED]);
    page.wait_for_selector("text=Kangentic", 15_000);
    lane(&page).wait_visible(10_000);
    page
}

fn lane(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
}

/// Shows the file in the Changes panel, whatever the case before left open.
#[track_caller]
fn open_picked_file(page: &Page) {
    let_any_close_finish(page);
    let dialog = page.get_by_test_id("task-detail-dialog");
    if !dialog.is_visible() {
        lane(page).locator("text=Line Comment Task").first().click();
        dialog.wait_visible(8_000);
    }
    let tree = page.get_by_test_id("changes-file-tree");
    if !tree.is_visible() {
        page.get_by_test_id("changes-toggle").click();
    }
    tree.locator("text=picked.ts").click();
    wait_for_diff_to_settle(page);
}

/// The page that the cases share, with the file open.
#[track_caller]
fn picked_file() -> Page {
    let page = Page::clone(&shared(make_page));
    open_picked_file(&page);
    page
}

/// The number of a line on the new side.
fn line_number(page: &Page, line: u32) -> Locator {
    page.locator(".editor.modified .margin-view-overlays .line-numbers")
        .get_by_text_exactly(line.to_string())
}

fn field(page: &Page) -> Locator {
    page.get_by_test_id("line-comment-field")
}

fn input(page: &Page) -> Locator {
    page.get_by_test_id("line-comment-input")
}

fn picked_lines(page: &Page) -> Locator {
    page.locator(".line-pick-line")
}

#[track_caller]
fn forget_comments(page: &Page) {
    page.evaluate("() => { window.__mockChangesCommentCalls = []; }");
}

#[track_caller]
fn sent_comments(page: &Page) -> Vec<Value> {
    page.read("() => window.__mockChangesCommentCalls ?? []", ())
}

/// Waits until one comment was sent, and gives it back.
#[track_caller]
fn one_sent_comment(page: &Page, limit: u64) -> Value {
    poll(|| sent_comments(page).len())
        .timeout(limit)
        .to_be(1_usize);
    sent_comments(page).swap_remove(0)
}

fn picks_a_range() {
    let page = picked_file();
    forget_comments(&page);

    line_number(&page, 1).click();
    expect(&field(&page)).to_be_visible();
    expect(&input(&page)).to_be_focused();
    expect(&picked_lines(&page)).not().to_have_count(0);

    // A click with Shift on a line that the field does not cover widens the pick from where it began.
    page.key_down("Shift");
    line_number(&page, 5).click();
    page.key_up("Shift");
    expect(&field(&page)).to_be_visible();

    // A drag from line 2 to line 3 picks just those two. The field waits while the button is down, so it covers nothing that the
    // drag goes to.
    let (x, y) = line_number(&page, 2).bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    expect(&field(&page)).to_have_count(0);
    let (x, y) = line_number(&page, 3).bounding_box().middle();
    page.mouse_move_in(x, y, 4);
    page.mouse_up();
    expect(&input(&page)).to_be_focused();
    input(&page).fill("Keep the old casing");
    input(&page).press("Enter");

    let sent = one_sent_comment(&page, 5_000);
    assert_eq!(sent["taskId"], "task-line-comment");
    assert_matches(
        &sent["input"],
        &json!({
            "file": "src/picked.ts", "lines": "2-3", "view": "working", "comment": "Keep the old casing",
        }),
    );
    assert_eq!(sent["input"]["diff"], "-two\n+TWO\n three");
    expect(&field(&page)).to_have_count(0);
}

fn picks_a_removed_line() {
    let page = picked_file();
    forget_comments(&page);

    // The old line 4 ("four") stands between the new lines 3 and 4, and has no number of its own.
    let removed = page.locator(".editor.modified .inline-deleted-margin-view-zone");
    expect(&removed).not().to_have_count(0);
    let four = removed.nth(1).bounding_box();
    page.mouse_click(four.x + 4.0, four.y + four.height / 2.0);

    expect(&field(&page)).to_be_visible();
    expect(&page.locator(".line-pick-deleted")).to_have_count(1);
    input(&page).fill("Why remove this?");
    input(&page).press("Enter");

    let sent = one_sent_comment(&page, 5_000);
    assert_matches(
        &sent["input"],
        &json!({ "lines": "old 4", "diff": "-four" }),
    );
}

fn second_line_and_escape() {
    let page = picked_file();
    line_number(&page, 5).click();
    let input = input(&page);
    expect(&input).to_be_focused();
    expect(&field(&page)).to_have_attribute("data-stacked", "false");
    input.press("Shift+Enter");
    input.press_sequentially("second line");
    expect(&input).to_have_value("\nsecond line");
    expect(&field(&page)).to_have_attribute("data-stacked", "true");

    input.press("Escape");
    expect(&field(&page)).to_have_count(0);
    // A window that closes can still be seen for a moment.
    let_any_close_finish(&page);
    expect(&page.get_by_test_id("task-detail-dialog")).to_be_visible();
}

fn click_away() {
    let page = picked_file();
    line_number(&page, 1).click();
    expect(&field(&page)).to_be_visible();
    page.get_by_test_id("changes-file-row")
        .having_text("picked.ts")
        .click();
    expect(&field(&page)).to_have_count(0);
}

/// Writes the file anew, as an agent does, and tells the page.
#[track_caller]
fn rewrite_file(page: &Page, text: &str) {
    page.evaluate_with(
        "(text) => {
          window.__mockGitDiff.files[0].modified = text;
          window.__mockFireDiffChanged();
        }",
        text,
    );
}

fn file_changes_meanwhile() {
    let page = picked_file();
    line_number(&page, 1).click();
    let input = input(&page);
    input.fill("half a thought");
    rewrite_file(&page, &format!("{MODIFIED}seven\n"));
    let seventh = page
        .locator(".editor.modified .line-numbers")
        .get_by_text_exactly("7");
    expect(&seventh).to_be_visible();
    expect(&input).to_have_value("half a thought");
    expect(&picked_lines(&page)).not().to_have_count(0);
    // The next case gets the file as it was.
    input.press("Escape");
    rewrite_file(&page, MODIFIED);
    expect(&seventh).to_have_count(0);
}

fn held_comment() {
    let page = picked_file();
    forget_comments(&page);
    page.evaluate("() => { window.__mockChangesCommentResult = { outcome: 'held' }; }");
    line_number(&page, 5).click();
    input(&page).fill("add a test for six");
    input(&page).press("Enter");
    let sent = one_sent_comment(&page, 5_000);
    assert_matches(&sent["input"], &json!({ "lines": "5", "diff": "+six" }));
    expect(&page.get_by_text("Held for the next agent")).to_be_visible();
    page.evaluate("() => { delete window.__mockChangesCommentResult; }");
}

fn next_pick_while_sending() {
    let page = picked_file();
    forget_comments(&page);
    page.evaluate(
        "() => {
          window.__mockChangesCommentResult = () => new Promise((resolve) => {
            window.__releaseComment = () => resolve({ outcome: 'sent' });
          });
        }",
    );
    let input = input(&page);
    // The field floats under line 5, so line 1 stays free for the next pick.
    line_number(&page, 5).click();
    input.fill("add a test for six");
    input.press("Enter");
    poll(|| sent_comments(&page).len()).to_be(1_usize);

    line_number(&page, 1).click();
    expect(&input).to_have_value("");
    input.fill("why keep one?");
    // What follows the answer runs before this timer rings.
    page.evaluate(
        "async () => {
          delete window.__mockChangesCommentResult;
          window.__releaseComment?.();
          await new Promise((resolve) => setTimeout(resolve, 0));
        }",
    );
    settle_frames(&page, 2);
    expect(&input).to_have_value("why keep one?");
    expect(&picked_lines(&page)).not().to_have_count(0);

    // The second comment goes out with the lines picked for it.
    input.press("Enter");
    let sent = || {
        page.evaluate(
            "() => (window.__mockChangesCommentCalls ?? [])
              .map((call) => `${call.input.lines}: ${call.input.comment}`)",
        )
    };
    poll(sent).to_be(json!(["5: add a test for six", "1: why keep one?"]));
    expect(&field(&page)).to_have_count(0);
}

/// The field is a plain text field, so what is dictated lands in it, and the Enter that follows sends it. The page has a browser of
/// its own, with a microphone.
fn dictated_comment() {
    set_timeout(45_000);
    let how = Open {
        size: SIZE,
        switches: FAKE_MICROPHONE,
        permissions: &["microphone"],
        ..Open::default()
    };
    let settings = json!({
        "dictation": { "enabled": true, "autoSubmit": true, "releaseBufferMs": 0 },
        "hotkeyOverrides": { "dictation.pushToTalk": "Alt+Shift+Q" },
    });
    let settings = format!("window.__mockConfigOverrides = {settings};");
    let page = open_app_after(&how, &[&settings], &[SEED]);
    lane(&page).wait_visible(15_000);
    open_picked_file(&page);

    line_number(&page, 2).click();
    expect(&input(&page)).to_be_focused();

    page.key_down("Alt");
    page.key_down("Shift");
    page.key_down("Q");
    let dictation = || {
        page.evaluate(
            "() => {
              const state = window.__zustandStores?.dictation?.getState();
              return state ? `${state.status}:${state.targetKind}` : null;
            }",
        )
    };
    poll(dictation).timeout(10_000).to_be("recording:input");
    page.key_up("Q");
    page.key_up("Shift");
    page.key_up("Alt");

    let sent = one_sent_comment(&page, 10_000);
    assert_eq!(sent["input"]["comment"], "This is a test of dictation.");
    assert_eq!(sent["input"]["lines"], "2");
}
