//! Where each row of a list starts, and how high it is.

/// Reckoned again only from the first row that changed.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    /// Of each row, as of the last time it was reckoned: where it starts, and its height.
    starts: Vec<f64>,
    heights: Vec<f64>,
    /// Other rows than when it was last reckoned.
    is_stale: bool,
    /// By how much rows changed since then.
    pending: Vec<(usize, f64)>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            starts: Vec::new(),
            heights: Vec::new(),
            is_stale: true,
            pending: Vec::new(),
        }
    }
}

impl Layout {
    /// Other rows are in the list, so nothing that is known holds.
    pub const fn forget(&mut self) {
        self.is_stale = true;
    }

    pub const fn is_stale(&self) -> bool {
        self.is_stale
    }

    /// The height of a row became this much more. It counts from the next [`Layout::reckon`] on.
    pub fn changed(&mut self, index: usize, change: f64) {
        self.pending.push((index, change));
    }

    /// For a list of `count` rows, the first of which starts at `begin`.
    pub fn reckon(&mut self, count: usize, begin: f64, height_of: impl Fn(usize) -> f64) {
        let first = if std::mem::take(&mut self.is_stale) {
            self.pending.clear();
            self.heights.clear();
            self.heights.extend((0..count).map(height_of));
            self.starts.clear();
            0
        } else {
            let Some(first) = self.pending.iter().map(|(index, _)| *index).min() else {
                return;
            };
            for (index, _) in self.pending.drain(..) {
                self.heights[index] = height_of(index);
            }
            self.starts.truncate(first + 1);
            first
        };
        let mut end = self.starts.pop().unwrap_or(begin);
        for height in &self.heights[first..] {
            self.starts.push(end);
            end += height;
        }
    }

    pub fn starts(&self) -> &[f64] {
        &self.starts
    }

    pub fn heights(&self) -> &[f64] {
        &self.heights
    }

    /// Where the last row ends. `None` when there is no row.
    pub fn end(&self) -> Option<f64> {
        let last = self.starts.last().zip(self.heights.last());
        last.map(|(start, height)| start + height)
    }

    /// Where a row starts once those before it that changed since the last time count too, when `counts_pending`.
    pub fn start_now(&self, index: usize, counts_pending: bool) -> f64 {
        let moved = self
            .pending
            .iter()
            .filter(|(row, _)| counts_pending && *row < index);
        self.starts[index] + moved.map(|(_, change)| change).sum::<f64>()
    }

    /// The row at `offset`. `None` when there is no row. Between rows of no height it decides as the original does.
    pub fn row_at(&self, offset: f64) -> Option<usize> {
        let (mut low, mut end) = (0, self.starts.len());
        while low < end {
            let middle = usize::midpoint(low, end - 1);
            let start = self.starts[middle];
            if start < offset {
                low = middle + 1;
            } else if start > offset {
                end = middle;
            } else {
                return Some(middle);
            }
        }
        (!self.starts.is_empty()).then(|| low.saturating_sub(1))
    }

    /// The last row that starts above `bottom`, from the row `first` on.
    pub fn last_above(&self, first: usize, bottom: f64) -> usize {
        let last_row = self.starts.len() - 1;
        let mut last = first;
        while last < last_row && self.starts[last] + self.heights[last] < bottom {
            last += 1;
        }
        last
    }
}
