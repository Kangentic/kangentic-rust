//! What is told who types into a text that cannot be changed, and where a box beside a row stands. Parts of
//! `messageController.js` and `contentWidgets.js`.

use crate::ranges::Position;

/// Monaco translates none of its texts here.
pub const READ_ONLY: &str = "Cannot edit in read-only editor";
pub const CLASS: &str = "monaco-editor-overlaymessage";

/// How many lines the pointer can be away before the box goes.
const NEAR_LINES: usize = 3;
/// What is kept free at the edges of the window.
const FREE_BESIDE: f64 = 15.0;
const FREE_ABOVE: f64 = 22.0;

/// What is in the box: the two arrows, of which one is seen, and the text as the original's Markdown draws it.
#[must_use]
pub fn markup() -> String {
    format!(
        "<div class=\"anchor top\"></div><div><div class=\"message\"><p>{READ_ONLY}</p></div></div>\
         <div class=\"anchor below\"></div>"
    )
}

/// How far the pointer can go before the box goes. It starts at the box and ends below where the pointer was first.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    line: usize,
    last: Option<usize>,
}

impl Bounds {
    #[must_use]
    pub fn new(line: usize) -> Self {
        Self { line, last: None }
    }

    /// Hears where the pointer is in the text. Returns whether it is still near enough.
    pub fn holds(&mut self, place: Position) -> bool {
        let Some(last) = self.last else {
            self.last = Some(place.line + NEAR_LINES);
            return true;
        };
        // A pointer above the box gives a range whose ends change places.
        let first = self.line.saturating_sub(NEAR_LINES);
        let (first, last) = (first.min(last), first.max(last));
        Position::new(first, 1) <= place && place <= Position::new(last, 1)
    }
}

/// A place and a size in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a box stands in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub left: f64,
    pub top: f64,
    pub is_below: bool,
}

/// Puts a box above a row or below it: `_layoutBoxInPage`. `row` is where its place is from the corner of the editor, with
/// no width. When neither side has the room, it stands on the wanted one.
#[must_use]
pub fn place_box(
    (window_width, window_height): (f64, f64),
    editor: Area,
    row: Area,
    (width, height): (f64, f64),
    wants_below: bool,
) -> Placed {
    let last = (editor.left + editor.width + width).min(window_width - FREE_BESIDE) - width;
    let left = (editor.left + row.left)
        .min(last)
        .max(FREE_BESIDE.max(editor.left - width));
    let above = editor.top + row.top - height;
    let below = editor.top + row.top + row.height;
    let fits_above = above >= FREE_ABOVE;
    let fits_below = below + height <= window_height - FREE_ABOVE;
    let is_below = if wants_below {
        fits_below || !fits_above
    } else {
        !fits_above && fits_below
    };
    Placed {
        left,
        top: if is_below {
            below
        } else {
            above.max(FREE_ABOVE)
        },
        is_below,
    }
}
