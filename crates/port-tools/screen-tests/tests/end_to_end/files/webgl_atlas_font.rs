//! The browser inside the program takes the font text that the terminal's drawing library writes for its letters.
//!
//! The library writes `{style} {weight} {size}px {family}` with an empty style for upright text, so the text starts with a space. Some
//! versions of Chromium refuse that, keep 10 pixels, and say nothing. Every terminal then has tiny letters. Only the real browser of a
//! program can show it.
use serde_json::Value;

use crate::folders::Data;
use crate::program::App;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "WebGL atlas font string > a font string with no leading space parses, so the check below can fail for its own reason",
        without_a_space,
    ),
    (
        "WebGL atlas font string > the addon's leading-space string parses at the requested size, on both canvas kinds",
        with_a_space,
    ),
]);

struct Opened {
    app: App,
    _data: Data,
}

fn open() -> Opened {
    let data = Data::new("webgl-atlas-font");
    Opened {
        app: App::start(&data),
        _data: data,
    }
}

/// The fonts that a canvas of the page and one beside it have after they were given this one. The size is not the usual 10, so a text that
/// was refused cannot look like one that was taken.
fn both_take(font: &str) {
    let [canvas, offscreen]: [Value; 2] = shared(open).app.page().read(
        "(font) => [document.createElement('canvas'), new OffscreenCanvas(16, 16)].map((canvas) => {
          const context = canvas.getContext('2d');
          context.font = font;
          return context.font;
        })",
        font,
    );
    for font in [canvas, offscreen] {
        let font = font.as_str().unwrap_or_default();
        assert!(font.contains("30px"), "{font}");
    }
}

fn without_a_space() {
    both_take("normal 30px monospace");
}

fn with_a_space() {
    both_take(" normal 30px monospace");
}
