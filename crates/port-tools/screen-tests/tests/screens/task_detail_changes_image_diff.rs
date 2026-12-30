//! A changed picture in the Changes panel: both versions with their sizes, the four ways to compare them, what stands there when one cannot
//! be shown, and what happens to it when the files change. The pictures are real ones that the browser decodes.
mod files;
mod pixels;
mod pop_out;
mod refresh;
mod view;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel image view > a modified PNG shows both images, with the info bar beside the stage, never inside it",
        view::both_pictures,
    ),
    (
        "Changes panel image view > Slider, Overlay and Diff draw both images on one canvas, and only Side by side keeps the layout toggle",
        view::one_canvas_for_both,
    ),
    (
        "Changes panel image view > the mode persists across files, two encodings of the same pixels read as no change, and the change keys roll between images",
        view::mode_stays_across_files,
    ),
    (
        "Changes panel image view > Added and Deleted images show one side, one unlabelled tile, and no mode row",
        view::one_side_alone,
    ),
    (
        "Changes panel image view > too large, undecodable and Git LFS sides fall back without breaking the view",
        view::sides_that_cannot_be_shown,
    ),
    (
        "Changes panel image view > a pair with only one side too large or unreadable keeps the pair view: a placeholder for that side, the other image, no comparison",
        view::pair_with_one_side_missing,
    ),
    (
        "Changes panel image view > an image whose read fails says so instead of spinning, and reads again when selected again",
        view::read_that_fails,
    ),
    (
        "Changes panel image view > an SVG whose image read fails keeps its text diff, and only its preview reports the failure",
        view::svg_read_that_fails,
    ),
    (
        "Changes panel image view > an SVG opens on its text diff, and the Eye toggle swaps in the image view until the file changes",
        view::svg_as_text_and_picture,
    ),
    (
        "Changes panel image view > an SVG git treats as binary opens straight into the image view, with no toggle",
        view::binary_svg,
    ),
    (
        "Changes panel image view > below 300px the mode row drops to named icons and the info tiles stack without clipping",
        view::narrow_view,
    ),
    (
        "Changes panel image view > dragging the rail to its limit keeps the diff pane inside the window",
        view::rail_at_its_limit,
    ),
    (
        "Changes panel image view: live refresh and change navigation > a diff refresh repaints an image regenerated at the same byte size, though its text is empty both times",
        refresh::same_size_other_pixels,
    ),
    (
        "Changes panel image view: live refresh and change navigation > rolling from a text file into an image leaves no stale request to jump a later text file to its first change",
        refresh::no_request_is_left_behind,
    ),
    (
        "Changes panel image view: live refresh and change navigation > rolling from an image into a text file whose content arrives after the editor mounts lands on its first change, not on its remembered scroll",
        refresh::request_waits_for_the_text,
    ),
    (
        "Changes panel image view: live refresh and change navigation > rolling back from an image into a cached text file lands on its change, not on its remembered scroll",
        refresh::request_reaches_a_known_text,
    ),
    (
        "Changes panel image view: refresh fingerprints, layout toggle and SVG reads > a diff refresh of an unchanged image sends its fingerprints, gets unchanged back, and leaves the view alone",
        refresh::unchanged_picture,
    ),
    (
        "Changes panel image view: refresh fingerprints, layout toggle and SVG reads > the layout toggle changes together with the content, not ahead of it, while the next image loads",
        refresh::layout_toggle_waits_for_the_picture,
    ),
    (
        "Changes panel image view: refresh fingerprints, layout toggle and SVG reads > an SVG emptied on its new side previews as not image data, not as unreadable",
        refresh::emptied_svg,
    ),
    (
        "Changes panel image view: Diff mode outcomes and copy > a pair too large to compare says so, draws no mask, and never reaches the worker",
        pixels::too_large_to_compare,
    ),
    (
        "Changes panel image view: Diff mode outcomes and copy > a few changed pixels in a large image read as under 0.1%, not as 0.0%",
        pixels::few_changed_pixels,
    ),
    (
        "Changes panel image view: Diff mode outcomes and copy > Diff mode on an SVG pair compares at the scaled-up size, so the circle counts at that size",
        pixels::svg_at_a_larger_size,
    ),
    (
        "Changes panel image view: Diff mode outcomes and copy > a raster pair reaches the worker undecoded and an SVG pair decoded, so no raster decode runs on the main thread",
        pixels::only_an_svg_is_decoded_as_an_element,
    ),
    (
        "Changes panel image view: Diff mode outcomes and copy > a raster side the worker cannot decode reads as a failed comparison, and the next comparison still runs",
        pixels::failed_comparison,
    ),
    (
        "per-file pop-out > a changes-file window renders the image view through its own fetch path",
        pop_out::shows_the_picture,
    ),
    (
        "per-file pop-out > a changes-file window refreshes with the fingerprints of the image it shows",
        pop_out::refreshes_with_fingerprints,
    ),
]);

const SEED: &str = include_str!("seeds/task_detail_changes_image_diff.js");
const COLUMN: &str = r#"[data-swimlane-name="Code Review"]"#;

fn board() -> Page {
    let page = launch_seeded(SEED);
    page.locator(COLUMN).wait_visible(10_000);
    page
}

/// Lets the core tell these files as changed, opens the task with its Changes panel, and chooses one of them.
#[track_caller]
fn open_changes(page: &Page, files: &[Value], chosen: &str) {
    page.evaluate_with("(files) => { window.__mockGitDiff = { files }; }", files);
    let card = page.locator(COLUMN).locator("text=Image Diff Task");
    card.first().click();
    dialog(page).wait_visible(5_000);
    page.get_by_test_id("changes-toggle").click();
    choose(page, chosen);
}

/// The board with the panel open on this file.
#[track_caller]
fn board_with_changes(files: &[Value], chosen: &str) -> Page {
    let page = board();
    open_changes(&page, files, chosen);
    page
}

#[track_caller]
fn close_changes(page: &Page) {
    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn row(page: &Page, path: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"]"#
    ))
}

#[track_caller]
fn choose(page: &Page, path: &str) {
    let row = row(page, path);
    row.wait_visible(8_000);
    row.locator("button").first().click();
}

#[track_caller]
fn expect_chosen(page: &Page, path: &str) {
    expect(&row(page, path))
        .timeout(8_000)
        .to_have_attribute("data-selected", "true");
}

fn image_view(page: &Page) -> Locator {
    page.get_by_test_id("diff-image-view")
}

/// The picture on the side `before`, `after`, or `single` where there is only one.
fn picture(page: &Page, side: &str) -> Locator {
    page.locator(&format!(r#"[data-testid="diff-image-{side}"] img"#))
}

/// What stands on a side in place of its picture.
fn placeholder(page: &Page, side: &str) -> Locator {
    page.get_by_test_id(&format!("diff-image-{side}"))
        .get_by_test_id("diff-image-placeholder")
}

fn dimensions(page: &Page, side: &str) -> Locator {
    page.get_by_test_id(&format!("diff-image-info-{side}-dimensions"))
}

fn mode_button(page: &Page, mode: &str) -> Locator {
    page.get_by_test_id(&format!("diff-image-mode-{mode}"))
}

/// The line that says how many pixels differ.
fn pixel_stat(page: &Page) -> Locator {
    page.get_by_test_id("diff-image-pixel-stat")
}

#[track_caller]
fn expect_status(page: &Page, status: &str) {
    expect(&pixel_stat(page))
        .timeout(10_000)
        .to_have_attribute("data-status", status);
}

fn layout_toggle(page: &Page) -> Locator {
    page.get_by_test_id("diff-view-split")
}

fn spinner(page: &Page) -> Locator {
    page.locator(r#"[data-testid="diff-editor-area"] .animate-spin"#)
}

/// One time that the page asked for a picture. The mock keeps no bytes.
#[derive(Deserialize)]
struct Asked {
    /// The marks of the pictures that the page had already.
    known: Option<Marks>,
    /// What kind of answer it got for each side.
    kinds: Value,
}

#[derive(Default, Deserialize)]
struct Marks {
    original: Option<String>,
    modified: Option<String>,
}

#[track_caller]
fn asked_for(page: &Page, path: &str) -> Vec<Asked> {
    page.read(
        "(path) => (window.__mockGitFileImageCalls ?? []).filter((call) => call.filePath === path).map((call) => ({
          known: call.knownFingerprints ?? null,
          kinds: { original: call.result.original?.kind ?? null, modified: call.result.modified?.kind ?? null },
        }))",
        path,
    )
}

/// Waits until the page asks for the picture again after so many times, which has to name what it has. So the core sends no bytes.
#[track_caller]
fn expect_unchanged_answer(page: &Page, path: &str, times_before: usize) {
    poll(|| asked_for(page, path).len())
        .timeout(8_000)
        .until(|times| *times > times_before);
    let again = asked_for(page, path).swap_remove(times_before);
    let known = again.known.unwrap_or_default();
    let is_mark = |mark: Option<String>| mark.is_some_and(|mark| !mark.trim().is_empty());
    assert!(is_mark(known.original), "the old side has no mark");
    assert!(is_mark(known.modified), "the new side has no mark");
    assert_eq!(
        again.kinds,
        json!({ "original": "unchanged", "modified": "unchanged" })
    );
}
