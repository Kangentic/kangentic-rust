//! What the comparison pixel by pixel says, and how the pictures get to it.
use serde_json::json;

use super::files::{
    BEFORE_PNG_REENCODED, PLAIN_PNG, SPECK_PNG, binary_svg, huge_svg, png, usual_png,
};
use super::{
    board, board_with_changes, choose, close_changes, dimensions, expect_status, image_view,
    mode_button, open_changes, picture, pixel_stat,
};
use crate::counted::present;
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;

fn mask(page: &Page) -> Locator {
    page.get_by_test_id("diff-image-diff-mask")
}

pub fn too_large_to_compare() {
    let path = "assets/too-large-to-compare.svg";
    let page = board_with_changes(&[huge_svg(path)], path);
    expect(&picture(&page, "after"))
        .timeout(8_000)
        .to_be_visible();
    expect(&dimensions(&page, "after")).to_have_text("5000 x 5000");
    // The original compares in a worker, and only a comparison sends one both pictures.
    page.evaluate(
        "() => {
          window.__pixelDiffPosts = 0;
          const post = Worker.prototype.postMessage;
          Worker.prototype.postMessage = function (message, ...rest) {
            if (message?.before && message.after) window.__pixelDiffPosts += 1;
            return post.call(this, message, ...rest);
          };
        }",
    );

    mode_button(&page, "diff").click();
    expect_status(&page, "failed");
    expect(&pixel_stat(&page)).to_have_text("Could not compare pixels");
    expect(&mask(&page)).to_have_count(0);
    expect(&page.get_by_label("Comparing pixels")).to_have_count(0);
    // So it was refused for its size, and nothing went wrong on the way.
    assert_eq!(page.evaluate("() => window.__pixelDiffPosts"), 0);
    close_changes(&page);
}

pub fn few_changed_pixels() {
    // 4 of 10,000 pixels are 0.04 percent, which rounds to 0.0.
    let path = "shots/speck.png";
    let file = png(
        path,
        json!({ "originalImageBase64": PLAIN_PNG, "modifiedImageBase64": SPECK_PNG }),
    );
    let page = board_with_changes(&[file], path);
    expect(&image_view(&page)).timeout(8_000).to_be_visible();

    mode_button(&page, "diff").click();
    expect_status(&page, "done");
    let stat = pixel_stat(&page);
    expect(&stat).to_have_text("Under 0.1% of pixels changed");
    expect(&stat).to_have_accessible_description(pattern(r"^4 of 10,?000 pixels differ$", ""));
    expect(&mask(&page)).to_be_visible();
    close_changes(&page);
}

pub fn svg_at_a_larger_size() {
    // 64 by 64 is compared 16 times as large, on 1,048,576 pixels. The circle is all that changed. Its radius of 7 is 112 there, so it
    // has some 39,400 pixels. Drawn at its own size it would have far fewer.
    let path = "assets/scaled-up.svg";
    let page = board_with_changes(&[binary_svg(path)], path);
    expect(&picture(&page, "after"))
        .timeout(8_000)
        .to_be_visible();

    mode_button(&page, "diff").click();
    expect_status(&page, "done");
    let stat = pixel_stat(&page);
    let said = stat.get_attribute("aria-description").unwrap_or_default();
    let changed = said
        .replace(',', "")
        .strip_suffix(" of 1048576 pixels differ")
        .and_then(|count| count.parse::<u32>().ok());
    let changed = present(changed, &format!("count of the changed pixels in '{said}'"));
    assert!(changed > 35_000, "{changed} pixels changed");
    assert!(changed < 42_000, "{changed} pixels changed");
    expect(&stat).to_have_text(pattern(r"^3\.\d% of pixels changed$", ""));
    expect(&mask(&page)).to_be_visible();
    close_changes(&page);
}

pub fn only_an_svg_is_decoded_as_an_element() {
    // The browser decodes an `<img>` on the thread of the page, which stands still for a large screenshot. Only an SVG needs that.
    let page = board();
    page.evaluate(
        "() => {
          window.__decodedElements = 0;
          const decode = window.createImageBitmap;
          window.createImageBitmap = (source, ...rest) => {
            if (source instanceof HTMLImageElement) window.__decodedElements += 1;
            return decode.call(window, source, ...rest);
          };
        }",
    );
    let decoded_elements = || page.evaluate("() => window.__decodedElements");
    let [raster, vector] = ["shots/posted-raster.png", "assets/posted-vector.svg"];
    open_changes(&page, &[usual_png(raster), binary_svg(vector)], raster);
    expect(&image_view(&page)).timeout(8_000).to_be_visible();
    mode_button(&page, "diff").click();
    let stat = pixel_stat(&page);
    expect(&stat)
        .timeout(10_000)
        .to_have_text("32.5% of pixels changed");
    assert_eq!(decoded_elements(), 0);

    // The way to compare stays, so this pair is compared as soon as it is there.
    choose(&page, vector);
    expect(&stat)
        .timeout(10_000)
        .to_have_accessible_description(pattern(r"of 1,?048,?576 pixels differ$", ""));
    assert_eq!(decoded_elements(), 2);
    close_changes(&page);
}

pub fn failed_comparison() {
    // Both pictures are on screen by then, so only the comparison can fail. The old side of the first one is swapped for bytes that are no
    // picture, on its way to the worker of the original, or where the port reads it.
    let page = board();
    page.evaluate(
        "() => {
          const noPicture = 'data:image/png;base64,AAAA';
          let isDone = false;
          const post = Worker.prototype.postMessage;
          Worker.prototype.postMessage = function (message, ...rest) {
            const isFirst = !isDone && typeof message?.before === 'string';
            if (isFirst) isDone = true;
            return post.call(this, isFirst ? { ...message, before: noPicture } : message, ...rest);
          };
          const read = window.fetch;
          window.fetch = (source, ...rest) => {
            const isFirst = !isDone && typeof source === 'string' && source.startsWith('data:image/png;base64,');
            if (isFirst) isDone = true;
            return read.call(window, isFirst ? noPicture : source, ...rest);
          };
        }",
    );
    let [broken, healthy] = [
        "shots/worker-cannot-decode.png",
        "shots/worker-recovers.png",
    ];
    let files = [
        usual_png(broken),
        png(
            healthy,
            json!({ "modifiedImageBase64": BEFORE_PNG_REENCODED }),
        ),
    ];
    open_changes(&page, &files, broken);
    expect(&image_view(&page)).timeout(8_000).to_be_visible();
    mode_button(&page, "diff").click();
    expect_status(&page, "failed");
    let stat = pixel_stat(&page);
    expect(&stat).to_have_text("Could not compare pixels");
    expect(&mask(&page)).to_have_count(0);

    choose(&page, healthy);
    expect(&stat)
        .timeout(10_000)
        .to_have_text("No pixel changes");
    close_changes(&page);
}
