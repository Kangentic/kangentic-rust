//! The unchanged lines that are hidden, and how many of them were shown again. A port of the part of
//! `diffEditorViewModel.js` behind `hideUnchangedRegions`, and of what `hideUnchangedRegionsFeature.js` decides.

use std::rc::Rc;

use crate::ranges::{Change, LineRange, Position, Range};
use crate::view::draw::overlays::{Decoration, Look};
use crate::view::pane::ROW_HEIGHT;
use crate::view::text::wrap::as_float;

/// `revealLineCount`
const SHOWN_AT_ONCE: usize = 20;
/// Further than this a press is a drag, in pixels.
const DRAG_FROM: f64 = 2.0;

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

/// Whether an end of a fold can go up, and whether it can go down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moves {
    pub up: bool,
    pub down: bool,
}

impl Moves {
    /// The classes that give the pointer its look.
    #[must_use]
    pub fn classes(self) -> &'static str {
        match (self.up, self.down) {
            (true, true) => " canMoveTop canMoveBottom",
            (true, false) => " canMoveTop",
            (false, true) => " canMoveBottom",
            (false, false) => "",
        }
    }
}

/// An end of a fold that is held with the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldEnd {
    /// Its place in the list.
    pub fold: usize,
    pub end: End,
    /// Where it was pressed, down the window.
    from: f64,
    /// How many lines were shown there when it was pressed.
    count: usize,
    has_moved: bool,
}

impl HeldEnd {
    /// How many lines are to be shown at the end now that the mouse is `down` the window.
    pub fn count_at(&mut self, down: f64) -> usize {
        let distance = down - self.from;
        self.has_moved |= distance.abs() > DRAG_FROM;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a window has far fewer rows"
        )]
        let rows = (distance / as_float(ROW_HEIGHT) + 0.5).floor() as isize;
        self.count.saturating_add_signed(match self.end {
            End::Top => rows,
            End::Bottom => -rows,
        })
    }

    /// Whether what is below the fold stays where it is when this is let go.
    #[must_use]
    pub fn keeps_below(&self) -> bool {
        self.end == End::Bottom && !self.has_moved
    }

    /// Lets go of the fold. One that was pressed and not moved shows some more lines.
    pub fn finish(&self, fold: &mut Fold) {
        fold.dragged = None;
        if !self.has_moved {
            fold.show_more(self.end, SHOWN_AT_ONCE);
        }
    }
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

    /// All of its lines, in the original and in the changed text.
    #[must_use]
    pub fn lines(&self) -> [LineRange; 2] {
        [self.original_lines(), self.modified_lines()]
    }

    /// Those that are hidden, in both texts.
    #[must_use]
    pub fn hidden(&self) -> [LineRange; 2] {
        [self.hidden_original(), self.hidden_modified()]
    }

    #[must_use]
    pub fn moves(&self, end: End) -> Moves {
        let has_hidden = self.hidden_count() > 0;
        match end {
            End::Top => Moves {
                up: self.top > 0,
                down: has_hidden,
            },
            End::Bottom => Moves {
                up: has_hidden,
                down: self.bottom > 0,
            },
        }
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

    /// Both texts have the same lines in a fold, so this shows the line of the changed text that stands beside it.
    fn show_original(&mut self, line: usize) {
        self.show_modified(line - self.original + self.modified, From::CloserEnd);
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
    let changed = changes
        .iter()
        .map(|change| (change.original, change.modified));
    let mut folds = Vec::new();
    for (original, modified) in between(changed, original_count, modified_count) {
        let count = original.len();
        let at_start = original.start == 1 && modified.start == 1;
        let at_end = original.start + count == original_count + 1
            && modified.start + count == modified_count + 1;
        let (above, below) = if at_start || at_end {
            (
                if at_start { 0 } else { context },
                if at_end { 0 } else { context },
            )
        } else {
            (context, context)
        };
        // At either end of the file the room for one side is enough, even when it is at both.
        let around = if at_start || at_end {
            context
        } else {
            2 * context
        };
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

    /// The folds to show in a changed text of so many lines. One that is all of the text does not count.
    #[must_use]
    pub fn shown(&self, count: usize) -> &[Fold] {
        match self.all() {
            [fold] if fold.modified == 1 && fold.count == count => &[],
            folds => folds,
        }
    }

    pub fn change(&mut self, index: usize, change: impl FnOnce(&mut Fold)) {
        if let Some(fold) = self.get_mut(index) {
            change(fold);
        }
    }

    /// The first line below a fold, in both texts.
    #[must_use]
    pub fn below(&self, index: usize) -> [usize; 2] {
        let fold = self.all().get(index);
        fold.map_or([1, 1], |fold| fold.lines().map(|lines| lines.end))
    }

    /// Takes hold of an end of a fold that was pressed at a height of the window.
    pub fn hold(&mut self, index: usize, end: End, from: f64) -> Option<HeldEnd> {
        let fold = self.get_mut(index)?;
        fold.dragged = Some(end);
        let count = match end {
            End::Top => fold.top,
            End::Bottom => fold.bottom,
        };
        Some(HeldEnd {
            fold: index,
            end,
            from,
            count,
            has_moved: false,
        })
    }

    /// Whether so many lines at the lower end of a fold are what it shows there already.
    #[must_use]
    pub fn shows_below(&self, index: usize, count: usize) -> bool {
        let fold = self.all().get(index);
        fold.is_none_or(|fold| count.min(fold.count - fold.top) == fold.bottom)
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
        self.is_same = changes.is_empty();
        self.folds = Some(folds);
        self.join_touching();
    }

    /// Makes one fold of two with no shown line between them. To be called after each change of a fold.
    pub fn join_touching(&mut self) {
        let Some(folds) = &mut self.folds else {
            return;
        };
        if folds.iter().any(|fold| fold.dragged.is_some()) {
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

/// Unchanged lines have a look of their own, and a sign to hide them again when they are all shown. `index` is 0 for the
/// original text and 1 for the changed one.
#[must_use]
pub fn marks_of(folds: &[Fold], index: usize) -> Vec<Decoration> {
    let lines = Rc::new(Look {
        class: Some("diff-unchanged-lines".into()),
        is_whole_line: true,
        ..Look::default()
    });
    let sign = Rc::new(Look {
        glyph_class: Some("fold-unchanged codicon codicon-fold".into()),
        ..Look::default()
    });
    let all = folds.iter().map(|fold| {
        let range = fold.lines()[index];
        Decoration {
            range: Range::new(
                Position::new(range.start, 1),
                Position::new(range.end - 1, usize::MAX),
            ),
            look: Rc::clone(&lines),
        }
    });
    let open = folds.iter().filter(|fold| fold.is_open()).map(|fold| {
        let start = Position::new(fold.lines()[index].start, 1);
        Decoration {
            range: Range::new(start, start),
            look: Rc::clone(&sign),
        }
    });
    all.chain(open).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two folds. The first shows three lines above and none below.
    fn folds() -> Folds {
        let mut first = Fold::new(5, 6, 30);
        first.top = 3;
        Folds {
            folds: Some(vec![first, Fold::new(50, 52, 10)]),
            is_same: false,
        }
    }

    fn held(end: End) -> Option<HeldEnd> {
        folds().hold(0, end, 100.0)
    }

    #[test]
    fn a_held_end_shows_a_line_more_for_each_row() {
        let counts = |end| {
            let mut held = held(end)?;
            // A row is 18 pixels high, and the next one counts from its middle on.
            let places = [100.0, 108.9, 109.0, 127.0, 91.0, 90.9, 63.0, 0.0];
            Some(places.map(|down| held.count_at(down)))
        };
        assert_eq!(counts(End::Top), Some([3, 3, 4, 5, 3, 2, 1, 0]));
        assert_eq!(counts(End::Bottom), Some([0, 0, 0, 0, 0, 1, 2, 6]));
    }

    #[test]
    fn a_held_end_that_moved_shows_no_more_lines_when_it_is_let_go() {
        let let_go = |end, places: &[f64]| {
            let mut all = folds();
            let mut held = all.hold(0, end, 100.0)?;
            let was_dragged = all.all()[0].dragged;
            for place in places {
                held.count_at(*place);
            }
            all.change(0, |fold| held.finish(fold));
            let fold = all.all()[0];
            assert_eq!((was_dragged, fold.dragged), (Some(end), None));
            Some((held.keeps_below(), fold.top, fold.bottom))
        };
        assert_eq!(let_go(End::Top, &[]), Some((false, 23, 0)));
        assert_eq!(let_go(End::Top, &[102.0, 98.0]), Some((false, 23, 0)));
        assert_eq!(let_go(End::Top, &[102.1, 100.0]), Some((false, 3, 0)));
        assert_eq!(let_go(End::Bottom, &[]), Some((true, 3, 20)));
        assert_eq!(let_go(End::Bottom, &[97.9, 100.0]), Some((false, 3, 0)));
    }

    #[test]
    fn a_line_of_the_original_text_is_shown_from_the_closer_end() {
        // Lines 8 to 34 of it are hidden.
        let ends = |line| {
            let mut all = folds();
            all.show_original(line);
            let fold = all.all()[0];
            assert!(!fold.hidden_original().contains(line));
            (fold.top, fold.bottom)
        };
        assert_eq!(ends(8), (4, 0));
        assert_eq!(ends(20), (16, 0));
        assert_eq!(ends(33), (3, 2));
        assert_eq!(ends(34), (3, 1));
        // Those that are shown already change nothing.
        assert_eq!([ends(7), ends(35)], [(3, 0); 2]);
    }

    #[test]
    fn a_fold_that_is_not_there_changes_nothing() {
        let mut all = folds();
        assert_eq!(all.hold(2, End::Top, 1.0), None);
        all.change(2, Fold::show_all);
        assert_eq!(all, folds());
        assert_eq!(all.below(2), [1, 1]);
        assert!(all.shows_below(2, 7));
        all.change(1, Fold::show_all);
        assert_eq!((all.all()[0].bottom, all.all()[1].bottom), (0, 10));
    }

    #[test]
    fn says_which_lines_are_below_a_fold_and_shown_at_its_end() {
        let mut all = folds();
        assert_eq!((all.below(0), all.below(1)), ([35, 36], [60, 62]));
        assert_eq!([0, 1].map(|count| all.shows_below(0, count)), [true, false]);
        all.change(0, |fold| fold.show_at(End::Bottom, 40));
        // There are only 27 left, so more than that is the same.
        let shows = [26, 27, 28].map(|count| all.shows_below(0, count));
        assert_eq!(shows, [false, true, true]);
    }

    #[test]
    fn one_fold_of_a_whole_text_is_not_shown() {
        let of = |original, modified, count| Folds {
            folds: Some(vec![Fold::new(original, modified, count)]),
            is_same: false,
        };
        assert_eq!(of(1, 1, 40).shown(40), &[]);
        assert_eq!(of(3, 1, 40).shown(40), &[]);
        assert_eq!(of(1, 1, 40).shown(41).len(), 1);
        assert_eq!(of(1, 2, 40).shown(40).len(), 1);
        assert_eq!(folds().shown(30).len(), 2);
        assert_eq!(Folds::default().shown(0), &[]);
    }

    #[test]
    fn an_end_moves_where_there_are_lines_to_show_or_hide() {
        let of = |top, bottom| {
            let mut fold = Fold::new(1, 1, 10);
            (fold.top, fold.bottom) = (top, bottom);
            [End::Top, End::Bottom].map(|end| fold.moves(end).classes())
        };
        assert_eq!(of(0, 0), [" canMoveBottom", " canMoveTop"]);
        assert_eq!(
            of(2, 3),
            [" canMoveTop canMoveBottom", " canMoveTop canMoveBottom"]
        );
        assert_eq!(of(10, 0), [" canMoveTop", ""]);
        assert_eq!(of(0, 10), ["", " canMoveBottom"]);
    }

    #[test]
    fn marks_all_lines_of_a_fold_and_signs_an_open_one() {
        let mut all = folds();
        all.change(1, Fold::show_all);
        let marks = |index| {
            let marks = marks_of(all.all(), index).into_iter();
            let words = marks.map(|Decoration { range, look }| {
                assert_eq!(look.is_whole_line, look.class.is_some());
                let class = look.class.as_ref().or(look.glyph_class.as_ref());
                let class = class.map_or("", |class| class);
                format!(
                    "{class} {}:{}-{}:{}",
                    range.start.line, range.start.column, range.end.line, range.end.column
                )
            });
            words.collect::<Vec<_>>()
        };
        let far = usize::MAX;
        assert_eq!(
            marks(0),
            [
                format!("diff-unchanged-lines 5:1-34:{far}"),
                format!("diff-unchanged-lines 50:1-59:{far}"),
                "fold-unchanged codicon codicon-fold 50:1-50:1".to_owned(),
            ]
        );
        assert_eq!(
            marks(1),
            [
                format!("diff-unchanged-lines 6:1-35:{far}"),
                format!("diff-unchanged-lines 52:1-61:{far}"),
                "fold-unchanged codicon codicon-fold 52:1-52:1".to_owned(),
            ]
        );
    }
}
