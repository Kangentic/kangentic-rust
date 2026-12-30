//! A terminal draws its letters on a canvas first. A canvas passes over a font it cannot read and says nothing: it keeps its own of 10
//! pixels, and the user sees tiny letters in cells of the right size.
use crate::app::open_app;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::fire_session_data;

pub const FILE: File = File::free(&[(
    "the canvas takes the size, the weight and the slant each letter is drawn with",
    takes_each_font,
)]);

/// The size that the seed gives the terminal.
const FONT_SIZE: f64 = 17.0;
/// A screen between two whole scales, so the letters are drawn at a size with a fraction.
const SCALE: f64 = 1.25;

/// What the canvas made of the fonts that letters were drawn with. Those name a weight before the size, which the measuring of a
/// cell does not.
#[track_caller]
fn letter_fonts(page: &Page) -> Vec<String> {
    page.read(
        r"() => window.__givenFonts
          .filter(({ given }) => /^\s*(italic\s+)?(normal|bold|\d{3})\s/.test(given))
          .map(({ taken }) => taken)",
        (),
    )
}

/// The pixels of a font such as `italic 700 21.25px monospace`.
fn size_of(font: &str) -> Option<f64> {
    let (before, _) = font.split_once("px")?;
    before.rsplit(' ').next()?.parse().ok()
}

fn takes_each_font() {
    let how = Open {
        scale: Some(SCALE),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/terminal_canvas_font.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    expect(&page.locator(r#"[data-testid="terminal-session-pane"] .xterm-screen"#)).to_be_visible();

    let is_bold = |font: &String| font.contains("bold") || font.contains("700");
    let is_italic = |font: &String| font.contains("italic");
    // What comes while the terminal still loads is dropped, so it is said again until its letters are drawn.
    let plain_bold_italic = || {
        let words = "plain \u{1b}[1mbold\u{1b}[0m \u{1b}[3mitalic\u{1b}[0m\r\n";
        fire_session_data(&page, "sess-canvas-font", words);
        let fonts = letter_fonts(&page);
        [(false, false), (true, false), (false, true)].map(|wanted| {
            fonts
                .iter()
                .any(|font| (is_bold(font), is_italic(font)) == wanted)
        })
    };
    poll(plain_bold_italic).to_be([true; 3]);

    let mut wrong = letter_fonts(&page);
    wrong.retain(|font| size_of(font).is_none_or(|size| (size - FONT_SIZE * SCALE).abs() > 0.1));
    assert!(wrong.is_empty(), "{wrong:?}");
}
