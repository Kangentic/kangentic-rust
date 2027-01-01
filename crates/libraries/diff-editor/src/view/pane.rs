//! One side of the comparison: its text as rows, what is marked and selected in it, and where it is scrolled to.
//! It says what is to be drawn, and the page draws it.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use super::cursor::blocks::{around, between_brackets, between_quotes, bracket_to_go_to, touching};
use super::cursor::copied::{Copied, System, copy};
use super::cursor::cursors::{Cursors, Held, Stretch};
use super::cursor::{Cursor, Move, Page, Press, Selection, Shown};
use super::draw::coloring::Coloring;
use super::draw::layout::{Layout, VisibleRows, Zone};
use super::draw::line::{
    DecorationKind, DrawnLine, LineDecoration, LineInput, Places, SpaceSigns, draw_line,
};
use super::draw::overlays::{
    Decoration, Frame, Marks, Measure, Overlays, RulerColor, SelectionEdges, Widths, marks_in_view,
};
use super::draw::rows::Rows;
use super::draw::spaces::SpaceDrawing;
use super::reveal::RevealAcross;
use super::scroll::{
    Axis, Reveal, Room, fits_across, fits_down, reveal_across, reveal_down, round, whole,
};
use super::text::Text;
use super::text::characters::{has_right_to_left, is_basic_ascii};
use super::text::wrap::{Breaks, CharacterWidths, Injected, ShownLine, Side, as_float};
use crate::ranges::{LineRange, Position, Range};
use crate::tokens::Theme;

pub const ROW_HEIGHT: usize = 18;
/// `stopRenderingLineAfter`
pub const LONGEST_LINE: usize = 10_000;
/// How wide the bar at the right is, and how high the one at the bottom.
pub const DOWN_BAR: i64 = 14;
pub const ACROSS_BAR: i64 = 12;
/// The same for a line that stays at the top.
const LONGEST_STICKY_LINE: usize = 500;
const GLYPHS_WIDTH: i64 = 18;
const SIGNS_WIDTH: i64 = 10;
/// `lineNumbersMinChars`
const FEWEST_DIGITS: usize = 5;
/// `scrollBeyondLastColumn`
const COLUMNS_PAST_END: f64 = 4.0;
/// How many places of the cursors can be gone back to.
const MOST_PLACES: usize = 50;
/// With more cursors than this no brackets are framed.
const MOST_FRAMING: usize = 100;
/// How many levels of brackets have a class of their own.
const BRACKET_CLASSES: usize = 30;

/// How wide characters are in the font, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    pub half: f64,
    pub full: f64,
    pub space: f64,
    /// The widest digit.
    pub digit: f64,
    /// Whether every character is as wide as the next.
    pub is_monospace: bool,
    /// The signs for blanks in a deleted line.
    pub space_signs: SpaceSigns,
    /// The class for the line numbers of Linux.
    pub is_linux: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneOptions {
    pub wraps: bool,
    /// Room for a sign to the left of the line numbers.
    pub has_glyphs: bool,
}

/// Where the parts of the pane are, in pixels: `EditorLayoutInfo`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    pub width: i64,
    pub height: i64,
    pub glyphs: i64,
    pub numbers_width: i64,
    /// All that is left of the text.
    pub margin: i64,
    pub content: i64,
    pub wraps_at: Option<usize>,
}

/// Who set a mark. Each sets all of its own at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Changes,
    Folds,
    Brackets,
    Words,
    SameText,
    Found,
    Swatches,
    Links,
    Unusual,
    App,
    Hovered,
    /// The line that a typed number leads to.
    PreviewedLine,
    /// The line of a typed character position.
    PreviewedOffset,
}

/// Texts that are not in the file, by the line they are in.
pub type Injections = BTreeMap<usize, Vec<Injected>>;

/// What was selected, and how far the text was scrolled then: `cursorUndo.js`.
#[derive(Clone, Debug)]
struct Before {
    selections: Vec<Selection>,
    down: i64,
    across: i64,
}

/// A row as it is drawn.
#[derive(Clone, Debug)]
pub struct DrawnRow {
    pub shown: ShownLine,
    pub line: DrawnLine,
    pub is_ascii: bool,
    pub is_right_to_left: bool,
}

pub struct Pane {
    text: Text,
    coloring: Coloring,
    rows: Rows,
    layout: Layout,
    font: Font,
    options: PaneOptions,
    sizes: Sizes,
    across: Axis,
    down: Axis,
    /// The widest row drawn so far.
    widest: i64,
    /// Whether the next width that is read takes its place, wider or not.
    widest_is_old: bool,
    cursors: Cursors,
    /// Where the cursors were before, the newest last.
    before: VecDeque<Before>,
    /// The line the main cursor was in when it last moved. Lines that are hidden or shown under it do not change this,
    /// which the original only looks at when it hears of the cursor.
    current_line: usize,
    /// Whether the main cursor ever moved. The indent it is in does not stand out before.
    has_moved: bool,
    /// The first row that was drawn last, and how far below its top the view starts. None once it was scrolled.
    drawn_from: Option<(usize, i64)>,
    sticky_lines: usize,
    injections: BTreeMap<Owner, Injections>,
    /// The injected texts of all owners.
    injected: Injections,
    marks: BTreeMap<Owner, Vec<Decoration>>,
    /// The marks of all owners.
    sorted: Marks,
    edges: SelectionEdges,
    space_color: String,
    /// Counts up when a row may have to be drawn in another way.
    version: u64,
    /// Counts up when the lines at the top have to be drawn again: `_renderStickyScroll(0)`.
    sticky_version: u64,
}

impl Pane {
    #[must_use]
    pub fn new(text: Text, coloring: Coloring, font: Font, options: PaneOptions) -> Self {
        let mut pane = Self {
            layout: Layout::new(text.count(), ROW_HEIGHT),
            text,
            coloring,
            rows: Rows::new(Vec::new()),
            font,
            options,
            sizes: Sizes::default(),
            across: Axis::default(),
            down: Axis::default(),
            widest: 0,
            widest_is_old: false,
            cursors: Cursors::default(),
            before: VecDeque::new(),
            current_line: 1,
            has_moved: false,
            drawn_from: None,
            sticky_lines: 0,
            injections: BTreeMap::new(),
            injected: BTreeMap::new(),
            marks: BTreeMap::new(),
            sorted: Marks::default(),
            edges: SelectionEdges::default(),
            space_color: String::new(),
            version: 0,
            sticky_version: 0,
        };
        pane.measure();
        pane
    }

    /// Puts another text in its place. What is marked and selected goes, and it is scrolled to the start.
    pub fn replace(&mut self, text: &str, coloring: Coloring) {
        self.text = self.text.replaced_by(text);
        self.coloring = coloring;
        self.cursors = Cursors::default();
        self.before.clear();
        self.current_line = 1;
        self.has_moved = false;
        self.drawn_from = None;
        self.injections.clear();
        self.injected.clear();
        self.marks.clear();
        self.sorted = Marks::default();
        self.layout = Layout::new(self.text.count(), ROW_HEIGHT);
        self.rows = Rows::new(Vec::new());
        self.widest = 0;
        self.across = Axis::default();
        self.down = Axis::default();
        self.measure();
    }

    pub fn set_options(&mut self, options: PaneOptions) {
        if self.options != options {
            let kept = self.kept_place();
            self.options = options;
            self.widest = 0;
            self.measure();
            self.go_back_to(kept);
        }
    }

    /// Guesses the width of a tab from the text that is shown now.
    pub fn guess_tab_size(&mut self) {
        let text = self.text.guessed_again();
        if text.tab_size() != self.text.tab_size() {
            self.text = text;
            self.widest = 0;
            self.wrap();
            self.size_scroll();
        }
    }

    /// How many rows at the top can be covered by lines that stand still.
    pub fn set_sticky_lines(&mut self, sticky_lines: usize) {
        self.sticky_lines = sticky_lines;
    }

    pub fn set_space_color(&mut self, color: &str) {
        color.clone_into(&mut self.space_color);
    }

    pub fn set_size(&mut self, width: i64, height: i64) {
        if (self.sizes.width, self.sizes.height) != (width, height) {
            let kept = self.kept_place();
            (self.sizes.width, self.sizes.height) = (width, height);
            self.widest_is_old = true;
            self.sticky_version += 1;
            self.measure();
            self.go_back_to(kept);
        }
    }

    /// Notes the row the view was drawn from.
    pub fn note_drawn(&mut self, row: usize) {
        self.drawn_from = Some((row, self.down.position() - self.top_of_row(row)));
    }

    fn top_of_row(&self, row: usize) -> i64 {
        i64::try_from(self.layout.top(row)).unwrap_or(0)
    }

    /// The place of the text the view was drawn from, to have it there again when the rows are others. There is none
    /// at the start of the text, and after a scroll that was not drawn yet: `_captureStableViewport`.
    #[must_use]
    pub fn kept_place(&self) -> Option<(Position, i64)> {
        let (row, distance) = self.drawn_from.filter(|_| self.down.position() > 0)?;
        let row = row.min(self.rows.count());
        let place = Position::new(row, self.rows.first_column(row));
        Some((self.rows.to_text(&self.text, place), distance))
    }

    /// Has a place of the text where it was. The zones still stand after the rows they had before, as in the original
    /// at this moment.
    pub fn go_back_to(&mut self, kept: Option<(Position, i64)>) {
        if let Some((place, distance)) = kept {
            let row = self.rows.to_rows(&self.text, place, Side::Either).line;
            self.scroll_down(self.top_of_row(row) + distance);
        }
    }

    /// `EditorLayoutInfoComputer`, and the rows for it.
    fn measure(&mut self) {
        let digits = self.text.count().to_string().len().max(FEWEST_DIGITS);
        let glyphs = if self.options.has_glyphs {
            GLYPHS_WIDTH
        } else {
            0
        };
        let numbers_width = whole(round(as_float(digits) * self.font.digit));
        let margin = glyphs + numbers_width + SIGNS_WIDTH;
        let content = (self.sizes.width - margin).max(0);
        // Two pixels for the cursor at the end of a row, and one column for the sign that a line goes on.
        let columns =
            whole((super::scroll::float(content - DOWN_BAR - 2) / self.font.half).floor()).max(1);
        let columns = usize::try_from(columns - 1).unwrap_or(0).max(1);
        let wraps_at = (self.options.wraps && !self.text.is_huge()).then_some(columns);
        let is_new = wraps_at != self.sizes.wraps_at || self.rows.count() == 0;
        if (glyphs, numbers_width) != (self.sizes.glyphs, self.sizes.numbers_width) {
            self.sticky_version += 1;
        }
        self.widest_is_old |= (margin, content) != (self.sizes.margin, self.sizes.content);
        self.sizes = Sizes {
            glyphs,
            numbers_width,
            margin,
            content,
            wraps_at,
            ..self.sizes
        };
        if is_new {
            self.widest = 0;
            self.wrap();
        }
        self.size_scroll();
    }

    fn wrap(&mut self) {
        let widths = CharacterWidths {
            half: self.font.half,
            full: self.font.full,
        };
        let (text, injected, wraps_at) = (&self.text, &self.injected, self.sizes.wraps_at);
        let breaks = |line: usize| {
            let own = injected.get(&line).cloned().unwrap_or_default();
            if wraps_at.is_none() && own.is_empty() {
                return None;
            }
            Breaks::new(text.line(line), own, text.tab_size(), wraps_at, widths)
        };
        self.rows.wrap((1..=text.count()).map(breaks).collect());
        self.rows_changed();
        self.version += 1;
    }

    fn rows_changed(&mut self) {
        self.layout.set_row_count(self.rows.count());
        self.set_cursors(self.cursors.placed_again(self.page()));
    }

    fn set_cursors(&mut self, cursors: Cursors) {
        if self.cursors == cursors {
            return;
        }
        if !self.cursors.are_same_in_text(&cursors) {
            self.keep_place();
        }
        self.put_cursors(cursors);
    }

    fn put_cursors(&mut self, cursors: Cursors) {
        self.cursors = cursors;
        self.current_line = self.rows.row(self.cursor_in_rows().line).line;
        self.has_moved = true;
    }

    /// Notes what is selected now, to go back to it later.
    fn keep_place(&mut self) {
        let last = self.before.back();
        if last.is_some_and(|last| {
            self.cursors
                .selections()
                .eq(last.selections.iter().copied())
        }) {
            return;
        }
        let (across, down) = self.scroll_position();
        self.before.push_back(Before {
            selections: self.cursors.selections().collect(),
            down,
            across,
        });
        if self.before.len() > MOST_PLACES {
            self.before.pop_front();
        }
    }

    /// Goes back to what was selected before, and to where the text was scrolled to then: `cursorUndo`. Returns whether
    /// there was something to go back to.
    pub fn go_back(&mut self) -> bool {
        let Some(Before {
            selections,
            down,
            across,
        }) = self.before.pop_back()
        else {
            return false;
        };
        self.put_cursors(self.cursors.selected(self.page(), selections));
        self.scroll_down(down);
        self.scroll_across(across);
        true
    }

    fn page(&self) -> Page<'_> {
        Page {
            text: &self.text,
            rows: &self.rows,
        }
    }

    /// `_computeContentWidth` and `_computeContentHeight`
    fn size_scroll(&mut self) {
        let widest = if self.sizes.wraps_at.is_some() {
            self.widest
        } else {
            let past_end =
                whole(super::scroll::float(self.widest) + COLUMNS_PAST_END * self.font.half);
            let zones = i64::try_from(self.layout.min_width()).unwrap_or(0);
            (past_end + DOWN_BAR).max(zones)
        };
        let content = self.sizes.content;
        self.across.resize(content, widest.max(content));
        let mut height = i64::try_from(self.layout.height()).unwrap_or(i64::MAX);
        if widest > content {
            height += ACROSS_BAR;
        }
        let before = self.down.position();
        self.down
            .resize(self.sizes.height, height.max(self.sizes.height));
        self.has_scrolled_from(before);
    }

    /// Hears how wide a drawn row is. Returns whether there is more to scroll now.
    pub fn saw_width(&mut self, width: i64) -> bool {
        let is_new = std::mem::take(&mut self.widest_is_old) || width > self.widest;
        if is_new {
            self.widest = width;
            self.size_scroll();
        }
        is_new
    }

    /// The same for the widest of the rows in view. When they are all rows, it is the widest there is.
    pub fn saw_rows(&mut self, widest: i64, are_all: bool) {
        self.widest_is_old |= are_all;
        self.saw_width(widest);
    }

    /// Colors the next line, or finds the brackets after the last one. Returns whether there is more to do.
    /// Call [`Pane::touch`] once a line in view has its colors.
    pub fn color_next(&mut self) -> bool {
        self.coloring.go_on(&self.text)
    }

    /// Colors the text again from its start, in another theme. Gives back the colors it had.
    pub fn set_theme(&mut self, theme: Theme) -> Coloring {
        let new = self.coloring.in_theme(theme);
        self.touch();
        std::mem::replace(&mut self.coloring, new)
    }

    /// Has the rows in view and the lines at the top drawn again.
    pub fn touch(&mut self) {
        self.version += 1;
        self.sticky_version += 1;
    }

    /// Shows texts that are not in the file. Returns whether that changed anything. What was the widest row stays it until
    /// all rows are in view, as in the original, even when the text that made it so wide is gone.
    pub fn inject(&mut self, owner: Owner, injections: Injections) -> bool {
        let old = self.injections.insert(owner, injections);
        let is_new = old.unwrap_or_default() != self.injections[&owner];
        if is_new {
            self.injected.clear();
            for (line, texts) in self.injections.values().flatten() {
                self.injected
                    .entry(*line)
                    .or_default()
                    .extend_from_slice(texts);
            }
            for texts in self.injected.values_mut() {
                texts.sort_by_key(|text| text.offset);
            }
            self.wrap();
            self.size_scroll();
            self.drawn_from = None;
        }
        is_new
    }

    /// Hides lines. What was at the top of the view stays there if it can. Returns whether that changed anything.
    pub fn hide(&mut self, ranges: &[LineRange]) -> bool {
        let kept = self.kept_place();
        let is_new = self.rows.hide(ranges);
        if is_new {
            self.rows_changed();
            self.widest = 0;
            self.version += 1;
            self.size_scroll();
            let is_seen =
                |place: &(Position, i64)| !ranges.iter().any(|range| range.contains(place.0.line));
            self.go_back_to(kept.filter(is_seen));
        }
        is_new
    }

    pub fn set_zones(&mut self, zones: Vec<Zone>) {
        self.layout.set_zones(zones);
        self.size_scroll();
    }

    /// The row a zone after a line belongs below, and whether it is shown: `_computeWhitespaceProps`.
    #[must_use]
    pub fn zone_row(&self, line: usize, shows_when_hidden: bool) -> (usize, bool) {
        if line == 0 {
            return (0, true);
        }
        let line = line.min(self.text.count());
        let end = Position::new(line, self.text.last_column(line));
        let next = self.text.valid(Position::new(line + 1, 1));
        let row = self
            .rows
            .find(&self.text, end, Side::Either)
            .map_or(0, |place| place.line);
        (row, shows_when_hidden || self.rows.is_shown(next.line))
    }

    pub fn mark(&mut self, owner: Owner, marks: Vec<Decoration>) {
        if self.marks.get(&owner).is_some_and(|old| *old == marks) {
            return;
        }
        self.marks.insert(owner, marks);
        self.sorted = Marks::new(self.marks.values().flatten().cloned().collect());
        self.version += 1;
    }

    /// Whether a mark of an owner is at a place.
    #[must_use]
    pub fn is_marked(&self, owner: Owner, place: Position) -> bool {
        let mut marks = self.marks.get(&owner).into_iter().flatten();
        marks.any(|mark| mark.range.start <= place && place <= mark.range.end)
    }

    /// The first and the last row of each mark of a color, those that touch as one: `getOverviewRulerDecorations`.
    #[must_use]
    pub fn ruler_rows(&self, color: RulerColor) -> Vec<(usize, usize)> {
        let mut found: Vec<(usize, usize)> = Vec::new();
        for mark in self.sorted.on_ruler(color) {
            let row = |place| self.rows.to_rows(&self.text, place, Side::Either).line;
            let (first, last) = (row(mark.range.start), row(mark.range.end));
            match found.last_mut() {
                Some((_, end)) if first <= *end + 1 => *end = last.max(*end),
                _ => found.push((first, last)),
            }
        }
        found
    }

    pub fn select(&mut self, selection: Selection) {
        self.set_cursors(Cursors::one(Cursor::new(self.page(), selection)));
    }

    /// Selects several at once. The first is the main one, and those that touch become one.
    pub fn select_several(&mut self, selections: impl IntoIterator<Item = Selection>) {
        self.set_cursors(self.cursors.selected(self.page(), selections));
    }

    #[must_use]
    pub fn cursors(&self) -> &Cursors {
        &self.cursors
    }

    /// What the main cursor has selected.
    #[must_use]
    pub fn selection(&self) -> Selection {
        self.cursors.main().selection()
    }

    /// Moves the cursors by a key. With `selects` the selection goes along.
    pub fn move_cursor(&mut self, to: Move, selects: bool) {
        self.set_cursors(self.cursors.moved(self.page(), to, selects));
    }

    pub fn select_all(&mut self) {
        self.set_cursors(Cursors::one(Cursor::all(self.page())));
    }

    pub fn select_next_line(&mut self) {
        self.set_cursors(self.cursors.with_next_lines(self.page()));
    }

    pub fn let_go(&mut self) {
        self.set_cursors(self.cursors.let_go(self.page()));
    }

    /// Takes away all cursors but the main one.
    pub fn keep_main_cursor(&mut self) {
        self.set_cursors(self.cursors.only_main());
    }

    /// Puts a cursor at the end of each selected line.
    pub fn go_to_line_ends(&mut self) {
        self.set_cursors(self.cursors.at_line_ends(self.page()));
    }

    /// Makes the selected block of columns larger or smaller, and says how to show it.
    pub fn stretch(&mut self, how: Stretch) -> Shown {
        let (cursors, shown) = self.cursors.stretched(self.page(), how);
        self.set_cursors(cursors);
        shown
    }

    /// Takes a press of the mouse, and says how to show the cursor after it.
    pub fn press(&mut self, press: Press, held: Held) -> Shown {
        let block = |place: Position| {
            let brackets = self.coloring.brackets();
            brackets
                .and_then(|brackets| between_brackets(brackets, place))
                .or_else(|| {
                    let tokens = self.coloring.tokens(&self.text, place.line);
                    between_quotes(self.text.line(place.line), &tokens, place)
                })
        };
        let (cursors, shown) = self.cursors.pressed(self.page(), press, held, block);
        self.set_cursors(cursors);
        shown
    }

    pub fn go_to_bracket(&mut self) {
        let places = self.cursors.selections().map(|selection| {
            let from = selection.range().start;
            let brackets = self.coloring.brackets();
            Selection::at(brackets.map_or(from, |brackets| bracket_to_go_to(brackets, from)))
        });
        self.set_cursors(self.cursors.selected(self.page(), places));
    }

    /// The two brackets to frame for each cursor, and whether one of them is at the cursor.
    #[must_use]
    pub fn matching_brackets(&self) -> Vec<([Range; 2], bool)> {
        let Some(brackets) = self
            .coloring
            .brackets()
            .filter(|_| self.cursors.count() <= MOST_FRAMING)
        else {
            return Vec::new();
        };
        let selections = self.cursors.selections();
        let empty = selections.filter(|selection| selection.range().is_empty());
        let mut places: Vec<Position> = empty.map(|selection| selection.cursor).collect();
        places.sort_unstable();
        let framed = places.into_iter().filter_map(|place| {
            let touched = touching(brackets, place);
            let (open, close) = touched.or_else(|| around(brackets, place))?;
            Some(([open, close], touched.is_some()))
        });
        framed.collect()
    }

    /// What a copy takes. `font` is the font family, its size and the height of a row.
    #[must_use]
    pub fn copy(&self, font: (&str, usize, usize), system: System) -> Copied {
        let selections: Vec<Selection> = self.cursors.selections().collect();
        copy(&self.text, &self.coloring, &selections, font, system)
    }

    /// How many columns are left of a place in a row, or nothing when it is at the end of the row.
    #[must_use]
    pub fn columns_before(&self, place: Position) -> Option<i64> {
        let page = self.page();
        (place.column < page.last_column(place.line)).then(|| page.columns_left_of(place))
    }

    /// How many rows a page up or down goes.
    #[must_use]
    pub fn page_rows(&self) -> usize {
        let height = usize::try_from(self.sizes.height).unwrap_or(0);
        (height / ROW_HEIGHT).saturating_sub(2).max(1)
    }

    #[must_use]
    pub fn selection_in_rows(&self) -> Selection {
        self.cursors.main().selection_in_rows()
    }

    /// The main cursor as a place in a row.
    #[must_use]
    pub fn cursor_in_rows(&self) -> Position {
        self.selection_in_rows().cursor
    }

    #[must_use]
    pub fn text(&self) -> &Text {
        &self.text
    }

    #[must_use]
    pub fn coloring(&self) -> &Coloring {
        &self.coloring
    }

    #[must_use]
    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    #[must_use]
    pub fn sizes(&self) -> Sizes {
        self.sizes
    }

    #[must_use]
    pub fn font(&self) -> Font {
        self.font
    }

    #[must_use]
    pub fn across(&self) -> Axis {
        self.across
    }

    #[must_use]
    pub fn down(&self) -> Axis {
        self.down
    }

    /// Across and down.
    #[must_use]
    pub fn scroll_position(&self) -> (i64, i64) {
        (self.across.position(), self.down.position())
    }

    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    #[must_use]
    pub fn sticky_version(&self) -> u64 {
        self.sticky_version
    }

    pub fn scroll_across(&mut self, position: i64) -> bool {
        self.across.scroll_to(position)
    }

    pub fn scroll_down(&mut self, position: i64) -> bool {
        let before = self.down.position();
        self.down.scroll_to(position);
        self.has_scrolled_from(before)
    }

    fn has_scrolled_from(&mut self, before: i64) -> bool {
        let has_moved = self.down.position() != before;
        if has_moved {
            self.drawn_from = None;
        }
        has_moved
    }

    /// Scrolls down for a range of the text to be seen. What is right of the view follows once its row is drawn.
    pub fn reveal(&mut self, range: Range, how: Reveal, room: Room) -> bool {
        let range = self.rows.range_to_rows(&self.text, range, Side::Either);
        self.reveal_rows(range, how, room)
    }

    /// From where to where rows go, and how many are kept free above them.
    fn heights_of(&self, range: Range, room: Room) -> (i64, i64, Option<usize>) {
        let height = |rows: usize| i64::try_from(rows).unwrap_or(i64::MAX);
        let top = height(self.layout.top(range.start.line));
        let bottom = height(self.layout.top(range.end.line) + ROW_HEIGHT);
        let free = match room {
            Room::Usual => Some(self.sticky_lines),
            Room::Row => Some(1),
            Room::Nothing => None,
        };
        (top, bottom, free)
    }

    /// Scrolls down to all cursors, unless they are too far apart to be seen at once. Then this gives nothing, and else
    /// what each has selected: `revealAllCursors`.
    pub fn reveal_cursors(&mut self) -> Option<Vec<Range>> {
        let selections = self.cursors.iter().map(Cursor::selection_in_rows);
        let pieces: Vec<Range> = selections.map(|selection| selection.range()).collect();
        let first = pieces.iter().map(|range| range.start).min()?;
        let last = pieces.iter().map(|range| range.end).max()?;
        let all = Range::new(first, last);
        let (top, bottom, free) = self.heights_of(all, Room::Usual);
        let height = i64::try_from(ROW_HEIGHT).unwrap_or(0);
        if !fits_down(self.down, height, top, bottom, free) {
            return None;
        }
        self.reveal_rows(all, Reveal::Near, Room::Usual);
        Some(pieces)
    }

    /// Scrolls across to what was asked for, now that it is known where it is. Several pieces have to fit.
    pub fn reveal_edges(&mut self, reveal: &RevealAcross, (left, right): (f64, f64), room: i64) {
        if reveal.pieces.len() == 1 || fits_across(self.across, room, left, right) {
            self.reveal_across(left, right, room, reveal.by_mouse);
        }
    }

    /// The same for a range that is given in rows.
    pub fn reveal_rows(&mut self, range: Range, how: Reveal, room: Room) -> bool {
        let (top, bottom, free) = self.heights_of(range, room);
        let height = i64::try_from(ROW_HEIGHT).unwrap_or(0);
        let position = reveal_down(self.down, height, top, bottom, how, free);
        self.scroll_down(whole(position))
    }

    /// Scrolls across for a piece of a drawn row to be seen. `room` is kept free to the right of it.
    pub fn reveal_across(&mut self, left: f64, right: f64, room: i64, by_mouse: bool) -> bool {
        if self.sizes.wraps_at.is_none() {
            self.saw_width(whole(round(right)) + if by_mouse { 0 } else { room });
        }
        let position = reveal_across(self.across, DOWN_BAR, room, left, right, by_mouse);
        self.across.scroll_to(position)
    }

    #[must_use]
    pub fn visible(&self) -> VisibleRows {
        let top = usize::try_from(self.down.position()).unwrap_or(0);
        let height = usize::try_from(self.sizes.height).unwrap_or(0);
        self.layout.rows_between(top, top + height)
    }

    /// The lines that are seen whole, without the hidden ones: `getVisibleRanges`.
    #[must_use]
    pub fn visible_lines(&self) -> Vec<LineRange> {
        let VisibleRows {
            first_whole,
            last_whole,
            ..
        } = self.visible();
        let (rows, text) = (&self.rows, &self.text);
        let place = |row, column| rows.to_text(text, Position::new(row, column));
        let end = place(last_whole, rows.last_column(text, last_whole));
        let mut start = place(first_whole, rows.first_column(first_whole));
        let mut visible = Vec::new();
        for hidden in rows.hidden() {
            if hidden.end <= start.line || hidden.start > end.line {
                continue;
            }
            if start.line < hidden.start {
                visible.push(LineRange::new(start.line, hidden.start));
            }
            start = Position::new(hidden.end, 1);
        }
        if start < end || rows.hidden().is_empty() {
            visible.push(LineRange::new(start.line, end.line + 1));
        }
        visible
    }

    /// The marks that are seen between two rows.
    #[must_use]
    pub fn marks_between(&self, first: usize, last: usize) -> Vec<Decoration> {
        let line_of = |row: usize| self.rows.row(row).line;
        let near = self.sorted.near(line_of(first), line_of(last));
        marks_in_view(near, &self.text, &self.rows, first, last)
    }

    /// Draws a row. `marks` are those in view.
    #[must_use]
    pub fn draw_row(&self, row: usize, marks: &[Decoration]) -> DrawnRow {
        self.draw_row_up_to(row, marks, LONGEST_LINE, false)
    }

    /// The first row of a line as it stays at the top, and where its characters are.
    #[must_use]
    pub fn draw_sticky_line(&self, line: usize) -> (String, Places) {
        let row = self.rows.first_row(line);
        let marks = self.marks_between(row, row);
        let line = self
            .draw_row_up_to(row, &marks, LONGEST_STICKY_LINE, true)
            .line;
        (line.html, line.places)
    }

    fn draw_row_up_to(
        &self,
        row: usize,
        marks: &[Decoration],
        longest: usize,
        keeps_words: bool,
    ) -> DrawnRow {
        let place = self.rows.row(row);
        let tokens = self.coloring.tokens(&self.text, place.line);
        let shown = self.rows.shown_line(&self.text, place, &tokens);
        let mut decorations = shown.decorations.clone();
        let length = shown.text.len();
        let mut add = |range: Range, class: &Rc<str>| {
            let is_here = range.start.line <= row && row <= range.end.line;
            if !is_here || range.is_empty() {
                return;
            }
            let start = if range.start.line == row {
                range.start.column
            } else {
                shown.first_column
            };
            let end = if range.end.line == row {
                range.end.column - 1
            } else {
                length
            };
            decorations.push(LineDecoration {
                start: start - 1,
                end,
                kind: DecorationKind::Regular,
                class: Rc::clone(class),
            });
        };
        for (range, class) in self.bracket_marks(place.line) {
            let range = self.rows.range_to_rows(&self.text, range, Side::Right);
            add(range, &class);
        }
        for mark in marks {
            if let Some(class) = &mark.look.inline_class {
                add(mark.range, class);
            }
        }
        let line = draw_line(LineInput {
            text: &shown.text,
            tokens: &shown.tokens,
            decorations,
            indent: shown.first_column - 1,
            tab_size: self.text.tab_size(),
            start_visible_column: shown.start_visible_column,
            longest: Some(longest),
            shows_control_characters: true,
            space_signs: None,
            keeps_words,
        });
        DrawnRow {
            is_ascii: is_basic_ascii(&shown.text),
            is_right_to_left: has_right_to_left(&shown.text),
            shown,
            line,
        }
    }

    /// The classes of the brackets of a line, by how deep they are.
    fn bracket_marks(&self, line: usize) -> impl Iterator<Item = (Range, Rc<str>)> {
        let brackets = self
            .coloring
            .brackets()
            .map_or(&[][..], |brackets| brackets.colored(line));
        brackets.iter().map(move |(bracket, depth)| {
            let class = depth.map_or("unexpected-closing-bracket".into(), |depth| {
                format!("bracket-highlighting-{}", depth % BRACKET_CLASSES).into()
            });
            let at = |offset: usize| Position::new(line, offset + 1);
            (Range::new(at(bracket.start), at(bracket.end)), class)
        })
    }

    /// Draws what is behind and beside the rows in view.
    pub fn draw_overlays(
        &mut self,
        view: &VisibleRows,
        lines: &[&ShownLine],
        marks: &[Decoration],
        measure: &mut impl Measure,
    ) -> Overlays {
        let selections: Vec<Selection> =
            self.cursors.iter().map(Cursor::selection_in_rows).collect();
        let Sizes {
            glyphs,
            numbers_width,
            margin,
            content,
            wraps_at,
            ..
        } = self.sizes;
        let frame = Frame {
            text: &self.text,
            rows: &self.rows,
            off_side: self.coloring.language().off_side(),
            first: view.first,
            last: view.last,
            lines,
            selections: &selections,
            guided_row: self.has_moved.then(|| self.cursor_in_rows().line),
            current_line: self.current_line,
            decorations: marks,
            widths: Widths {
                half: self.font.half,
                space: self.font.space,
                scroll: self.across.content(),
                content,
                margin,
                numbers_left: glyphs,
                numbers_width,
                signs_left: glyphs + numbers_width,
                signs_width: SIGNS_WIDTH,
            },
            row_height: ROW_HEIGHT,
            wraps_at,
            shows_wrapping: true,
            spaces: Some(SpaceDrawing {
                row_height: ROW_HEIGHT,
                space_width: self.font.space,
                longest: Some(LONGEST_LINE),
                color: &self.space_color,
            }),
            is_linux: self.font.is_linux,
        };
        frame.draw(&mut self.edges, measure)
    }
}
