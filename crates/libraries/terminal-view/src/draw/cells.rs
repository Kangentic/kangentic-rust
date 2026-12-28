//! The colors one cell is drawn with, once the selection, the search and its own swapped colors are in.
//!
//! Follows `CellColorResolver.ts` of xterm.js's WebGL addon.
//! Copyright (c) 2022 The xterm.js authors. MIT License.

use super::color::{Color, Colors};
use crate::model::line::{Cell, bg_flag, color, fg_flag};

const VARIANT_SHIFT: u32 = 29;
const UNDERLINE_STYLE_SHIFT: u32 = 26;
const UNDERLINE_DOTTED: u32 = 4;

/// A cell's packed colors and styles as the atlas knows a glyph by. `ext` is the underline, and in its
/// top three bits how far a pattern that runs on over cells is shifted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Paint {
    pub bg: u32,
    pub fg: u32,
    pub ext: u32,
}

/// What covers a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    /// The color of a match of the search, which the selection covers.
    pub found: Option<Color>,
    pub is_selected: bool,
    /// The color of the match the search is on, which covers the selection.
    pub current: Option<Color>,
}

/// What the colors of every cell depend on.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub colors: &'a Colors,
    pub is_focused: bool,
    pub cell_width: u32,
    pub cell_height: u32,
    /// How thick a line is in device pixels. A dotted underline has dots this long.
    pub line_width: u32,
}

pub(super) const fn is_powerline(code: u32) -> bool {
    matches!(code, 0xE0A4..=0xE0D6)
}

/// Glyphs that are read as a part of the background.
const fn is_background(code: u32) -> bool {
    is_powerline(code) || matches!(code, 0x2500..=0x259F)
}

/// Shades drawn as a pattern of single pixels.
const fn is_pattern(code: u32) -> bool {
    matches!(code, 0x2591..=0x2593 | 0x1FB8C..=0x1FB92 | 0x1FB94 | 0x1FB9C..=0x1FB9F)
}

/// The color a packed value names, or none when it names the default.
fn named(value: u32, colors: &Colors) -> Option<Color> {
    match value & color::MODE_MASK {
        color::PALETTE_16 | color::PALETTE_256 => Some(colors.palette[(value & 0xFF) as usize]),
        color::RGB => Some(Color::from_packed(value & color::RGB_MASK)),
        _ => None,
    }
}

const COLOR_MASK: u32 = color::MODE_MASK | color::RGB_MASK;

/// `code` is the cell's character, or the last UTF-16 unit when it holds more than one. `line` counts
/// from the top of the history.
#[must_use]
pub fn resolve(
    cell: &Cell,
    ext: u32,
    code: u32,
    (column, line): (u32, u32),
    cover: &Cover,
    look: &Look<'_>,
) -> Paint {
    let mut variant = 0;
    if code != 0 && (ext >> UNDERLINE_STYLE_SHIFT) & 7 == UNDERLINE_DOTTED {
        variant = column * look.cell_width % (look.line_width * 2);
    }
    if variant == 0 && is_pattern(code) {
        variant = (column * look.cell_width % 2) * 2 + line * look.cell_height % 2;
    }
    let ext = (ext & !(7 << VARIANT_SHIFT)) | (variant << VARIANT_SHIFT);

    let colors = look.colors;
    let is_inverse = cell.fg & fg_flag::INVERSE != 0;
    let mut bg = cover.found;
    let mut fg = None;

    if cover.is_selected {
        let selection = if look.is_focused {
            colors.selection
        } else {
            colors.selection_inactive
        };
        let veil = Color((selection.0 & 0xFFFF_FF00) | 0x80);
        // The color the cell's background has now, unless it is the terminal's own.
        let below = if is_inverse {
            Some(named(cell.fg, colors).unwrap_or(colors.foreground))
        } else {
            named(cell.bg, colors)
        };
        bg = Some(below.map_or(selection, |below| below.under(veil)));
        fg = colors.selection_foreground;
        if is_background(code) {
            fg = Some(if is_inverse {
                named(cell.bg, colors).map_or(selection, |color| color.under(veil))
            } else {
                named(cell.fg, colors)
                    .unwrap_or(colors.foreground)
                    .under(veil)
            });
        }
    }
    bg = cover.current.or(bg);

    // From here on a color that was replaced is packed into the cell's own bits.
    let mut packed_bg = bg.map(|bg| {
        let dim = if cover.is_selected { bg_flag::DIM } else { 0 };
        (cell.bg & !color::RGB_MASK & !dim) | bg.packed() | color::RGB
    });
    let mut packed_fg =
        fg.map(|fg| (cell.fg & !color::RGB_MASK & !fg_flag::INVERSE) | fg.packed() | color::RGB);
    if is_inverse {
        // Only one of the two was replaced, so the other is swapped here.
        if packed_bg.is_some() && packed_fg.is_none() {
            let kept = cell.fg & !(COLOR_MASK | fg_flag::INVERSE);
            packed_fg = Some(if cell.bg & color::MODE_MASK == 0 {
                kept | colors.background.packed() | color::RGB
            } else {
                kept | (cell.bg & COLOR_MASK)
            });
        } else if packed_bg.is_none() && packed_fg.is_some() {
            let kept = cell.bg & !COLOR_MASK;
            packed_bg = Some(if cell.fg & color::MODE_MASK == 0 {
                kept | colors.foreground.packed() | color::RGB
            } else {
                kept | (cell.fg & COLOR_MASK)
            });
        }
    }
    Paint {
        bg: packed_bg.unwrap_or(cell.bg),
        fg: packed_fg.unwrap_or(cell.fg),
        ext,
    }
}
