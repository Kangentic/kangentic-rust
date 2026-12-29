//! Glyphs that were drawn already, kept on a few large images.
//!
//! xterm keeps its images as canvases and merges small ones into larger ones as they fill up. Here they
//! are plain memory, so a page can send a texture only the rows that are new. When all are full they are
//! emptied and twice as large from then on, so in the end everything on the screen fits.

use std::collections::HashMap;

use super::cells::Paint;
use super::glyph::{self, Drawn, Style};
use super::pen::Pen;

/// A shader reads this many images at once, which every WebGL2 can.
pub const MOST_PAGES: usize = 16;
const FIRST_SIZE: u32 = 512;
const LARGEST_SIZE: u32 = 4096;
/// Glyphs whose heights are this close share a row.
const HEIGHT_STEP: u32 = 4;

/// Where a glyph is on its page, and where it goes from its cell's corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Glyph {
    pub page: u16,
    pub x: u16,
    pub y: u16,
    /// 0 when there is nothing to see.
    pub width: u16,
    pub height: u16,
    pub left: i16,
    pub top: i16,
}

/// What a cell shows: one character, or several that were joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text<'a> {
    One(char),
    Joined(&'a str),
}

/// Rows of pixels that were filled in, first and one past the last.
pub type Filled = (u32, u32);

#[derive(Debug)]
struct Row {
    y: u32,
    height: u32,
    x: u32,
}

/// One image. It is square.
#[derive(Debug)]
pub struct Page {
    size: u32,
    pixels: Vec<u8>,
    rows: Vec<Row>,
    /// Every change since the page was new, in order.
    filled: Vec<Filled>,
}

impl Page {
    fn new(size: u32) -> Self {
        Self {
            size,
            pixels: vec![0; (size * size * 4) as usize],
            rows: Vec::new(),
            filled: Vec::new(),
        }
    }

    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// Whole rows of pixels as red, green, blue and alpha.
    #[must_use]
    pub fn pixels(&self, (first, end): Filled) -> &[u8] {
        let stride = self.size as usize * 4;
        self.pixels
            .get(first as usize * stride..end as usize * stride)
            .unwrap_or_default()
    }

    /// How often the page changed. A page's copy that is this far along is up to date.
    #[must_use]
    pub const fn changes(&self) -> usize {
        self.filled.len()
    }

    /// The rows that changed after the first `seen` changes.
    #[must_use]
    pub fn filled_since(&self, seen: usize) -> Option<Filled> {
        self.filled
            .get(seen..)?
            .iter()
            .copied()
            .reduce(|all, next| (all.0.min(next.0), all.1.max(next.1)))
    }

    /// Finds room for a glyph and puts it there.
    fn add(&mut self, drawn: &Drawn) -> Option<(u32, u32)> {
        let height = drawn.height.next_multiple_of(HEIGHT_STEP);
        let used = self.rows.last().map_or(0, |row| row.y + row.height);
        let index = self
            .rows
            .iter()
            .position(|row| row.height == height && row.x + drawn.width <= self.size);
        let index = match index {
            Some(index) => index,
            None if used + height <= self.size && drawn.width <= self.size => {
                self.rows.push(Row {
                    y: used,
                    height,
                    x: 0,
                });
                self.rows.len() - 1
            }
            None => return None,
        };
        let row = self.rows.get_mut(index)?;
        let (x, y) = (row.x, row.y);
        row.x += drawn.width;

        let length = (drawn.width * 4) as usize;
        for (index, source) in drawn.pixels.chunks_exact(length).enumerate() {
            let start = (((y + index as u32) * self.size + x) * 4) as usize;
            self.pixels[start..start + length].copy_from_slice(source);
        }
        self.filled.push((y, y + drawn.height));
        Some((x, y))
    }
}

/// Where a scene gets its glyphs from.
pub trait Glyphs {
    /// `cells` is how many cells the text takes.
    fn glyph(&mut self, text: Text<'_>, cells: u32, paint: Paint) -> Glyph;
    /// Changes when every glyph handed out before is no longer where it was.
    fn layout(&self) -> u64;
}

#[derive(Debug)]
pub struct Atlas<P> {
    pen: P,
    style: Style,
    size: u32,
    largest: u32,
    pages: Vec<Page>,
    one: HashMap<(char, Paint), Glyph>,
    joined: HashMap<String, HashMap<Paint, Glyph>>,
    layout: u64,
}

impl<P> Atlas<P> {
    pub fn new(pen: P, style: Style) -> Self {
        Self {
            pen,
            style,
            size: FIRST_SIZE,
            largest: LARGEST_SIZE,
            pages: Vec::new(),
            one: HashMap::new(),
            joined: HashMap::new(),
            layout: 1,
        }
    }

    pub const fn style(&self) -> &Style {
        &self.style
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// Forgets every glyph, so each is drawn again. A font that finished loading needs this.
    pub fn clear(&mut self) {
        if !self.pages.is_empty() || !self.one.is_empty() || !self.joined.is_empty() {
            self.pages.clear();
            self.one.clear();
            self.joined.clear();
            self.layout += 1;
        }
    }

    fn place(&mut self, drawn: &Drawn) -> Glyph {
        let mut glyph = Glyph {
            width: drawn.width as u16,
            height: drawn.height as u16,
            left: drawn.left as i16,
            top: drawn.top as i16,
            ..Glyph::default()
        };
        loop {
            for (index, page) in self.pages.iter_mut().enumerate() {
                if let Some((x, y)) = page.add(drawn) {
                    (glyph.page, glyph.x, glyph.y) = (index as u16, x as u16, y as u16);
                    return glyph;
                }
            }
            if self.pages.len() < MOST_PAGES && drawn.width.max(drawn.height) < self.size {
                self.pages.push(Page::new(self.size));
            } else if self.size < self.largest {
                self.size *= 2;
                self.clear();
            } else if drawn.width.max(drawn.height) < self.size {
                self.clear();
            } else {
                return Glyph::default();
            }
        }
    }
}

impl<P: Pen> Atlas<P> {
    fn draw(&mut self, text: &str, cells: u32, paint: Paint) -> Glyph {
        glyph::draw(&mut self.pen, &self.style, text, cells, paint, self.largest)
            .map_or_else(Glyph::default, |drawn| self.place(&drawn))
    }
}

impl<P: Pen> Glyphs for Atlas<P> {
    fn glyph(&mut self, text: Text<'_>, cells: u32, paint: Paint) -> Glyph {
        match text {
            Text::One(character) => {
                if let Some(glyph) = self.one.get(&(character, paint)) {
                    return *glyph;
                }
                let glyph = self.draw(character.encode_utf8(&mut [0; 4]), cells, paint);
                self.one.insert((character, paint), glyph);
                glyph
            }
            Text::Joined(text) => {
                if let Some(glyph) = self.joined.get(text).and_then(|glyphs| glyphs.get(&paint)) {
                    return *glyph;
                }
                let glyph = self.draw(text, cells, paint);
                self.joined
                    .entry(text.to_owned())
                    .or_default()
                    .insert(paint, glyph);
                glyph
            }
        }
    }

    fn layout(&self) -> u64 {
        self.layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::color::{Color, Colors, Theme};
    use crate::draw::size::CellSize;

    fn square(size: u32) -> Drawn {
        Drawn {
            width: size,
            height: size,
            left: 0,
            top: 0,
            pixels: vec![1; (size * size * 4) as usize],
        }
    }

    /// More glyphs than the largest pages hold: all are forgotten, and the new one gets a place.
    #[test]
    fn full_pages_of_the_largest_size_are_emptied() {
        let black = Color(0xFF);
        let theme = Theme {
            foreground: black,
            background: black,
            cursor: black,
            cursor_accent: black,
            selection: black,
            selection_inactive: None,
            selection_foreground: None,
            palette: [black; 16],
        };
        let style = Style {
            family: String::new(),
            size: 1.0,
            weight: String::new(),
            bold_weight: String::new(),
            cell: CellSize::default(),
            colors: Colors::from(&theme),
        };
        let mut atlas = Atlas::new((), style);
        (atlas.size, atlas.largest) = (8, 8);
        for number in 0..MOST_PAGES * 4 {
            let glyph = atlas.place(&square(4));
            let place = (glyph.page as usize, glyph.x, glyph.y);
            let expected = [(0, 0), (4, 0), (0, 4), (4, 4)][number % 4];
            assert_eq!(place, (number / 4, expected.0, expected.1));
        }
        assert_eq!((atlas.pages.len(), atlas.layout), (MOST_PAGES, 1));

        let glyph = atlas.place(&square(4));
        assert_eq!((glyph.page, glyph.x, glyph.y, glyph.width), (0, 0, 0, 4));
        assert_eq!((atlas.pages.len(), atlas.layout), (1, 2));
        assert_eq!(atlas.pages[0].size(), 8);
        // One as large as a page is left out, and takes nothing away.
        assert_eq!(atlas.place(&square(8)), Glyph::default());
        assert_eq!((atlas.pages.len(), atlas.layout), (1, 2));
    }
}
