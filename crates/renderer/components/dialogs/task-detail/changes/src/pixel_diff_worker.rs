//! Compares two pictures pixel by pixel: `pixel-diff.worker.ts`.
//!
//! The original does it in a worker. A screen of the port has no threads, so here it is done a row at a time, and
//! `pixel_diff_client` lets the page go on between rows.

use kangentic_pixelmatch::{Pair, Pixel, PixelMatch};

/// One picture, drawn from the top left of the canvas both share.
pub struct Picture {
    /// Its own size, which can be smaller than the canvas.
    pub size: (usize, usize),
    /// Four bytes for each pixel of the canvas.
    pub pixels: Vec<u8>,
}

impl Picture {
    fn covers(&self, column: usize, row: usize) -> bool {
        column < self.size.0 && row < self.size.1
    }

    fn pixels(&self) -> &[Pixel] {
        self.pixels.as_chunks().0
    }
}

/// A comparison that is under way.
pub struct Comparison {
    before: Picture,
    after: Picture,
    width: usize,
    height: usize,
    color: [u8; 3],
    next_row: usize,
    matches: PixelMatch,
    /// See-through but for the pixels that changed.
    mask: Vec<u8>,
    changed_pixels: u32,
}

impl Comparison {
    /// None when a picture does not fill the canvas.
    #[must_use]
    pub fn new(
        before: Picture,
        after: Picture,
        (width, height): (usize, usize),
        color: [u8; 3],
    ) -> Option<Self> {
        let length = width * height * 4;
        (before.pixels.len() == length && after.pixels.len() == length).then(|| Self {
            before,
            after,
            width,
            height,
            color,
            next_row: 0,
            matches: PixelMatch::default(),
            mask: vec![0; length],
            changed_pixels: 0,
        })
    }

    /// Compares one more row. False when there is none left.
    pub fn step(&mut self) -> bool {
        let row = self.next_row;
        if row >= self.height {
            return false;
        }
        self.next_row += 1;
        let (before, after) = (&self.before, &self.after);
        let (mask, changed_pixels) = (&mut self.mask, &mut self.changed_pixels);
        let [red, green, blue] = self.color;
        let mut mark = |place: usize| {
            mask[place * 4..place * 4 + 4].copy_from_slice(&[red, green, blue, 255]);
            *changed_pixels += 1;
        };
        // What only one of them covers has changed, whatever it looks like.
        let has_one_size = before.size == after.size;
        if !has_one_size {
            for column in 0..self.width {
                if before.covers(column, row) != after.covers(column, row) {
                    mark(row * self.width + column);
                }
            }
        }
        let pair = Pair {
            first: after.pixels(),
            second: before.pixels(),
            width: self.width,
            height: self.height,
        };
        let is_in_both =
            |column| has_one_size || (before.covers(column, row) && after.covers(column, row));
        self.matches.row(pair, row, is_in_both, mark);
        true
    }

    #[must_use]
    pub fn mask(&self) -> &[u8] {
        &self.mask
    }

    #[must_use]
    pub fn changed_pixels(&self) -> u32 {
        self.changed_pixels
    }
}
