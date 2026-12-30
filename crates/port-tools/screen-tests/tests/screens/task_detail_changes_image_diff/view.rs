//! What the view of a changed picture shows, and what it says when a picture is not there.
use serde_json::{Value, json};

use super::files::{
    BEFORE_PNG, BEFORE_PNG_REENCODED, added_png, base64_of, binary_svg as svg_as_binary, png, svg,
    usual_png,
};
use super::{
    board, board_with_changes, choose, close_changes, dialog, dimensions, expect_chosen,
    expect_status, image_view, layout_toggle, mode_button, open_changes, picture, pixel_stat,
    placeholder, spinner,
};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;

/// In bytes. The app shows a picture up to 10 MB.
const TOO_LARGE: u64 = 11 * 1024 * 1024;
const NO_PICTURE_TEXT: &str = "text=Binary file - cannot display diff";

/// The three ways to compare that need both pictures.
#[track_caller]
fn expect_no_comparison(page: &Page) {
    for mode in ["slider", "overlay", "diff"] {
        expect(&mode_button(page, mode)).to_be_disabled();
    }
}

pub fn both_pictures() {
    let page = board_with_changes(&[usual_png("shots/home.png")], "shots/home.png");
    let view = image_view(&page);
    expect(&view).timeout(8_000).to_be_visible();
    expect(&page.locator(NO_PICTURE_TEXT)).to_have_count(0);
    expect(&picture(&page, "before")).to_be_visible();
    expect(&picture(&page, "after")).to_be_visible();

    expect(&dimensions(&page, "before")).to_have_text("40 x 60");
    expect(&dimensions(&page, "after")).to_have_text("40 x 80");
    // Only the new ones are marked as changed.
    expect(&dimensions(&page, "after")).to_have_class(pattern("text-modified", ""));
    expect(&dimensions(&page, "before"))
        .not()
        .to_have_class(pattern("text-modified", ""));
    // From 135 bytes to 158.
    expect(&page.get_by_test_id("diff-image-size-delta")).to_have_text("+23 B");

    let stage = page.get_by_test_id("diff-image-stage");
    expect(&stage.get_by_test_id("diff-image-info")).to_have_count(0);
    expect(&view.locator(r#":scope > [data-testid="diff-image-info"]"#)).to_have_count(1);

    // Of the toolbar only the layout is about pictures.
    expect(&layout_toggle(&page)).to_be_visible();
    expect(&page.get_by_test_id("diff-prev-change")).to_have_count(0);
    expect(&page.get_by_test_id("diff-view-options")).to_have_count(0);
    close_changes(&page);
}

#[track_caller]
fn top_of_the_diff(page: &Page) -> f64 {
    page.get_by_test_id("diff-editor-area")
        .evaluate("(area) => area.getBoundingClientRect().top")
        .as_f64()
        .expect("a number of pixels")
}

pub fn one_canvas_for_both() {
    let page = board_with_changes(&[usual_png("shots/modes.png")], "shots/modes.png");
    let view = image_view(&page);
    expect(&view).timeout(8_000).to_be_visible();
    let top_before = top_of_the_diff(&page);
    let after_layer = page.get_by_test_id("diff-image-after-layer");

    mode_button(&page, "slider").click();
    expect(&view).to_have_attribute("data-mode", "slider");
    // The toolbar has lost its layout toggle, and its row stays as high as it was.
    let moved = (top_of_the_diff(&page) - top_before).abs();
    assert!(moved < 2.0, "the pane moved by {moved}");
    expect(&page.get_by_test_id("diff-image-composite")).to_be_visible();
    expect(&layout_toggle(&page)).to_have_count(0);
    page.get_by_test_id("diff-image-slider").fill("25");
    poll(|| after_layer.evaluate("(layer) => layer.style.clipPath"))
        .to_be("inset(0px 0px 0px 25%)");

    mode_button(&page, "overlay").click();
    expect(&view).to_have_attribute("data-mode", "overlay");
    page.get_by_test_id("diff-image-overlay-opacity").fill("80");
    poll(|| after_layer.evaluate("(layer) => layer.style.opacity")).to_be("0.8");

    mode_button(&page, "diff").click();
    expect(&view).to_have_attribute("data-mode", "diff");
    expect_status(&page, "done");
    // Both fit on 40 by 80 pixels, which are 3,200. The block is 4 rows lower, so 2 bands of 4 by 30 differ, which are 240. Only the
    // new one has the 20 rows of 40 below, which are 800.
    let stat = pixel_stat(&page);
    expect(&stat).to_have_text("32.5% of pixels changed");
    expect(&stat).to_have_accessible_description(pattern(r"^1,?040 of 3,?200 pixels differ$", ""));
    expect(&page.get_by_test_id("diff-image-diff-mask")).to_be_visible();
    let stage = page.get_by_test_id("diff-image-stage");
    expect(&stage.get_by_test_id("diff-image-pixel-stat")).to_have_count(0);

    mode_button(&page, "side-by-side").click();
    expect(&layout_toggle(&page)).to_be_visible();
    close_changes(&page);
}

pub fn mode_stays_across_files() {
    let files = [
        usual_png("shots/a.png"),
        png(
            "shots/b.png",
            json!({ "modifiedImageBase64": BEFORE_PNG_REENCODED }),
        ),
    ];
    let page = board_with_changes(&files, "shots/a.png");
    let view = image_view(&page);
    expect(&view).timeout(8_000).to_be_visible();
    mode_button(&page, "diff").click();
    expect_status(&page, "done");

    // A picture has no lines to step through, so the key goes to the next file.
    page.press("Alt+ArrowDown");
    expect_chosen(&page, "shots/b.png");
    expect(&view).to_have_attribute("data-mode", "diff");
    expect_status(&page, "done");
    expect(&pixel_stat(&page)).to_have_text("No pixel changes");
    // The bytes are others, and so many more.
    expect(&page.get_by_test_id("diff-image-size-delta")).to_be_visible();
    close_changes(&page);
}

pub fn one_side_alone() {
    let deleted = json!({
        "path": "shots/old.png", "status": "D", "binary": true, "originalImageBase64": BEFORE_PNG,
    });
    let page = board_with_changes(&[added_png("shots/new.png"), deleted], "shots/new.png");
    let single = picture(&page, "single");
    let after = page.get_by_test_id("diff-image-info-after");
    expect(&single).timeout(8_000).to_be_visible();
    expect(&page.get_by_test_id("diff-image-info-before")).to_have_count(0);
    expect(&dimensions(&page, "after")).to_have_text("30 x 30");
    expect(&after).not().to_contain_text("After");
    expect(&page.get_by_test_id("diff-image-modes")).to_have_count(0);
    expect(&layout_toggle(&page)).to_have_count(0);

    choose(&page, "shots/old.png");
    expect(&dimensions(&page, "before"))
        .timeout(8_000)
        .to_have_text("40 x 60");
    expect(&after).to_have_count(0);
    expect(&single).to_be_visible();
    close_changes(&page);
}

pub fn sides_that_cannot_be_shown() {
    let no_picture = base64_of("this text is not image data");
    let pointer =
        base64_of("version https://git-lfs.github.com/spec/v1\noid sha256:4d7a\nsize 12345\n");
    let files = [
        png(
            "shots/huge.png",
            json!({ "originalImageSize": TOO_LARGE, "modifiedImageSize": TOO_LARGE }),
        ),
        png(
            "shots/broken.png",
            json!({ "originalImageBase64": no_picture }),
        ),
        png("shots/lfs.png", json!({ "originalImageBase64": pointer })),
    ];
    let page = board_with_changes(&files, "shots/huge.png");
    expect(&page.get_by_test_id("diff-image-too-large"))
        .timeout(8_000)
        .to_be_visible();
    expect(&page.get_by_test_id("diff-image-info-before-size")).to_have_text("11 MB");
    expect(&page.get_by_test_id("diff-image-modes")).to_have_count(0);

    choose(&page, "shots/broken.png");
    let before = placeholder(&page, "before");
    expect(&before)
        .timeout(8_000)
        .to_have_attribute("data-reason", "undecodable");
    expect(&picture(&page, "after")).to_be_visible();
    expect_no_comparison(&page);
    expect(&layout_toggle(&page)).to_be_visible();

    choose(&page, "shots/lfs.png");
    expect(&before)
        .timeout(8_000)
        .to_have_attribute("data-reason", "lfs-pointer");
    close_changes(&page);
}

pub fn pair_with_one_side_missing() {
    let files = [
        png(
            "shots/one-huge.png",
            json!({ "originalImageSize": TOO_LARGE }),
        ),
        // Without bytes the mock answers as the core does when git cannot read a side.
        png(
            "shots/one-unread.png",
            json!({ "originalImageBase64": null }),
        ),
    ];
    let page = board_with_changes(&files, "shots/one-huge.png");
    let before = placeholder(&page, "before");
    let before_size = page.get_by_test_id("diff-image-info-before-size");
    expect(&before)
        .timeout(8_000)
        .to_have_attribute("data-reason", "too-large");
    expect(&before).to_contain_text("Too large to preview");
    expect(&page.get_by_test_id("diff-image-too-large")).to_have_count(0);
    expect(&picture(&page, "after")).to_be_visible();
    expect(&before_size).to_have_text("11 MB");
    expect(&page.get_by_test_id("diff-image-modes")).to_be_visible();
    expect_no_comparison(&page);

    choose(&page, "shots/one-unread.png");
    expect(&before)
        .timeout(8_000)
        .to_have_attribute("data-reason", "unreadable");
    expect(&before).to_contain_text("Could not read");
    expect(&picture(&page, "after")).to_be_visible();
    expect(&before_size).to_have_text("Not readable");
    // One size alone has not changed.
    expect(&page.get_by_test_id("diff-image-size-delta")).to_have_count(0);
    expect_no_comparison(&page);
    close_changes(&page);
}

/// Lets each read of these pictures fail from now on.
#[track_caller]
fn refuse_to_read(page: &Page, paths: &[&str]) {
    page.evaluate_with(
        "(paths) => { window.__mockGitFileImageRejectPaths = paths; }",
        paths,
    );
}

pub fn read_that_fails() {
    let page = board();
    refuse_to_read(&page, &["shots/gone.png"]);
    let files = [usual_png("shots/gone.png"), usual_png("shots/other.png")];
    open_changes(&page, &files, "shots/gone.png");
    let failed = page.get_by_test_id("diff-image-load-failed");
    expect(&failed).timeout(8_000).to_be_visible();
    expect(&failed).to_have_text("Could not read this image");
    expect(&spinner(&page)).to_have_count(0);

    // Nobody remembers the failure, so the file is read again when it is chosen again.
    refuse_to_read(&page, &[]);
    choose(&page, "shots/other.png");
    expect(&image_view(&page)).timeout(8_000).to_be_visible();
    choose(&page, "shots/gone.png");
    expect(&picture(&page, "before"))
        .timeout(8_000)
        .to_be_visible();
    expect(&failed).to_have_count(0);
    close_changes(&page);
}

pub fn svg_read_that_fails() {
    let page = board();
    refuse_to_read(&page, &["icons/broken.svg"]);
    open_changes(&page, &[svg("icons/broken.svg")], "icons/broken.svg");
    let area = page.get_by_test_id("diff-editor-area");
    expect(&area.locator(".monaco-diff-editor"))
        .timeout(8_000)
        .to_be_visible();
    // It is the text of this file, and not an empty one.
    expect(&area).timeout(8_000).to_contain_text("circle");

    page.get_by_test_id("diff-svg-preview").click();
    expect(&page.get_by_test_id("diff-image-load-failed"))
        .timeout(8_000)
        .to_be_visible();
    close_changes(&page);
}

pub fn svg_as_text_and_picture() {
    let files = [svg("assets/icon.svg"), svg("assets/other.svg")];
    let page = board_with_changes(&files, "assets/icon.svg");
    let toggle = page.get_by_test_id("diff-svg-preview");
    let previous_change = page.get_by_test_id("diff-prev-change");
    expect(&toggle).timeout(8_000).to_be_visible();
    expect(&toggle).to_have_attribute("aria-pressed", "false");
    expect(&toggle).to_have_accessible_name("Preview image");
    expect(&previous_change).to_be_visible();
    expect(&image_view(&page)).to_have_count(0);

    toggle.click();
    expect(&toggle).to_have_attribute("aria-pressed", "true");
    expect(&toggle).to_have_accessible_name("Show text diff");
    expect(&picture(&page, "before"))
        .timeout(8_000)
        .to_be_visible();
    expect(&picture(&page, "after")).to_be_visible();
    expect(&dimensions(&page, "after")).to_have_text("64 x 64");
    expect(&previous_change).to_have_count(0);
    expect(&page.get_by_test_id("diff-view-options")).to_have_count(0);
    expect(&layout_toggle(&page)).to_be_visible();

    choose(&page, "assets/other.svg");
    expect(&toggle).to_have_attribute("aria-pressed", "false");
    expect(&image_view(&page)).to_have_count(0);
    close_changes(&page);
}

pub fn binary_svg() {
    let page = board_with_changes(&[svg_as_binary("assets/badge.svg")], "assets/badge.svg");
    expect(&picture(&page, "after"))
        .timeout(8_000)
        .to_be_visible();
    expect(&page.get_by_test_id("diff-svg-preview")).to_have_count(0);
    expect(&page.locator(NO_PICTURE_TEXT)).to_have_count(0);
    close_changes(&page);
}

/// How the tiles with the sizes of both pictures lie.
#[track_caller]
fn tiles(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const [before, after] = ['before', 'after']
            .map((side) => document.querySelector(`[data-testid=\"diff-image-info-${side}\"]`));
          const [upper, lower] = [before.getBoundingClientRect(), after.getBoundingClientRect()];
          return {
            stacked: upper.bottom <= lower.top + 1,
            sameRow: Math.abs(upper.top - lower.top) < 2,
            clipped: [before, after].some((tile) => tile.scrollWidth > tile.clientWidth + 1),
          };
        }",
    )
}

#[track_caller]
fn set_width(view: &Locator, width: &str) {
    view.evaluate_with("(view, width) => { view.style.width = width; }", width);
}

pub fn narrow_view() {
    let page = board_with_changes(&[usual_png("shots/narrow.png")], "shots/narrow.png");
    let view = image_view(&page);
    expect(&view).timeout(8_000).to_be_visible();

    // What it shows depends on its own width, and not on that of the window.
    set_width(&view, "240px");
    let button = mode_button(&page, "side-by-side");
    let words = button.locator("span");
    expect(&words).to_be_hidden();
    expect(&button).to_have_attribute("aria-label", "Side by side");
    expect(&button).to_have_accessible_name("Side by side");
    poll(|| tiles(&page)).to_be(json!({ "stacked": true, "sameRow": false, "clipped": false }));

    // Here one line is too short for all of a tile. The change of the size goes to a second one, and the tile grows with it.
    set_width(&view, "190px");
    let is_change_inside = || {
        page.evaluate(
            "() => {
              const [tile, change] = ['diff-image-info-after', 'diff-image-size-delta']
                .map((id) => document.querySelector(`[data-testid=\"${id}\"]`).getBoundingClientRect());
              return change.bottom <= tile.bottom + 0.5 && change.right <= tile.right + 0.5;
            }",
        )
    };
    poll(is_change_inside).to_be(true);

    set_width(&view, "330px");
    expect(&words).to_be_visible();
    poll(|| tiles(&page)).to_be(json!({ "stacked": false, "sameRow": true, "clipped": false }));
    close_changes(&page);
}

pub fn rail_at_its_limit() {
    // The toolbar has the path of the file. A long one must not make the pane wider than there is room.
    let path = "store/screenshots/android/phone/seven-inch/landscape/01-agents-overview.png";
    let page = board_with_changes(&[usual_png(path)], path);
    expect(&image_view(&page)).timeout(8_000).to_be_visible();

    let divider = page
        .get_by_test_id("changes-tree-resize")
        .try_bounding_box();
    let window = dialog(&page).try_bounding_box();
    let (x, y) = present(divider, "divider").middle();
    let window = present(window, "task window");
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(window.right() - 5.0, y, 12);
    page.mouse_up();

    let place_of_the_pane = || {
        page.evaluate(
            "() => {
              const [dialog, pane] = ['task-detail-dialog', 'diff-image-view']
                .map((id) => document.querySelector(`[data-testid=\"${id}\"]`).getBoundingClientRect());
              return { insideWindow: pane.right <= dialog.right + 1, narrow: pane.width < 300 };
            }",
        )
    };
    poll(place_of_the_pane).to_be(json!({ "insideWindow": true, "narrow": true }));
    expect(&mode_button(&page, "side-by-side").locator("span")).to_be_hidden();
    close_changes(&page);
}
