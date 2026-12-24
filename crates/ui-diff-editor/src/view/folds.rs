//! The unchanged lines that are hidden, and how many of them were shown again. A port of the part of
//! `diffEditorViewModel.js` behind `hideUnchangedRegions`.

use crate::ranges::{Change, LineRange};

/// Unchanged lines that can be hidden. `top` and `bottom` count the lines shown again at its two ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub original: usize,
    pub modified: usize,
    pub count: usize,
    pub top: usize,
    pub bottom: usize,
    /// The end that is being dragged.
    pub dragged: Option<End>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Top,
    Bottom,
}

/// From which end a hidden line is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    CloserEnd,
    Bottom,
}

/// `hideUnchangedRegions`: how many lines stay around a change, and the fewest worth hiding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldOptions {
    pub context: usize,
    pub fewest: usize,
}

impl Fold {
    fn new(original: usize, modified: usize, count: usize) -> Self {
        Self {
            original,
            modified,
            count,
            top: 0,
            bottom: 0,
            dragged: None,
        }
    }

    #[must_use]
    pub fn original_lines(&self) -> LineRange {
        LineRange::of_length(self.original, self.count)
    }

    #[must_use]
    pub fn modified_lines(&self) -> LineRange {
        LineRange::of_length(self.modified, self.count)
    }

    #[must_use]
    pub fn hidden_original(&self) -> LineRange {
        LineRange::of_length(self.original + self.top, self.hidden_count())
    }

    #[must_use]
    pub fn hidden_modified(&self) -> LineRange {
        LineRange::of_length(self.modified + self.top, self.hidden_count())
    }

    #[must_use]
    pub fn hidden_count(&self) -> usize {
        self.count - self.top - self.bottom
    }

    /// Whether the bar between the lines is gone: `shouldHideControls`.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.hidden_count() == 0 && self.dragged.is_none()
    }

    /// Sets how many lines are shown at one end, as far as there are any.
    pub fn show_at(&mut self, end: End, count: usize) {
        match end {
            End::Top => self.top = count.min(self.count - self.bottom),
            End::Bottom => self.bottom = count.min(self.count - self.top),
        }
    }

    /// Shows this many more lines at one end.
    pub fn show_more(&mut self, end: End, count: usize) {
        match end {
            End::Top => self.show_at(end, self.top + count),
            End::Bottom => self.show_at(end, self.bottom + count),
        }
    }

    pub fn show_all(&mut self) {
        self.bottom = self.count - self.top;
    }

    pub fn hide_all(&mut self) {
        (self.top, self.bottom) = (0, 0);
    }

    fn hide_modified(&mut self, hidden: LineRange) {
        self.top = hidden.start.saturating_sub(self.modified).min(self.count);
        self.bottom = (self.modified + self.count)
            .saturating_sub(hidden.end)
            .min(self.count - self.top);
    }

    fn show_modified(&mut self, line: usize, from: From) {
        let hidden = self.hidden_modified();
        let (above, below) = (line + 1 - hidden.start, hidden.end - line);
        if from == From::CloserEnd && above < below {
            self.top += above;
        } else {
            self.bottom += below;
        }
    }

    /// The original counts from the ends of the whole fold here, and shows as many lines as one end is further away
    /// than the other. So the line itself can stay hidden.
    fn show_original(&mut self, line: usize) {
        let above = line - self.original;
        let below = self.original + self.count - line;
        if above < below {
            self.show_more(End::Top, below - above);
        } else {
            self.show_more(End::Bottom, above - below);
        }
    }

    /// Cuts it up so that the lines of `shown` are shown: `setVisibleRanges`.
    fn with_shown(mut self, shown: &[LineRange]) -> Vec<Self> {
        let whole = self.modified_lines();
        let mut hidden = Vec::new();
        let mut start = whole.start;
        for range in shown {
            if range.start > start {
                hidden.push(LineRange::new(start, range.start));
            }
            start = range.end;
        }
        if start < whole.end {
            hidden.push(LineRange::new(start, whole.end));
        }
        let Some(last) = hidden.last().copied() else {
            self.show_all();
            return vec![self];
        };
        let (mut original, mut modified) = (self.original, self.modified);
        let pieces = hidden.into_iter().map(|range| {
            let end = if range == last { whole.end } else { range.end };
            let mut piece = Self::new(original, modified, end - modified);
            piece.hide_modified(range);
            original += piece.count;
            modified += piece.count;
            piece
        });
        pieces.collect()
    }
}

/// The lines between the changes, as they are numbered on both sides: `LineRangeMapping.inverse`.
fn between(
    ranges: impl Iterator<Item = (LineRange, LineRange)>,
    original_count: usize,
    modified_count: usize,
) -> Vec<(LineRange, LineRange)> {
    let ends = (
        LineRange::new(original_count + 1, original_count + 1),
        LineRange::new(modified_count + 1, modified_count + 1),
    );
    let mut done = (1, 1);
    let mut found = Vec::new();
    for (original, modified) in ranges.chain([ends]) {
        let unchanged = LineRange::new(done.1, modified.start);
        if !unchanged.is_empty() {
            found.push((LineRange::new(done.0, original.start), unchanged));
        }
        done = (original.end, modified.end);
    }
    found
}

/// `UnchangedRegion.fromDiffs`
fn unchanged(
    changes: &[Change],
    original_count: usize,
    modified_count: usize,
    FoldOptions { context, fewest }: FoldOptions,
) -> Vec<Fold> {
    let changed = changes.iter().map(|change| (change.original, change.modified));
    let mut folds = Vec::new();
    for (original, modified) in between(changed, original_count, modified_count) {
        let count = original.len();
        let at_start = original.start == 1 && modified.start == 1;
        let at_end =
            original.start + count == original_count + 1 && modified.start + count == modified_count + 1;
        let (above, below) = if at_start || at_end {
            (
                if at_start { 0 } else { context },
                if at_end { 0 } else { context },
            )
        } else {
            (context, context)
        };
        // At either end of the file the room for one side is enough, even when it is at both.
        let around = if at_start || at_end { context } else { 2 * context };
        if count >= around + fewest {
            folds.push(Fold::new(
                original.start + above,
                modified.start + above,
                count - above - below,
            ));
        }
    }
    folds
}

/// All folds of a comparison.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folds {
    folds: Option<Vec<Fold>>,
    /// A text was replaced since the last comparison, so where the folds were says nothing any more.
    is_stale: bool,
    /// The last comparison found no change. Then no line is shown because someone goes to it.
    is_same: bool,
}

impl Folds {
    /// Nothing before the first comparison.
    #[must_use]
    pub fn all(&self) -> &[Fold] {
        self.folds.as_deref().unwrap_or_default()
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut Fold> {
        self.folds.as_mut()?.get_mut(index)
    }

    /// Forgets where the folds are. After the next comparison every line is shown, which is what monaco does when one
    /// of its texts is replaced.
    pub fn text_replaced(&mut self) {
        self.is_stale = true;
    }

    /// The folds of a new comparison. Lines that were shown again before it stay shown.
    pub fn update(
        &mut self,
        changes: &[Change],
        original_count: usize,
        modified_count: usize,
        options: FoldOptions,
    ) {
        let fresh = unchanged(changes, original_count, modified_count, options);
        let folds = match self.folds.take() {
            None => fresh,
            Some(last) => {
                let last = if self.is_stale { Vec::new() } else { last };
                let (originals, modifieds) = (
                    LineRange::new(1, original_count + 1),
                    LineRange::new(1, modified_count + 1),
                );
                let hidden = last.iter().filter_map(|fold| {
                    let original = fold.hidden_original().intersect(&originals)?;
                    let modified = fold.hidden_modified().intersect(&modifieds)?;
                    (!original.is_empty() && !modified.is_empty()).then_some((original, modified))
                });
                let shown = between(hidden, original_count, modified_count);
                let with_shown = |fold: Fold| {
                    let inside: Vec<LineRange> = shown
                        .iter()
                        .filter(|(original, modified)| {
                            original.intersects(&fold.original_lines())
                                && modified.intersects(&fold.modified_lines())
                        })
                        .map(|(_, modified)| *modified)
                        .collect();
                    fold.with_shown(&inside)
                };
                fresh.into_iter().flat_map(with_shown).collect()
            }
        };
        self.is_stale = false;
        self.is_same = changes.is_empty();
        self.folds = Some(folds);
        self.join_touching();
    }

    /// Makes one fold of two with no shown line between them. To be called after each change of a fold.
    pub fn join_touching(&mut self) {
        let Some(folds) = &mut self.folds else {
            return;
        };
        if self.is_stale || folds.iter().any(|fold| fold.dragged.is_some()) {
            return;
        }
        let mut joined: Vec<Fold> = Vec::with_capacity(folds.len());
        for fold in folds.drain(..) {
            match joined.last_mut() {
                Some(last) if last.hidden_modified().end == fold.hidden_modified().start => {
                    last.count += fold.count;
                    last.bottom = fold.bottom;
                }
                _ => joined.push(fold),
            }
        }
        *folds = joined;
    }

    pub fn hide_all(&mut self) {
        self.folds.iter_mut().flatten().for_each(Fold::hide_all);
    }

    /// Shows a line of the changed text.
    pub fn show_modified(&mut self, line: usize, from: From) {
        if self.is_same {
            return;
        }
        let fold = self
            .folds
            .iter_mut()
            .flatten()
            .find(|fold| fold.hidden_modified().contains(line));
        if let Some(fold) = fold {
            fold.show_modified(line, from);
        }
    }

    /// Shows a line of the original text, from the closer end.
    pub fn show_original(&mut self, line: usize) {
        if self.is_same {
            return;
        }
        let fold = self
            .folds
            .iter_mut()
            .flatten()
            .find(|fold| fold.hidden_original().contains(line));
        if let Some(fold) = fold {
            fold.show_original(line);
        }
    }

    /// The hidden lines of the changed text, to be given back to [`Folds::restore`].
    #[must_use]
    pub fn saved(&self) -> Option<Vec<LineRange>> {
        let folds = self.folds.as_ref()?;
        Some(folds.iter().map(Fold::hidden_modified).collect())
    }

    pub fn restore(&mut self, saved: &[LineRange]) {
        for fold in self.folds.iter_mut().flatten() {
            let lines = fold.modified_lines();
            if let Some(range) = saved.iter().find(|range| lines.intersect(range).is_some()) {
                fold.hide_modified(*range);
            }
        }
    }
}
