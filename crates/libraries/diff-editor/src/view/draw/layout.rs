//! How high each row stands, with the zones between them. A port of `linesLayout.js` for rows that are all as high.

/// Room between two rows for something that is not text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    /// Whose it is. The layout gives it back and does not read it.
    pub id: usize,
    /// The row above it, or 0.
    pub after: usize,
    /// Which comes first of two after the same row.
    pub ordinal: usize,
    pub height: usize,
    /// The text can be scrolled sideways at least this far.
    pub min_width: usize,
}

/// A zone and where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedZone {
    pub zone: Zone,
    pub top: usize,
}

/// The rows in a part of the height: `getLinesViewportData`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisibleRows {
    pub first: usize,
    pub last: usize,
    /// How much lower everything is than it is drawn. A browser is not exact with places far down a page.
    pub shift: usize,
    /// Where each row is drawn.
    pub tops: Vec<usize>,
    /// The row in the middle.
    pub middle: usize,
    /// The first and the last row that are not cut off.
    pub first_whole: usize,
    pub last_whole: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    row_count: usize,
    row_height: usize,
    /// From top to bottom.
    zones: Vec<Zone>,
    /// The height of the zones before each one, and of all.
    zones_before: Vec<usize>,
    min_width: usize,
}

impl Layout {
    #[must_use]
    pub fn new(row_count: usize, row_height: usize) -> Self {
        Self {
            row_count,
            row_height,
            zones: Vec::new(),
            zones_before: vec![0],
            min_width: 0,
        }
    }

    pub fn set_row_count(&mut self, row_count: usize) {
        self.row_count = row_count;
    }

    /// Two zones in the same place stay in the order they come in.
    pub fn set_zones(&mut self, mut zones: Vec<Zone>) {
        zones.sort_by_key(|zone| (zone.after, zone.ordinal));
        self.zones_before = std::iter::once(0)
            .chain(zones.iter().scan(0, |height, zone| {
                *height += zone.height;
                Some(*height)
            }))
            .collect();
        self.min_width = zones.iter().map(|zone| zone.min_width).max().unwrap_or(0);
        self.zones = zones;
    }

    #[must_use]
    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    #[must_use]
    pub fn row_height(&self) -> usize {
        self.row_height
    }

    /// The height of all rows and zones.
    #[must_use]
    pub fn height(&self) -> usize {
        self.row_count * self.row_height + self.zones_before.last().copied().unwrap_or(0)
    }

    /// The widest of the widths the zones ask for.
    #[must_use]
    pub fn min_width(&self) -> usize {
        self.min_width
    }

    /// The height of the zones above a row.
    #[must_use]
    pub fn zones_above(&self, row: usize) -> usize {
        let count = self.zones.partition_point(|zone| zone.after < row);
        self.zones_before.get(count).copied().unwrap_or(0)
    }

    /// Where a row starts, below the zones above it.
    #[must_use]
    pub fn top(&self, row: usize) -> usize {
        row.saturating_sub(1) * self.row_height + self.zones_above(row)
    }

    /// Where the zones above a row start, or the row when there are none.
    #[must_use]
    pub fn top_with_zones(&self, row: usize) -> usize {
        row.saturating_sub(1) * self.row_height + self.zones_above(row.saturating_sub(1))
    }

    /// Where a row ends.
    #[must_use]
    pub fn bottom(&self, row: usize) -> usize {
        row * self.row_height + self.zones_above(row)
    }

    /// The row at a height. A zone stands for the row below it, and what is past the end for the last row.
    #[must_use]
    pub fn row_at(&self, height: usize) -> usize {
        let (mut low, mut high) = (1, self.row_count);
        while low < high {
            let middle = usize::midpoint(low, high);
            if height >= self.top(middle) + self.row_height {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low.min(self.row_count)
    }

    /// The rows between two heights.
    #[must_use]
    pub fn rows_between(&self, from: usize, to: usize) -> VisibleRows {
        // A browser rounds what is further down than this.
        const STEP: usize = 500_000;
        let first = self.row_at(from);
        let start = self.top(first);
        let shift = start / STEP * STEP / self.row_height * self.row_height;
        let center = from + to;
        let (mut last, mut middle) = (self.row_count, None);
        let mut tops = Vec::new();
        for row in first..=self.row_count {
            let top = self.top(row);
            tops.push(top - shift);
            if middle.is_none() && 2 * (top + self.row_height) > center {
                middle = Some(row);
            }
            if self.top(row + 1) >= to {
                last = row;
                break;
            }
        }
        let first_whole = first + usize::from(first < last && start < from);
        let last_whole =
            last - usize::from(first_whole < last && self.top(last) + self.row_height > to);
        VisibleRows {
            first,
            last,
            shift,
            tops,
            middle: middle.unwrap_or(last),
            first_whole,
            last_whole,
        }
    }

    fn placed(&self, index: usize) -> PlacedZone {
        let zone = self.zones[index];
        PlacedZone {
            zone,
            top: zone.after * self.row_height + self.zones_before[index],
        }
    }

    /// The zones between two heights.
    #[must_use]
    pub fn zones_between(&self, from: usize, to: usize) -> Vec<PlacedZone> {
        (self.first_below(from)..self.zones.len())
            .map(|index| self.placed(index))
            .take_while(|placed| placed.top < to)
            .collect()
    }

    /// The first zone that ends below a height. No zone ends above the one before it.
    fn first_below(&self, height: usize) -> usize {
        let (mut low, mut high) = (0, self.zones.len());
        while low < high {
            let middle = usize::midpoint(low, high);
            let placed = self.placed(middle);
            if height >= placed.top + placed.zone.height {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }

    /// The zone at a height.
    #[must_use]
    pub fn zone_at(&self, height: usize) -> Option<PlacedZone> {
        let index = self.first_below(height);
        (index < self.zones.len())
            .then(|| self.placed(index))
            .filter(|placed| placed.top <= height)
    }
}
