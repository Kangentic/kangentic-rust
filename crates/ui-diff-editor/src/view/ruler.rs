//! The marks beside the text that stand for all of it. A port of `decorationsOverviewRuler.js` and
//! `overviewZoneManager.js`.

use super::layout::Layout;
use super::scroll::{float, whole};

/// The smallest height of a mark for a decoration, of one for a change, and the height of the cursor's.
const DECORATION: f64 = 6.0;
const CHANGE: f64 = 4.0;
const CURSOR: f64 = 2.0;

/// A canvas and what it stands for.
#[derive(Clone, Copy, Debug)]
pub struct Ruler<'view> {
    pub layout: &'view Layout,
    /// How much there is to scroll.
    pub content: i64,
    /// The height of the canvas in its own pixels.
    pub height: f64,
    /// How many of them are one pixel of the page.
    pub ratio: f64,
}

/// From where to where a mark goes, in pixels of the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub from: i64,
    pub to: i64,
}

impl Ruler<'_> {
    fn top(&self, row: usize) -> i64 {
        i64::try_from(self.layout.top(row)).unwrap_or(i64::MAX)
    }

    fn row_height(&self) -> i64 {
        i64::try_from(self.layout.row_height()).unwrap_or(0)
    }

    /// The marks of decorations of one color, each from its first to its last row.
    #[must_use]
    pub fn decorations(&self, rows: &[(usize, usize)]) -> Vec<Mark> {
        let height = whole(self.height);
        let scale = float(height) / float(self.content);
        let smallest = whole(DECORATION * self.ratio);
        let half = smallest / 2;
        let mut marks: Vec<Mark> = Vec::new();
        for (first, last) in rows {
            let mut from = whole(float(self.top(*first)) * scale);
            let mut to = whole(float(self.top(*last) + self.row_height()) * scale);
            if to - from < smallest {
                let middle = i64::midpoint(from, to);
                let middle = if middle < half {
                    half
                } else if middle + half > height {
                    height - half
                } else {
                    middle
                };
                (from, to) = (middle - half, middle + half);
            }
            match marks.last_mut() {
                Some(last) if from <= last.to + 1 => last.to = last.to.max(to),
                _ => marks.push(Mark { from, to }),
            }
        }
        marks
    }

    #[must_use]
    pub fn cursor(&self, row: usize) -> Mark {
        let height = whole(self.height);
        let scale = float(height) / float(self.content);
        let size = whole(CURSOR * self.ratio);
        let half = size / 2;
        let middle = whole(float(self.top(row)) * scale);
        let middle = if middle < half {
            half
        } else if middle + half > height {
            height - half
        } else {
            middle
        };
        Mark {
            from: middle - half,
            to: middle - half + size,
        }
    }

    /// The marks of all cursors. Those that touch are one.
    #[must_use]
    pub fn cursors(&self, mut rows: Vec<usize>) -> Vec<Mark> {
        rows.sort_unstable();
        let mut marks: Vec<Mark> = Vec::with_capacity(rows.len());
        for row in rows {
            let mark = self.cursor(row);
            match marks.last_mut() {
                Some(last) if mark.from <= last.to + 1 => last.to = last.to.max(mark.to),
                _ => marks.push(mark),
            }
        }
        marks
    }

    /// The marks of the changes, each from its first row to the one after its last.
    #[must_use]
    pub fn changes(&self, rows: &[(usize, usize)]) -> Vec<Mark> {
        let height = whole(self.height.floor());
        let scale = float(height) / float(self.content);
        let smallest = whole((CHANGE * self.ratio / 2.0).floor());
        let row_height = self.row_height();
        let mut marks: Vec<Mark> = rows
            .iter()
            .map(|(first, end)| {
                let top = self.top(*first);
                let count = i64::try_from(end.saturating_sub(*first)).unwrap_or(0);
                let bottom = if count == 0 {
                    self.top(*end) + row_height
                } else {
                    top + count * row_height
                };
                let from = whole((scale * float(top)).floor());
                let to = whole((scale * float(bottom)).floor());
                let mut middle = i64::midpoint(from, to);
                let half = (to - middle).max(smallest);
                if middle - half < 0 {
                    middle = half;
                }
                if middle + half > height {
                    middle = height - half;
                }
                Mark {
                    from: middle - half,
                    to: middle + half,
                }
            })
            .collect();
        marks.sort_by_key(|mark| (mark.from, mark.to));
        let mut joined: Vec<Mark> = Vec::with_capacity(marks.len());
        for mark in marks {
            match joined.last_mut() {
                Some(last) if last.to >= mark.from => last.to = last.to.max(mark.to),
                _ => joined.push(mark),
            }
        }
        joined
    }
}
