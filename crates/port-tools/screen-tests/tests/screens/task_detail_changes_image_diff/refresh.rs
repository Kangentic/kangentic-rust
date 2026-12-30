//! The files change while a picture is on screen, and the keys go from a picture to a text and back.
use serde_json::{Value, json};

use super::files::{BLUE_PNG, RED_PNG, added_png, bytes_of, code, png, usual_png};
use super::{
    asked_for, board, board_with_changes, choose, close_changes, dimensions, expect_chosen,
    expect_unchanged_answer, image_view, layout_toggle, open_changes, picture, placeholder,
    spinner,
};
use crate::app::settle_frames;
use crate::diff_editor::{first_change_line, scroll_to_bottom};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::steps::set_timeout;

pub fn same_size_other_pixels() {
    // The text of a picture is empty, before and after. Its size and its dimensions stay too, so only the pixels tell.
    assert_eq!(bytes_of(BLUE_PNG).len(), bytes_of(RED_PNG).len());
    assert_ne!(BLUE_PNG, RED_PNG);
    let source = |base64: &str| format!("data:image/png;base64,{base64}");

    let path = "shots/regenerated.png";
    let file = png(path, json!({ "modifiedImageBase64": RED_PNG }));
    let page = board_with_changes(&[file], path);
    let after = picture(&page, "after");
    expect(&after)
        .timeout(8_000)
        .to_have_attribute("src", source(RED_PNG));
    expect(&dimensions(&page, "after")).to_have_text("24 x 16");

    page.evaluate_with(
        "(base64) => {
          window.__mockGitDiff.files[0].modifiedImageBase64 = base64;
          window.__mockFireDiffChanged();
        }",
        BLUE_PNG,
    );
    expect(&after)
        .timeout(8_000)
        .to_have_attribute("src", source(BLUE_PNG));
    expect(&dimensions(&page, "after")).to_have_text("24 x 16");
    close_changes(&page);
}

/// Where the only change of the long file is. No other file has one there.
const CHANGED_LINE: usize = 100;
const CHANGED_TEXT: &str = "FIRST_HUNK_TOKEN_AAA";
const LAST_TEXT: &str = "TAIL_OF_FILE_TOKEN_ZZZ";

/// 400 lines, which is far more than the pane shows. The editor draws only the lines in view, so the one that is there says to which
/// place it went.
fn long_file(path: &str) -> Value {
    let mut lines: Vec<String> = (1..400)
        .map(|line| format!("// filler line {line}"))
        .collect();
    lines.push(format!("// {LAST_TEXT} 400"));
    let original = lines.join("\n");
    lines[CHANGED_LINE - 1] = format!(r#"const value = "{CHANGED_TEXT}";"#);
    code(path, &original, &lines.join("\n"))
}

fn lines_with(page: &Page, text: &str) -> Locator {
    page.locator(".view-line").having_text(text)
}

#[track_caller]
fn expect_line(page: &Page, text: &str) {
    expect(&lines_with(page, text).first())
        .timeout(10_000)
        .to_be_visible();
}

/// Waits until the editor has worked out the change of the long file.
#[track_caller]
fn expect_change_of_long_file(page: &Page) {
    poll(|| usize::try_from(first_change_line(page)).ok())
        .timeout(10_000)
        .to_be(Some(CHANGED_LINE));
}

/// Leaves the long file, which is open, at its end.
#[track_caller]
fn scroll_long_file_to_its_end(page: &Page) {
    expect_change_of_long_file(page);
    expect_line(page, CHANGED_TEXT);
    scroll_to_bottom(page);
    expect_line(page, LAST_TEXT);
}

const TEXT_WITHOUT_CHANGE: &str = "a-unchanged.ts";
const PICTURE: &str = "b-shot.png";

/// Leaves the long file at its end, then opens the panel anew on `chosen`, which has read none of the files yet. The app still
/// remembers how far the long one was scrolled.
#[track_caller]
fn remember_the_end_of(long_path: &str, chosen: &str) -> Page {
    let line = "const unchanged = 1;\n";
    let unchanged = code(TEXT_WITHOUT_CHANGE, line, line);
    let [shot, long] = [usual_png(PICTURE), long_file(long_path)];
    // The long one is first here, so that the panel chooses it by itself. After two choices in a row the editor could take the
    // changes of the file before for its own.
    let long_first = [long.clone(), unchanged.clone(), shot.clone()];
    let page = board_with_changes(&long_first, long_path);
    scroll_long_file_to_its_end(&page);
    // Going to another text is what keeps the place.
    choose(&page, TEXT_WITHOUT_CHANGE);
    expect_line(&page, "const unchanged");
    close_changes(&page);
    open_changes(&page, &[unchanged, shot, long], chosen);
    page
}

/// Holds the next text back that the page asks for.
#[track_caller]
fn hold_the_next_text(page: &Page) {
    page.evaluate("() => { window.__mockGitFileContentDeferred = true; }");
}

/// How many changes the editor has worked out: -1 before it has any answer, and `None` without an editor.
#[track_caller]
fn change_count(page: &Page) -> Option<i64> {
    page.read(
        "() => {
          const editor = window.__monaco?.editor.getDiffEditors()[0];
          return editor ? editor.getLineChanges()?.length ?? -1 : null;
        }",
        Value::Null,
    )
}

/// Lets the held text through once the app has its editor and that has compared two empty texts. A text that comes earlier would use up
/// a wish to go to a change before there is one, and hide what these cases are about.
#[track_caller]
fn let_the_text_through(page: &Page) {
    poll(|| change_count(page).is_some())
        .timeout(10_000)
        .to_be(true);
    // The app gets the editor one drawing after the spinner went.
    expect(&spinner(page)).timeout(10_000).to_have_count(0);
    settle_frames(page, 2);
    poll(|| change_count(page))
        .timeout(10_000)
        .to_be(Some(0_i64));
    page.evaluate("() => { window.__mockGitFileContentResolve(); }");
    // With the changes of the long file the editor has also gone wherever it goes.
    expect_change_of_long_file(page);
}

pub fn no_request_is_left_behind() {
    set_timeout(45_000);
    let long_path = "c-long.ts";
    let page = remember_the_end_of(long_path, TEXT_WITHOUT_CHANGE);
    expect_line(&page, "const unchanged");

    // The key asks the next file to begin at its first change, and a picture has none.
    page.press("Alt+ArrowDown");
    expect_chosen(&page, PICTURE);
    expect(&image_view(&page)).timeout(8_000).to_be_visible();

    // A click asks for nothing, so the long file is where it was left.
    hold_the_next_text(&page);
    choose(&page, long_path);
    let_the_text_through(&page);
    expect_line(&page, LAST_TEXT);
    expect(&lines_with(&page, CHANGED_TEXT)).to_have_count(0);
    close_changes(&page);
}

/// The other side of the case above: here the key does lead into the long file, so there is a wish, and it wins over the place that the
/// app remembers.
pub fn request_waits_for_the_text() {
    set_timeout(45_000);
    let long_path = "c-long-control.ts";
    let page = remember_the_end_of(long_path, PICTURE);
    expect(&image_view(&page)).timeout(10_000).to_be_visible();

    hold_the_next_text(&page);
    page.press("Alt+ArrowDown");
    expect_chosen(&page, long_path);
    let_the_text_through(&page);
    expect_line(&page, CHANGED_TEXT);
    expect(&lines_with(&page, LAST_TEXT)).to_have_count(0);
    close_changes(&page);
}

/// Here the text is known at once, and the editor has not compared anything yet. The key goes back, so that the long file can be the first
/// one again. Its only change is also its last.
pub fn request_reaches_a_known_text() {
    set_timeout(45_000);
    let [long_path, shot, other] = ["d-cached-long.ts", "e-cached-shot.png", "f-cached-other.ts"];
    let line = "const other = 1;\n";
    let files = [
        long_file(long_path),
        usual_png(shot),
        code(other, line, line),
    ];
    let page = board_with_changes(&files, long_path);
    scroll_long_file_to_its_end(&page);
    choose(&page, other);
    expect_line(&page, "const other");
    choose(&page, shot);
    expect(&image_view(&page)).timeout(10_000).to_be_visible();

    page.press("Alt+ArrowUp");
    expect_chosen(&page, long_path);
    expect_change_of_long_file(&page);
    expect_line(&page, CHANGED_TEXT);
    expect(&lines_with(&page, LAST_TEXT)).to_have_count(0);
    close_changes(&page);
}

pub fn unchanged_picture() {
    let path = "shots/unchanged.png";
    let page = board_with_changes(&[usual_png(path)], path);
    let after = picture(&page, "after");
    expect(&after).timeout(8_000).to_be_visible();
    let painted = after.get_attribute("src").expect("a picture has a source");
    assert!(
        painted.starts_with("data:image/png;base64,"),
        "it is {painted}"
    );

    // The first time there is nothing to compare with, so the page gets the bytes.
    let asked = asked_for(&page, path);
    assert!(!asked.is_empty(), "nobody asked for the picture");
    let known = asked[0].known.as_ref();
    assert!(known.is_none_or(|known| known.original.is_none()));
    assert_eq!(
        asked[0].kinds,
        json!({ "original": "bytes", "modified": "bytes" })
    );

    page.evaluate("() => { window.__mockFireDiffChanged(); }");
    expect_unchanged_answer(&page, path, asked.len());
    expect(&after).to_have_attribute("src", painted);
    expect(&dimensions(&page, "after")).to_have_text("40 x 80");
    close_changes(&page);
}

/// Holds the next picture back that the page asks for.
#[track_caller]
fn hold_the_next_picture(page: &Page) {
    page.evaluate(
        "() => {
          window.__mockGitFileImageResolve = undefined;
          window.__mockGitFileImageDeferred = true;
        }",
    );
}

#[track_caller]
fn let_the_picture_through(page: &Page) {
    poll(|| page.evaluate("() => typeof window.__mockGitFileImageResolve === 'function'"))
        .timeout(8_000)
        .to_be(true);
    page.evaluate("() => { window.__mockGitFileImageResolve(); }");
}

pub fn layout_toggle_waits_for_the_picture() {
    let first = "shots/toggle-pair-one.png";
    let added = "shots/toggle-added.png";
    let second = "shots/toggle-pair-two.png";
    let files = [usual_png(first), added_png(added), usual_png(second)];
    let page = board_with_changes(&files, first);
    let toggle = layout_toggle(&page);
    let spinner = spinner(&page);
    let after = picture(&page, "after");
    expect(&after).timeout(8_000).to_be_visible();
    expect(&toggle).to_be_visible();

    // It belongs to the pair on screen until the next picture is there, which has one side only.
    hold_the_next_picture(&page);
    choose(&page, added);
    expect_chosen(&page, added);
    expect(&spinner).to_be_visible();
    expect(&toggle).to_be_visible();
    let_the_picture_through(&page);
    expect(&picture(&page, "single"))
        .timeout(8_000)
        .to_be_visible();
    expect(&toggle).to_have_count(0);

    hold_the_next_picture(&page);
    choose(&page, second);
    expect_chosen(&page, second);
    expect(&spinner).to_be_visible();
    expect(&toggle).to_have_count(0);
    let_the_picture_through(&page);
    expect(&after).timeout(8_000).to_be_visible();
    expect(&toggle).to_be_visible();
    close_changes(&page);
}

pub fn emptied_svg() {
    // An empty file was read, and is no picture. Only a read that fails is one that could not be read.
    let path = "assets/emptied.svg";
    let page = board();
    open_changes(&page, &[super::files::emptied_svg(path)], path);
    let toggle = page.get_by_test_id("diff-svg-preview");
    expect(&toggle).timeout(8_000).to_be_visible();
    toggle.click();
    expect(&picture(&page, "before"))
        .timeout(8_000)
        .to_be_visible();
    let after = placeholder(&page, "after");
    expect(&after).to_have_attribute("data-reason", "undecodable");
    expect(&after).to_contain_text("Not image data");
    close_changes(&page);
}
