//! Everything on a terminal's canvas, as rectangles and glyphs with their places.
//!
//! Follows `_updateModel` in `WebglRenderer.ts`, `GlyphRenderer.ts`, `RectangleRenderer.ts` and
//! `LinkRenderLayer.ts` of xterm.js's WebGL addon.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

use super::atlas::{Glyph, Glyphs, Text};
use super::cells::{Cover, Look, Paint, resolve};
use super::color::{Color, Colors};
use super::size::CellSize;
use crate::find::Mark;
use crate::model::line::{Line, bg_flag, color, content, fg_flag};
use crate::model::{CursorStyle, Dirty};
use crate::select::Range;
use crate::view::View;

/// How the cursor looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Bar,
    Outline,
    #[default]
    None,
}

impl From<CursorStyle> for CursorShape {
    fn from(style: CursorStyle) -> Self {
        match style {
            CursorStyle::Block => Self::Block,
            CursorStyle::Underline => Self::Underline,
            CursorStyle::Bar => Self::Bar,
        }
    }
}

/// The colors of what a search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindColors {
    pub found: Color,
    pub current: Color,
    /// Drawn around the match the search is on.
    pub current_edge: Color,
}

/// How to draw, apart from the content.
#[derive(Clone, Copy, Debug)]
pub struct Setting<'a> {
    pub size: &'a CellSize,
    pub colors: &'a Colors,
    /// As [`super::glyph::Style::line_width`].
    pub line_width: u32,
    pub unfocused_cursor: CursorShape,
    /// Off in the half of the time a blinking cursor is not there.
    pub is_cursor_on: bool,
    pub find: Option<FindColors>,
}

/// Bytes a shader reads: x, y, width and height as `f32`, then the color.
pub type Rect = [u8; 20];
/// Bytes a shader reads, 16 bits each: x, y, width, height, x and y on the page, the page, and nothing.
pub type Quad = [u8; 16];

const NOTHING: Quad = [0; 16];

/// A rectangle in screen pixels.
fn rect(x: f64, y: f64, width: f64, height: f64, color: Color) -> Rect {
    let mut bytes = [0; 20];
    for (place, value) in bytes
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip([x, y, width, height])
    {
        *place = (value as f32).to_le_bytes();
    }
    bytes[16..].copy_from_slice(&color.channels());
    bytes
}

fn quad(x: i32, y: i32, clip: u16, glyph: &Glyph) -> Quad {
    let mut bytes = NOTHING;
    let values = [
        x as u16,
        y as u16,
        glyph.width - clip,
        glyph.height,
        glyph.x + clip,
        glyph.y,
        glyph.page,
    ];
    for (place, value) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(values) {
        *place = value.to_le_bytes();
    }
    bytes
}

/// A rectangle's x, y, width and height, and its color.
#[must_use]
pub fn read_rect(bytes: &Rect) -> ([f64; 4], Color) {
    let (words, _) = bytes.as_chunks::<4>();
    let place = std::array::from_fn(|index| f64::from(f32::from_le_bytes(words[index])));
    (place, Color(u32::from_be_bytes(words[4])))
}

/// A glyph's place on its page, and its place on the screen.
#[must_use]
pub fn read_quad(bytes: &Quad) -> (Glyph, i16, i16) {
    let (words, _) = bytes.as_chunks::<2>();
    let [x, y, width, height, from_x, from_y, page, _] =
        std::array::from_fn(|index| u16::from_le_bytes(words[index]));
    let glyph = Glyph {
        page,
        x: from_x,
        y: from_y,
        width,
        height,
        left: 0,
        top: 0,
    };
    (glyph, x.cast_signed(), y.cast_signed())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Shown {
    /// The character, or 0. None for what JavaScript counts as several, which is placed again every time.
    code: Option<u32>,
    paint: Paint,
}

const EMPTY: Shown = Shown {
    code: Some(0),
    paint: Paint {
        bg: 0,
        fg: 0,
        ext: 0,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cursor {
    column: usize,
    row: i32,
    cells: u32,
    shape: CursorShape,
}

#[derive(Debug, Default)]
pub struct Scene {
    columns: usize,
    rows: usize,
    shown: Vec<Shown>,
    quads: Vec<Quad>,
    /// The backgrounds of each row.
    behind: Vec<Vec<Rect>>,
    /// Backgrounds from before a resize that left no cell to draw. As in xterm they stay, stretched to
    /// the new size, until a cell changes.
    stretched: Vec<Rect>,
    /// The canvas in screen pixels.
    canvas: (f64, f64),
    /// The cursor, the line under a link and the edge of a match.
    above: Vec<Rect>,
    cursor: Option<Cursor>,
    /// As the last update had it.
    selection: Option<Range>,
    /// The background of the cell before, across rows and frames.
    last_bg: u32,
    layout: u64,
    text: String,
}

/// The columns of a row that are selected, first and one past the last.
fn selected(range: Option<&Range>, line: i32, columns: i32) -> (i32, i32) {
    let Some(range) = range else { return (0, 0) };
    let (start, end) = (range.start, range.end);
    if start == end || line < start.y || line > end.y {
        return (0, 0);
    }
    if range.is_box {
        return (start.x.min(end.x), start.x.max(end.x));
    }
    (
        if line == start.y { start.x } else { 0 },
        if line == end.y { end.x } else { columns },
    )
}

/// The search's matches on a line that is drawn.
struct Found {
    marks: Vec<Mark>,
}

impl Found {
    fn cover(&self, cover: &mut Cover, column: i32, find: &FindColors) {
        for mark in &self.marks {
            if (mark.column..mark.column + mark.width).contains(&column) {
                if mark.is_active {
                    cover.current = Some(find.current);
                } else {
                    cover.found = Some(find.found);
                }
            }
        }
    }
}

impl Scene {
    /// Forgets what was drawn, so the next update draws everything.
    pub fn clear(&mut self) {
        self.shown.clear();
    }

    fn resize(&mut self, columns: usize, rows: usize, size: &CellSize) {
        (self.columns, self.rows) = (columns, rows);
        let canvas = (
            columns as f64 * f64::from(size.cell_width),
            rows as f64 * f64::from(size.cell_height),
        );
        let (wider, higher) = (canvas.0 / self.canvas.0, canvas.1 / self.canvas.1);
        self.canvas = canvas;
        self.stretched.extend(self.behind.drain(..).flatten());
        for old in &mut self.stretched {
            let ([x, y, width, height], color) = read_rect(old);
            *old = rect(x * wider, y * higher, width * wider, height * higher, color);
        }
        self.shown.clear();
        self.shown.resize(columns * rows, EMPTY);
        self.quads.clear();
        self.quads.resize(columns * rows, NOTHING);
        self.behind.resize(rows, Vec::new());
    }

    /// Takes in the rows that changed. Returns the ones it drew, which are more when the glyphs moved.
    pub fn update(
        &mut self,
        view: &View,
        rows: Dirty,
        setting: &Setting<'_>,
        glyphs: &mut impl Glyphs,
    ) -> Dirty {
        let (columns, height) = (view.content().columns(), view.content().rows());
        let all = Dirty {
            first: 0,
            last: height as i32 - 1,
        };
        let mut rows = rows;
        let mut is_resized = false;
        if self.shown.len() != columns * height || (self.columns, self.rows) != (columns, height) {
            self.resize(columns, height, setting.size);
            rows = all;
            is_resized = true;
        }
        if self.layout != glyphs.layout() {
            self.layout = glyphs.layout();
            self.resize(columns, height, setting.size);
            rows = all;
        }
        // After a resize xterm draws with the old selection first. That shows in the backgrounds it leaves,
        // and in what is cut off a glyph in the first column.
        if is_resized {
            self.take(view, rows, setting, glyphs);
        }
        self.selection = view.shown_selection().copied();
        self.take(view, rows, setting, glyphs);
        // A full atlas is emptied on the way, and what was placed before that is gone. It is larger each
        // time, so this ends.
        for _ in 0..8 {
            if self.layout == glyphs.layout() {
                break;
            }
            self.layout = glyphs.layout();
            self.resize(columns, height, setting.size);
            rows = all;
            self.take(view, rows, setting, glyphs);
        }
        self.draw_above(view, setting);
        rows
    }

    fn take(&mut self, view: &View, rows: Dirty, setting: &Setting<'_>, glyphs: &mut impl Glyphs) {
        let content = view.content();
        let buffer = content.buffer();
        let size = setting.size;
        let look = Look {
            colors: setting.colors,
            is_focused: view.is_focused(),
            cell_width: size.cell_width,
            cell_height: size.cell_height,
            line_width: setting.line_width,
        };
        let range = self.selection;
        let columns = self.columns;
        let marks: Vec<Mark> = setting.find.map_or_else(Vec::new, |_| {
            let lines = buffer.display_top + rows.first..=buffer.display_top + rows.last;
            view.marks()
                .filter(|mark| lines.contains(&mark.line))
                .collect()
        });

        let (style, _) = content.cursor();
        let shape = if view.is_focused() {
            style.into()
        } else {
            setting.unfocused_cursor
        };
        let is_cursor_there =
            view.is_cursor_started() && !content.is_cursor_hidden() && setting.is_cursor_on;
        let cursor_line = buffer.base + buffer.y;
        let cursor_column = (buffer.x.max(0) as usize).min(columns.saturating_sub(1));
        // As in xterm the cursor is only there when its row is among the ones drawn.
        self.cursor = None;

        for row in rows.first.max(0)..=rows.last {
            let line_number = row + buffer.display_top;
            let start = row as usize * columns;
            let Some(line) = buffer.line_at(line_number) else {
                self.shown[start..start + columns].fill(EMPTY);
                self.quads[start..start + columns].fill(NOTHING);
                self.behind[row as usize].clear();
                self.stretched.clear();
                continue;
            };
            let on_line = marks
                .iter()
                .copied()
                .filter(|mark| mark.line == line_number);
            let found = Found {
                marks: on_line.collect(),
            };
            let picked = selected(range.as_ref(), row, columns as i32);
            let is_cursor_row = is_cursor_there && line_number == cursor_line;
            let mut cursor_end = 0;
            let mut is_changed = false;
            for (column, cell) in line.cells().enumerate().take(columns) {
                let code = self.code(line, column, cell.content);
                let ext = if cell.bg & bg_flag::HAS_EXTENDED != 0 {
                    let extended = line.extended(column);
                    (extended.underline & !(7 << 26)) | (extended.underline_style() << 26)
                } else {
                    0
                };
                let mut cover = Cover {
                    is_selected: (picked.0..picked.1).contains(&(column as i32)),
                    ..Cover::default()
                };
                if let Some(find) = &setting.find
                    && !found.marks.is_empty()
                {
                    found.cover(&mut cover, column as i32, find);
                }
                let place = (column as u32, line_number as u32);
                let mut paint = resolve(cell, ext, code, place, &cover, &look);
                if is_cursor_row {
                    if column == cursor_column {
                        self.cursor = Some(Cursor {
                            column,
                            row,
                            cells: line.width(column),
                            shape,
                        });
                        cursor_end = column + line.width(column) as usize;
                    }
                    if shape == CursorShape::Block && (cursor_column..cursor_end).contains(&column)
                    {
                        paint.fg = color::RGB | setting.colors.cursor_accent.packed();
                        paint.bg = color::RGB | setting.colors.cursor.packed();
                    }
                }
                let last_bg = std::mem::replace(&mut self.last_bg, paint.bg);
                let is_joined = cell.content & content::IS_COMBINED != 0;
                let is_several = is_joined || code > 0xFFFF;
                let shown = Shown {
                    code: (!is_several).then_some(code),
                    paint,
                };
                let index = start + column;
                // As in xterm a cell that stays the same is left alone, also when the one before it has
                // another background now.
                if self.shown[index] == shown && !is_several {
                    continue;
                }
                is_changed = true;
                self.shown[index] = shown;
                self.quads[index] = if code == 0 {
                    NOTHING
                } else {
                    let text = if is_joined {
                        Text::Joined(&self.text)
                    } else {
                        Text::One(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
                    };
                    let glyph = glyphs.glyph(text, line.width(column), paint);
                    place_glyph(size, column, row, &glyph, paint.bg != last_bg)
                };
            }
            if is_changed {
                self.stretched.clear();
                self.draw_behind(row as usize, setting);
            }
        }
    }

    /// A cell's character as JavaScript counts them: the last UTF-16 unit when it holds several.
    fn code(&mut self, line: &Line, column: usize, cell: u32) -> u32 {
        if cell & content::IS_COMBINED == 0 {
            return cell & content::CODEPOINT_MASK;
        }
        self.text.clear();
        line.push_text(column, &mut self.text);
        self.text.encode_utf16().last().map_or(0, u32::from)
    }

    fn draw_behind(&mut self, row: usize, setting: &Setting<'_>) {
        let size = setting.size;
        let colors = setting.colors;
        let rects = &mut self.behind[row];
        rects.clear();
        let cells = &self.shown[row * self.columns..(row + 1) * self.columns];
        let mut start = 0;
        let mut current = (0, 0);
        let mut finish = |start: usize, end: usize, (bg, fg): (u32, u32)| {
            let is_inverse = fg & fg_flag::INVERSE != 0;
            if bg == 0 && !(is_inverse && fg != 0) {
                return;
            }
            let (named, own) = if is_inverse {
                (fg, colors.foreground)
            } else {
                (bg, colors.background)
            };
            let color = match named & color::MODE_MASK {
                color::PALETTE_16 | color::PALETTE_256 => colors.palette[(named & 0xFF) as usize],
                color::RGB => Color::from_packed(named & color::RGB_MASK),
                _ => own,
            };
            rects.push(rect(
                (start * size.cell_width as usize) as f64,
                (row * size.cell_height as usize) as f64,
                ((end - start) * size.cell_width as usize) as f64,
                f64::from(size.cell_height),
                color.opaque(),
            ));
        };
        for (column, cell) in cells.iter().enumerate() {
            let next = (cell.paint.bg, cell.paint.fg);
            let is_inverse = (next.1 | current.1) & fg_flag::INVERSE != 0;
            if next.0 != current.0 || (next.1 != current.1 && is_inverse) {
                finish(start, column, current);
                start = column;
                current = next;
            }
        }
        finish(start, cells.len(), current);
    }

    fn draw_above(&mut self, view: &View, setting: &Setting<'_>) {
        self.above.clear();
        let size = setting.size;
        let (wide, high) = (f64::from(size.cell_width), f64::from(size.cell_height));
        let ratio = size.ratio;
        if let Some(cursor) = self.cursor {
            let (x, y) = (cursor.column as f64 * wide, f64::from(cursor.row) * high);
            let width = f64::from(cursor.cells) * wide;
            let color = setting.colors.cursor;
            let left = rect(x, y, ratio, high, color);
            let bottom = rect(x, y + high - ratio, width, ratio, color);
            match cursor.shape {
                CursorShape::Bar => self.above.push(left),
                CursorShape::Underline => self.above.push(bottom),
                CursorShape::Outline => self.above.extend([
                    left,
                    bottom,
                    rect(x, y, width, ratio, color),
                    rect(x + width - ratio, y, ratio, high, color),
                ]),
                CursorShape::Block | CursorShape::None => {}
            }
        }

        let top = view.content().buffer().display_top;
        let last = self.rows as i32;
        if let Some(find) = &setting.find {
            for mark in view.marks().filter(|mark| mark.is_active && !mark.is_stale) {
                let row = mark.line - top;
                if !(0..last).contains(&row) {
                    continue;
                }
                let (x, y) = (f64::from(mark.column) * wide, f64::from(row) * high);
                let width = f64::from(mark.width) * wide;
                let color = find.current_edge;
                self.above.extend([
                    rect(x - ratio, y - ratio, width + 2.0 * ratio, ratio, color),
                    rect(x - ratio, y + high, width + 2.0 * ratio, ratio, color),
                    rect(x - ratio, y, ratio, high, color),
                    rect(x + width, y, ratio, high, color),
                ]);
            }
        }
        if let Some(link) = view.hovered() {
            for line in link.start.y..=link.end.y {
                let row = line - 1 - top;
                if !(0..last).contains(&row) {
                    continue;
                }
                let start = if line == link.start.y {
                    link.start.x - 1
                } else {
                    0
                };
                let end = if line == link.end.y {
                    link.end.x
                } else {
                    self.columns as i32
                };
                self.above.push(rect(
                    f64::from(start) * wide,
                    f64::from(row + 1) * high - ratio - 1.0,
                    f64::from(end - start) * wide,
                    ratio,
                    setting.colors.foreground,
                ));
            }
        }
    }

    /// The rectangles under the text: the whole canvas first, then the cells with a color of their own.
    pub fn push_behind(&self, setting: &Setting<'_>, bytes: &mut Vec<u8>) {
        let (width, height) = (
            self.columns * setting.size.cell_width as usize,
            self.rows * setting.size.cell_height as usize,
        );
        bytes.extend(rect(
            0.0,
            0.0,
            width as f64,
            height as f64,
            setting.colors.background,
        ));
        bytes.extend_from_slice(self.stretched.as_flattened());
        for row in &self.behind {
            bytes.extend_from_slice(row.as_flattened());
        }
    }

    /// The glyphs, without the empty cells.
    pub fn push_glyphs(&self, bytes: &mut Vec<u8>) {
        for quad in &self.quads {
            if *quad != NOTHING {
                bytes.extend_from_slice(quad);
            }
        }
    }

    /// The rectangles over the text.
    #[must_use]
    pub fn above(&self) -> &[Rect] {
        &self.above
    }
}

fn place_glyph(size: &CellSize, column: usize, row: i32, glyph: &Glyph, is_edge: bool) -> Quad {
    if glyph.width == 0 {
        return NOTHING;
    }
    // Next to another background, what leaves the cell on its left is cut off.
    let room = (size.cell_width.cast_signed() - size.char_width.cast_signed()).div_euclid(2);
    let left = i32::from(glyph.left);
    let clip = if is_edge && left > room {
        left - room
    } else {
        0
    };
    if clip >= i32::from(glyph.width) {
        return NOTHING;
    }
    quad(
        column as i32 * size.cell_width.cast_signed() - left + clip + size.char_left,
        row * size.cell_height.cast_signed() - i32::from(glyph.top) + size.char_top,
        clip as u16,
        glyph,
    )
}
