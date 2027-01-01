//! A box drawn on a canvas board picks the outermost elements that it holds whole. The app runs a script in the board's frame, and what
//! it picks depends on where the elements lie. So this runs the script that the app has on a page with a layout.
use serde::Deserialize;

use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "a box names the outermost elements it holds whole, fitted around them",
    box_on_a_board,
)]);

const SCRIPT: &str = include_str!("../../../../main/artifacts/src/canvas/scripts/pick-on-board.js");

const BOARD: &str = r#"
<style>
  body { margin: 0; font: 14px sans-serif; }
  .card { position: absolute; left: 20px; top: 20px; width: 300px; height: 200px; }
  .card h2 { margin: 0; position: absolute; left: 10px; top: 10px; width: 200px; height: 30px; }
  .card button { position: absolute; left: 10px; top: 150px; width: 100px; height: 30px; }
  footer { position: absolute; left: 20px; top: 400px; width: 300px; height: 60px; }
</style>
<section class="card"><h2>Pricing</h2><button>Buy now</button></section>
<footer>Contact</footer>"#;

#[derive(Debug, PartialEq, Deserialize)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Deserialize)]
struct Picked {
    selector: String,
    text: String,
    rect: Rect,
}

/// What the script picks at this point, or in a box that begins there. It is filled as `pick_script` of the app does.
#[track_caller]
fn pick(page: &Page, (x, y): (u32, u32), size: Option<(u32, u32)>) -> Option<Picked> {
    let area = size.map_or_else(
        || "null".to_owned(),
        |(width, height)| {
            let (right, bottom) = (x + width, y + height);
            format!("{{ left: {x}, top: {y}, right: {right}, bottom: {bottom} }}")
        },
    );
    let script =
        SCRIPT
            .trim_end()
            .replacen("BOX", &area, 1)
            .replacen("LEFT, TOP", &format!("{x}, {y}"), 1);
    page.read(&format!("() => {script}"), ())
}

fn box_on_a_board() {
    let page = Page::open(&Open::default());
    page.set_content(BOARD);

    // Around the whole card: the card, and not its parts.
    let card = pick(&page, (10, 10), Some((320, 220))).expect("the card");
    assert_eq!(card.selector, "section.card");
    let whole = Rect {
        x: 20.0,
        y: 20.0,
        width: 300.0,
        height: 200.0,
    };
    assert_eq!(card.rect, whole);

    // Across a part of the card: the parts it holds, as one mark.
    let button = pick(&page, (25, 25), Some((120, 180))).expect("the button");
    assert_eq!(button.selector.split(", ").count(), 1);
    assert_eq!(button.text, "Buy now");
    let both = pick(&page, (25, 25), Some((230, 180))).expect("both parts");
    assert_eq!(both.text, "Pricing; Buy now");
    let fitted = Rect {
        x: 30.0,
        y: 30.0,
        width: 200.0,
        height: 170.0,
    };
    assert_eq!(both.rect, fitted);

    // It holds nothing whole.
    let nothing = pick(&page, (300, 300), Some((40, 40)));
    assert!(nothing.is_none(), "{nothing:?}");

    // A point names the element under it.
    let under = pick(&page, (50, 185), None).expect("the element under the point");
    assert_eq!(under.text, "Buy now");
}
