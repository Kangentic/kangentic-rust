//! One line of cells.
//!
//! Follows `common/buffer/BufferLine.ts` of xterm.js.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

/// Bits of a cell's `content`: the width (2), the joined mark (1) and the code point (21).
pub mod content {
    pub const CODEPOINT_MASK: u32 = 0x1F_FFFF;
    pub const IS_COMBINED: u32 = 0x20_0000;
    pub const HAS_CONTENT_MASK: u32 = 0x3F_FFFF;
    pub const WIDTH_MASK: u32 = 0xC0_0000;
    pub const WIDTH_SHIFT: u32 = 22;
}

/// Bits shared by a cell's `fg` and `bg`: how the low 24 bits name a color.
pub mod color {
    pub const RGB_MASK: u32 = 0xFF_FFFF;
    pub const MODE_MASK: u32 = 0x300_0000;
    pub const PALETTE_16: u32 = 0x100_0000;
    pub const PALETTE_256: u32 = 0x200_0000;
    pub const RGB: u32 = 0x300_0000;
}

/// Style bits of a cell's `fg`.
pub mod fg_flag {
    pub const INVERSE: u32 = 0x400_0000;
    pub const BOLD: u32 = 0x800_0000;
    pub const UNDERLINE: u32 = 0x1000_0000;
    pub const BLINK: u32 = 0x2000_0000;
    pub const INVISIBLE: u32 = 0x4000_0000;
    pub const STRIKETHROUGH: u32 = 0x8000_0000;
}

/// Style bits of a cell's `bg`.
pub mod bg_flag {
    pub const ITALIC: u32 = 0x400_0000;
    pub const DIM: u32 = 0x800_0000;
    pub const HAS_EXTENDED: u32 = 0x1000_0000;
    pub const PROTECTED: u32 = 0x2000_0000;
    pub const OVERLINE: u32 = 0x4000_0000;
}

/// What few cells carry: the underline's style and color in xterm's packing, and a link's number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extended {
    pub underline: u32,
    pub link: u32,
}

/// The color and style new cells take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attributes {
    pub fg: u32,
    pub bg: u32,
    pub extended: Extended,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub content: u32,
    pub fg: u32,
    pub bg: u32,
}

/// A cell nobody has written to, on a line that was cleared in no color.
const BLANK: Cell = Cell {
    content: 1 << content::WIDTH_SHIFT,
    fg: 0,
    bg: 0,
};

/// Values for the few columns that need one, in column order. An entry can outlive its cell, so it is
/// read only when the cell's own bits say it has one.
#[derive(Clone, Debug)]
struct Sparse<T>(Vec<(usize, T)>);

impl<T> Sparse<T> {
    const fn new() -> Self {
        Self(Vec::new())
    }

    fn get(&self, column: usize) -> Option<&T> {
        let index = self.0.binary_search_by_key(&column, |entry| entry.0).ok()?;
        self.0.get(index).map(|entry| &entry.1)
    }

    fn get_mut(&mut self, column: usize) -> Option<&mut T> {
        let index = self.0.binary_search_by_key(&column, |entry| entry.0).ok()?;
        self.0.get_mut(index).map(|entry| &mut entry.1)
    }

    fn set(&mut self, column: usize, value: T) {
        match self.0.binary_search_by_key(&column, |entry| entry.0) {
            Ok(index) => self.0[index].1 = value,
            Err(index) => self.0.insert(index, (column, value)),
        }
    }

    fn cut(&mut self, columns: usize) {
        self.0.retain(|entry| entry.0 < columns);
    }

    fn give_back_room(&mut self) {
        if self.0.capacity() > 2 * self.0.len() {
            self.0.shrink_to_fit();
        }
    }
}

/// Most lines end long before the last column, and a terminal keeps thousands of them. So a line holds its cells only
/// up to the last one written, and the ones after it are [`BLANK`].
#[derive(Clone, Debug)]
pub struct Line {
    cells: Vec<Cell>,
    columns: usize,
    combined: Sparse<String>,
    extended: Sparse<Extended>,
    /// The line continues the one above it.
    pub is_wrapped: bool,
}

impl Line {
    #[must_use]
    pub fn new(columns: usize, attributes: &Attributes, is_wrapped: bool) -> Self {
        let mut line = Self {
            cells: Vec::new(),
            columns,
            combined: Sparse::new(),
            extended: Sparse::new(),
            is_wrapped,
        };
        line.fill(attributes, false);
        line
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.columns
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.columns == 0
    }

    /// All of them, the blank ones included.
    pub fn cells(&self) -> impl Iterator<Item = &Cell> {
        let blank = self.columns - self.cells.len();
        self.cells.iter().chain(std::iter::repeat_n(&BLANK, blank))
    }

    #[must_use]
    pub fn cell(&self, column: usize) -> Option<&Cell> {
        let blank = (column < self.columns).then_some(&BLANK);
        self.cells.get(column).or(blank)
    }

    fn content(&self, column: usize) -> u32 {
        self.cell(column).map_or(0, |cell| cell.content)
    }

    fn make_room(&mut self, count: usize) {
        if count > self.cells.capacity() {
            let room = (2 * self.cells.capacity()).min(self.columns).max(count);
            self.cells.reserve_exact(room - self.cells.len());
        }
    }

    /// Makes the first `count` cells ones that can be written.
    fn hold(&mut self, count: usize) {
        if count > self.cells.len() {
            self.make_room(count);
            self.cells.resize(count, BLANK);
        }
    }

    fn put(&mut self, column: usize, cell: Cell) {
        if column >= self.cells.len() {
            if cell == BLANK {
                return;
            }
            self.hold(column + 1);
        }
        self.cells[column] = cell;
    }

    #[must_use]
    pub fn width(&self, column: usize) -> u32 {
        self.content(column) >> content::WIDTH_SHIFT
    }

    #[must_use]
    pub fn has_content(&self, column: usize) -> bool {
        self.content(column) & content::HAS_CONTENT_MASK != 0
    }

    /// How long the cell's text is in JavaScript, which counts in UTF-16 units.
    #[must_use]
    pub fn units(&self, column: usize) -> usize {
        let content = self.content(column);
        if content & content::IS_COMBINED != 0 {
            let text = self.combined.get(column).map_or("", String::as_str);
            text.encode_utf16().count()
        } else {
            match content & content::CODEPOINT_MASK {
                0 => 0,
                0x1_0000.. => 2,
                _ => 1,
            }
        }
    }

    /// Whether a space was printed in the cell. An empty cell is not one.
    #[must_use]
    pub fn is_space(&self, column: usize) -> bool {
        self.content(column) & content::HAS_CONTENT_MASK == u32::from(' ')
    }

    fn is_protected(&self, column: usize) -> bool {
        self.cells
            .get(column)
            .is_some_and(|cell| cell.bg & bg_flag::PROTECTED != 0)
    }

    #[must_use]
    pub fn extended(&self, column: usize) -> Extended {
        match self.cells.get(column) {
            Some(cell) if cell.bg & bg_flag::HAS_EXTENDED != 0 => {
                self.extended.get(column).copied().unwrap_or_default()
            }
            _ => Extended::default(),
        }
    }

    /// Adds the cell's text to `text`. An empty cell adds nothing.
    pub fn push_text(&self, column: usize, text: &mut String) {
        let content = self.content(column);
        if content & content::IS_COMBINED != 0 {
            text.push_str(self.combined.get(column).map_or("", String::as_str));
        } else if content & content::CODEPOINT_MASK != 0 {
            text.push(
                char::from_u32(content & content::CODEPOINT_MASK)
                    .unwrap_or(char::REPLACEMENT_CHARACTER),
            );
        }
    }

    /// The bytes that letters with marks on them take.
    pub(super) fn combined_len(&self) -> usize {
        self.combined.0.iter().map(|(_, text)| text.len()).sum()
    }

    /// Writes one cell. A column past the end is ignored, as a write past a typed array is.
    pub fn set(&mut self, column: usize, code: u32, width: u32, attributes: &Attributes) {
        if column >= self.columns {
            return;
        }
        let cell = Cell {
            content: code | (width << content::WIDTH_SHIFT),
            fg: attributes.fg,
            bg: attributes.bg,
        };
        self.put(column, cell);
        if attributes.bg & bg_flag::HAS_EXTENDED != 0 {
            self.extended.set(column, attributes.extended);
        }
    }

    pub fn set_blank(&mut self, column: usize, attributes: &Attributes) {
        self.set(column, 0, 1, attributes);
    }

    /// Joins a combining character to the one already in the cell.
    pub fn add_codepoint(&mut self, column: usize, code: char, width: u32) {
        if column >= self.columns {
            return;
        }
        self.hold(column + 1);
        let cell = &mut self.cells[column];
        if cell.content & content::IS_COMBINED != 0 {
            // In place, because a program can join any number of them to one cell.
            if let Some(text) = self.combined.get_mut(column) {
                text.push(code);
            }
        } else if let Some(first) =
            char::from_u32(cell.content & content::CODEPOINT_MASK).filter(|first| *first != '\0')
        {
            self.combined.set(column, String::from_iter([first, code]));
            cell.content = (cell.content & !content::CODEPOINT_MASK) | content::IS_COMBINED;
        } else {
            cell.content = u32::from(code) | (1 << content::WIDTH_SHIFT);
        }
        if width != 0 {
            cell.content = (cell.content & !content::WIDTH_MASK) | (width << content::WIDTH_SHIFT);
        }
    }

    fn move_within(&mut self, from: usize, to: usize) {
        let cell = self.cell(from).copied().unwrap_or_default();
        if cell.content & content::IS_COMBINED != 0 {
            let text = self.combined.get(from).cloned().unwrap_or_default();
            self.combined.set(to, text);
        }
        if cell.bg & bg_flag::HAS_EXTENDED != 0 {
            let extended = self.extended.get(from).copied().unwrap_or_default();
            self.extended.set(to, extended);
        }
        self.put(to, cell);
    }

    pub fn insert_cells(&mut self, column: usize, count: usize, attributes: &Attributes) {
        let length = self.len();
        let column = column % length;
        if column > 0 && self.width(column - 1) == 2 {
            self.set_blank(column - 1, attributes);
        }
        if count < length - column {
            for index in (0..length - column - count).rev() {
                self.move_within(column + index, column + count + index);
            }
            for index in column..column + count {
                self.set_blank(index, attributes);
            }
        } else {
            for index in column..length {
                self.set_blank(index, attributes);
            }
        }
        if self.width(length - 1) == 2 {
            self.set_blank(length - 1, attributes);
        }
    }

    pub fn delete_cells(&mut self, column: usize, count: usize, attributes: &Attributes) {
        let length = self.len();
        let column = column % length;
        if count < length - column {
            for index in column..length - count {
                self.move_within(index + count, index);
            }
            for index in length - count..length {
                self.set_blank(index, attributes);
            }
        } else {
            for index in column..length {
                self.set_blank(index, attributes);
            }
        }
        if column > 0 && self.width(column - 1) == 2 {
            self.set_blank(column - 1, attributes);
        }
        if self.width(column) == 0 && !self.has_content(column) {
            self.set_blank(column, attributes);
        }
    }

    pub fn replace_cells(
        &mut self,
        start: usize,
        end: usize,
        attributes: &Attributes,
        respect_protect: bool,
    ) {
        let keeps = |line: &Self, column: usize| respect_protect && line.is_protected(column);
        if start > 0 && self.width(start - 1) == 2 && !keeps(self, start - 1) {
            self.set_blank(start - 1, attributes);
        }
        if end > 0 && end < self.len() && self.width(end - 1) == 2 && !keeps(self, end) {
            self.set_blank(end, attributes);
        }
        for column in start..end.min(self.len()) {
            if !keeps(self, column) {
                self.set_blank(column, attributes);
            }
        }
    }

    pub fn resize(&mut self, columns: usize, attributes: &Attributes) {
        let length = self.len();
        self.columns = columns;
        if columns > length {
            for column in length..columns {
                self.set_blank(column, attributes);
            }
        } else if columns < length {
            self.cells.truncate(columns);
            self.combined.cut(columns);
            self.extended.cut(columns);
            if columns > 0 && self.width(columns - 1) == 2 {
                self.set_blank(columns - 1, attributes);
            }
        }
    }

    pub fn fill(&mut self, attributes: &Attributes, respect_protect: bool) {
        if !respect_protect {
            self.combined.0.clear();
            self.extended.0.clear();
            self.cells.clear();
            let blank = Cell {
                fg: attributes.fg,
                bg: attributes.bg,
                ..BLANK
            };
            if blank == BLANK {
                return;
            }
            if blank.bg & bg_flag::HAS_EXTENDED == 0 {
                self.cells.resize(self.columns, blank);
                return;
            }
        }
        for column in 0..self.len() {
            if !respect_protect || !self.is_protected(column) {
                self.set_blank(column, attributes);
            }
        }
    }

    /// Makes this a blank line of `columns` cells, in the memory it already has. What its text did not need goes, or
    /// each line would end up as long as the longest one that was ever in its place.
    pub(super) fn recycle(&mut self, columns: usize, attributes: &Attributes, is_wrapped: bool) {
        if self.cells.capacity() > 2 * self.cells.len() {
            self.cells.shrink_to_fit();
        }
        self.combined.give_back_room();
        self.extended.give_back_room();
        self.columns = columns;
        self.fill(attributes, false);
        self.is_wrapped = is_wrapped;
    }

    /// Writes the plain characters at the start of `run`, up to `room` of them. Returns how many.
    pub(super) fn write_ascii(
        &mut self,
        column: usize,
        run: &[u8],
        room: usize,
        attributes: &Attributes,
    ) -> usize {
        let room = room.min(self.columns.saturating_sub(column));
        let run = &run[..run.len().min(room)];
        let written = run
            .iter()
            .position(|code| !code.is_ascii())
            .unwrap_or(run.len());
        self.hold(column);
        self.make_room(column + written);
        let printed = |code: &u8| Cell {
            content: u32::from(*code) | (1 << content::WIDTH_SHIFT),
            fg: attributes.fg,
            bg: attributes.bg,
        };
        let there = &mut self.cells[column..];
        let (over, after) = run[..written].split_at(written.min(there.len()));
        for (cell, code) in there.iter_mut().zip(over) {
            *cell = printed(code);
        }
        self.cells.extend(after.iter().map(printed));
        if attributes.bg & bg_flag::HAS_EXTENDED != 0 {
            (column..column + written)
                .for_each(|index| self.extended.set(index, attributes.extended));
        }
        written
    }

    /// The numbers of the links on this line.
    pub(super) fn links(&self) -> impl Iterator<Item = u32> + '_ {
        self.extended
            .0
            .iter()
            .map(|(_, extended)| extended.link)
            .filter(|link| *link != 0)
    }

    /// The column after the last cell with text in it.
    #[must_use]
    pub fn trimmed_len(&self) -> usize {
        let last = self
            .cells
            .iter()
            .rposition(|cell| cell.content & content::HAS_CONTENT_MASK != 0);
        last.map_or(0, |column| column + self.width(column) as usize)
    }

    /// Copies one cell from another line. A column past either end is ignored.
    pub(super) fn copy_cell_from(&mut self, source: &Self, from: usize, to: usize) {
        let Some(cell) = source.cell(from).filter(|_| to < self.columns) else {
            return;
        };
        self.put(to, *cell);
        if cell.content & content::IS_COMBINED != 0 {
            self.combined
                .set(to, source.combined.get(from).cloned().unwrap_or_default());
        }
        if cell.bg & bg_flag::HAS_EXTENDED != 0 {
            self.extended
                .set(to, source.extended.get(from).copied().unwrap_or_default());
        }
    }

    pub(super) fn copy_cell_within(&mut self, from: usize, to: usize) {
        if from < self.len() && to < self.len() {
            self.move_within(from, to);
        }
    }

    /// The text from `start` up to `end`. An empty cell reads as a space.
    #[must_use]
    pub fn text(&self, trim_right: bool, start: usize, end: Option<usize>) -> String {
        let mut end = end.unwrap_or(self.len());
        if trim_right {
            end = end.min(self.trimmed_len());
        }
        let mut text = String::new();
        let mut column = start;
        while column < end {
            if self.has_content(column) {
                self.push_text(column, &mut text);
            } else {
                text.push(' ');
            }
            column += (self.width(column) as usize).max(1);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_holds_no_more_than_its_text() {
        let plain = Attributes::default();
        let mut line = Line::new(200, &plain, false);
        assert_eq!((line.len(), line.cells.capacity()), (200, 0));
        let text = [b'x'; 150];
        assert_eq!(line.write_ascii(0, &text, 200, &plain), 150);
        assert_eq!(line.cells.capacity(), 150);
        assert_eq!(line.cells().count(), 200);
        assert_eq!(
            (line.width(199), line.width(200)),
            (1, 0),
            "a blank cell, and none"
        );

        // Its place goes to a short line, and that one leaves it to another.
        line.recycle(200, &plain, false);
        line.write_ascii(0, &text[..10], 200, &plain);
        line.recycle(200, &plain, false);
        assert_eq!(line.cells.capacity(), 10);

        let red = Attributes {
            bg: color::PALETTE_16 | 1,
            ..plain
        };
        line.recycle(200, &red, false);
        assert_eq!(line.cells().filter(|cell| cell.bg == red.bg).count(), 200);
    }
    #[test]
    fn a_change_past_the_end_of_a_line_does_nothing() {
        let plain = Attributes::default();
        let mut line = Line::new(3, &plain, false);
        line.set(0, u32::from('a'), 1, &plain);
        line.add_codepoint(3, '\u{301}', 0);
        line.copy_cell_from(&line.clone(), 0, 3);
        line.copy_cell_from(&line.clone(), 3, 1);
        assert_eq!((line.len(), line.cells().count()), (3, 3));
        assert_eq!(line.text(false, 0, None), "a  ");
    }

    #[test]
    fn a_line_filled_with_a_link_has_it_in_each_cell() {
        let extended = Extended {
            link: 7,
            ..Extended::default()
        };
        let linked = Attributes {
            bg: bg_flag::HAS_EXTENDED,
            extended,
            ..Attributes::default()
        };
        let mut line = Line::new(3, &Attributes::default(), false);
        line.fill(&linked, false);
        assert_eq!(line.links().collect::<Vec<_>>(), [7, 7, 7]);
        assert!(line.cells().all(|cell| cell.bg == bg_flag::HAS_EXTENDED));
    }

    /// A full history writes each new line in the place of its oldest one. A terminal open for days would grow for ever
    /// if a place kept the room of the most links, underlines and marks that ever stood in it.
    #[test]
    fn a_line_gives_back_the_room_of_its_links_and_marks() {
        let plain = Attributes::default();
        let mut linked = plain;
        linked.extended.link = 7;
        linked.update_extended();
        let mut line = Line::new(200, &plain, false);
        line.write_ascii(0, &[b'x'; 150], 200, &linked);
        for column in 0..100 {
            line.add_codepoint(column, '\u{301}', 0);
        }
        assert_eq!((line.extended.0.len(), line.combined.0.len()), (150, 100));

        line.recycle(200, &plain, false);
        line.write_ascii(0, &[b'x'; 10], 200, &linked);
        line.add_codepoint(3, '\u{301}', 0);
        line.recycle(200, &plain, false);
        assert!(line.extended.0.capacity() <= 20);
        assert!(line.combined.0.capacity() <= 2);
        line.recycle(200, &plain, false);
        assert_eq!(
            (line.extended.0.capacity(), line.combined.0.capacity()),
            (0, 0)
        );
    }
}
