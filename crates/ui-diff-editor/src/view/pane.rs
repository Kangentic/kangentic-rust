//! One side of the comparison: its text as rows, what is marked and selected in it, and where it is scrolled to.
//! It says what is to be drawn, and the page draws it.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::blocks::{around, between_brackets, between_quotes, bracket_to_go_to, touching};
use super::characters::{has_right_to_left, is_basic_ascii};
use super::coloring::Coloring;
use super::copied::{Copied, System, copy};
use super::cursor::{Cursor, Move, Page, Press, Selection, Shown};
use super::layout::{Layout, VisibleRows, Zone};
use super::line::{DecorationKind, DrawnLine, LineDecoration, LineInput, SpaceSigns, draw_line};
use super::overlays::{Decoration, Frame, Measure, Overlays, SelectionEdges, Widths, marks_in_view};
use super::rows::Rows;
use super::scroll::{Axis, Reveal, reveal_across, reveal_down, round, whole};
use super::spaces::SpaceDrawing;
use super::text::Text;
use super::wrap::{Breaks, CharacterWidths, Injected, ShownLine, Side, as_float};
use crate::ranges::{LineRange, Position, Range};
use crate::tokens::Theme;

pub const ROW_HEIGHT: usize = 18;
/// `stopRenderingLineAfter`
pub const LONGEST_LINE: usize = 10_000;
/// How wide the bar at the right is, and how high the one at the bottom.
pub const DOWN_BAR: i64 = 14;
pub const ACROSS_BAR: i64 = 12;
const GLYPHS_WIDTH: i64 = 18;
const SIGNS_WIDTH: i64 = 10;
/// `lineNumbersMinChars`
const FEWEST_DIGITS: usize = 5;
/// `scrollBeyondLastColumn`
const COLUMNS_PAST_END: f64 = 4.0;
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
    Found,
    Swatches,
    App,
}

/// Texts that are not in the file, by the line they are in.
pub type Injections = BTreeMap<usize, Vec<Injected>>;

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
    cursor: Cursor,
    sticky_lines: usize,
    injections: BTreeMap<Owner, Injections>,
    /// The injected texts of all owners.
    injected: Injections,
    marks: BTreeMap<Owner, Vec<Decoration>>,
    /// The marks of all owners, in the order of the text.
    sorted: Vec<Decoration>,
    edges: SelectionEdges,
    space_color: String,
    /// Counts up when a row may have to be drawn in another way.
    version: u64,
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
            cursor: Cursor::default(),
            sticky_lines: 0,
            injections: BTreeMap::new(),
            injected: BTreeMap::new(),
            marks: BTreeMap::new(),
            sorted: Vec::new(),
            edges: SelectionEdges::default(),
            space_color: String::new(),
            version: 0,
        };
        pane.measure();
        pane
    }

    /// Puts another text in its place. What is marked and selected goes, and the scroll position stays.
    pub fn replace(&mut self, text: &str, coloring: Coloring) {
        self.text = self.text.replaced_by(text);
        self.coloring = coloring;
        self.cursor = Cursor::default();
        self.injections.clear();
        self.injected.clear();
        self.marks.clear();
        self.sorted.clear();
        self.layout = Layout::new(self.text.count(), ROW_HEIGHT);
        self.rows = Rows::new(Vec::new());
        self.widest = 0;
        self.measure();
    }

    pub fn set_options(&mut self, options: PaneOptions) {
        if self.options != options {
            self.options = options;
            self.widest = 0;
            self.measure();
        }
    }

    /// Guesses the width of a tab from the text that is shown now.
    pub fn guess_tab_size(&mut self) {
        let text = self.text.guessed_again();
        if text.tab_size() != self.text.tab_size() {
            self.text = text;
            self.wrap();
            self.size_scroll();
        }
    }

    pub fn set_font(&mut self, font: Font) {
        self.font = font;
        self.widest = 0;
        self.measure();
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
            (self.sizes.width, self.sizes.height) = (width, height);
            self.measure();
        }
    }

    /// `EditorLayoutInfoComputer`, and the rows for it.
    fn measure(&mut self) {
        let digits = self.text.count().to_string().len().max(FEWEST_DIGITS);
        let glyphs = if self.options.has_glyphs { GLYPHS_WIDTH } else { 0 };
        let numbers_width = whole(round(as_float(digits) * self.font.digit));
        let margin = glyphs + numbers_width + SIGNS_WIDTH;
        let content = (self.sizes.width - margin).max(0);
        // Two pixels for the cursor at the end of a row, and one column for the sign that a line goes on.
        let columns = whole((super::scroll::float(content - DOWN_BAR - 2) / self.font.half).floor()).max(1);
        let columns = usize::try_from(columns - 1).unwrap_or(0).max(1);
        let wraps_at = (self.options.wraps && !self.text.is_huge()).then_some(columns);
        let is_new = wraps_at != self.sizes.wraps_at || self.rows.count() == 0;
        self.sizes = Sizes {
            glyphs,
            numbers_width,
            margin,
            content,
            wraps_at,
            ..self.sizes
        };
        if is_new {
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
        self.widest = 0;
        self.version += 1;
    }

    fn rows_changed(&mut self) {
        self.layout.set_row_count(self.rows.count());
        self.cursor = self.cursor.placed_again(self.page());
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
            let past_end = whole(super::scroll::float(self.widest) + COLUMNS_PAST_END * self.font.half);
            let zones = i64::try_from(self.layout.min_width()).unwrap_or(0);
            (past_end + DOWN_BAR).max(zones)
        };
        let content = self.sizes.content;
        self.across.resize(content, widest.max(content));
        let mut height = i64::try_from(self.layout.height()).unwrap_or(i64::MAX);
        if widest > content {
            height += ACROSS_BAR;
        }
        self.down.resize(self.sizes.height, height.max(self.sizes.height));
    }

    /// Hears how wide a drawn row is. Returns whether there is more to scroll now.
    pub fn saw_width(&mut self, width: i64) -> bool {
        let is_wider = width > self.widest;
        if is_wider {
            self.widest = width;
            self.size_scroll();
        }
        is_wider
    }

    /// Colors the next line, or finds the brackets after the last one. Returns whether there is more to do.
    /// Call [`Pane::touch`] once a line in view has its colors.
    pub fn color_next(&mut self) -> bool {
        self.coloring.go_on(&self.text)
    }

    /// Colors the text again from its start, in another theme.
    pub fn set_theme(&mut self, theme: Theme) {
        self.coloring = self.coloring.in_theme(theme);
        self.version += 1;
    }

    /// Has the rows in view drawn again.
    pub fn touch(&mut self) {
        self.version += 1;
    }

    /// Shows texts that are not in the file. Returns whether that changed anything.
    pub fn inject(&mut self, owner: Owner, injections: Injections) -> bool {
        let old = self.injections.insert(owner, injections);
        let is_new = old.unwrap_or_default() != self.injections[&owner];
        if is_new {
            self.injected.clear();
            for (line, texts) in self.injections.values().flatten() {
                self.injected.entry(*line).or_default().extend_from_slice(texts);
            }
            for texts in self.injected.values_mut() {
                texts.sort_by_key(|text| text.offset);
            }
            self.wrap();
            self.size_scroll();
        }
        is_new
    }

    /// Hides lines. Returns whether that changed anything.
    pub fn hide(&mut self, ranges: &[LineRange]) -> bool {
        let is_new = self.rows.hide(ranges);
        if is_new {
            self.rows_changed();
            self.widest = 0;
            self.version += 1;
            self.size_scroll();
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
        self.sorted = self.marks.values().flatten().cloned().collect();
        self.sorted.sort_by_key(|mark| (mark.range.start, mark.range.end));
        self.version += 1;
    }

    pub fn select(&mut self, selection: Selection) {
        self.cursor = Cursor::new(self.page(), selection);
    }

    #[must_use]
    pub fn selection(&self) -> Selection {
        self.cursor.selection()
    }

    /// Moves the cursor by a key. With `selects` the selection goes along.
    pub fn move_cursor(&mut self, to: Move, selects: bool) {
        self.cursor = self.cursor.moved(self.page(), to, selects);
    }

    pub fn select_all(&mut self) {
        self.cursor = Cursor::all(self.page());
    }

    pub fn select_next_line(&mut self) {
        self.cursor = self.cursor.with_next_line(self.page());
    }

    pub fn let_go(&mut self) {
        self.cursor = self.cursor.let_go(self.page());
    }

    /// Takes a press of the mouse, and says how to show the cursor after it.
    pub fn press(&mut self, press: Press) -> Shown {
        let block = |place: Position| {
            let brackets = self.coloring.brackets();
            brackets
                .and_then(|brackets| between_brackets(brackets, place))
                .or_else(|| {
                    let tokens = self.coloring.tokens(&self.text, place.line);
                    between_quotes(self.text.line(place.line), &tokens, place)
                })
        };
        let (cursor, shown) = self.cursor.pressed(self.page(), press, block);
        self.cursor = cursor;
        shown
    }

    pub fn go_to_bracket(&mut self) {
        let from = self.selection().range().start;
        let place = self
            .coloring
            .brackets()
            .map_or(from, |brackets| bracket_to_go_to(brackets, from));
        self.select(Selection::at(place));
    }

    /// The two brackets to frame for the cursor, and whether one of them is at the cursor.
    #[must_use]
    pub fn matching_brackets(&self) -> Option<([Range; 2], bool)> {
        let selection = self.selection();
        let brackets = self
            .coloring
            .brackets()
            .filter(|_| selection.range().is_empty())?;
        let place = selection.cursor;
        let touched = touching(brackets, place);
        let (open, close) = touched.or_else(|| around(brackets, place))?;
        Some(([open, close], touched.is_some()))
    }

    /// What a copy takes. `font` is the font family, its size and the height of a row.
    #[must_use]
    pub fn copy(&self, font: (&str, usize, usize), system: System) -> Copied {
        copy(&self.text, &self.coloring, self.selection(), font, system)
    }

    /// How many rows a page up or down goes.
    #[must_use]
    pub fn page_rows(&self) -> usize {
        let height = usize::try_from(self.sizes.height).unwrap_or(0);
        (height / ROW_HEIGHT).saturating_sub(2).max(1)
    }

    #[must_use]
    pub fn selection_in_rows(&self) -> Selection {
        self.cursor.selection_in_rows()
    }

    /// The cursor as a place in a row.
    #[must_use]
    pub fn cursor_in_rows(&self) -> Position {
        self.cursor.selection_in_rows().cursor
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

    pub fn scroll_across(&mut self, position: i64) -> bool {
        self.across.scroll_to(position)
    }

    pub fn scroll_down(&mut self, position: i64) -> bool {
        self.down.scroll_to(position)
    }

    /// Scrolls down for a range of the text to be seen. What is right of the view follows once its row is drawn.
    pub fn reveal(&mut self, range: Range, how: Reveal, by_mouse: bool) -> bool {
        let range = self.rows.range_to_rows(&self.text, range, Side::Either);
        self.reveal_rows(range, how, by_mouse)
    }

    /// The same for a range that is given in rows.
    pub fn reveal_rows(&mut self, range: Range, how: Reveal, by_mouse: bool) -> bool {
        let height = |rows: usize| i64::try_from(rows).unwrap_or(i64::MAX);
        let top = height(self.layout.top(range.start.line));
        let bottom = height(self.layout.top(range.end.line) + ROW_HEIGHT);
        let free = (!by_mouse).then_some(self.sticky_lines);
        let position = reveal_down(self.down, height(ROW_HEIGHT), top, bottom, how, free);
        self.down.scroll_to(whole(position))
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

    /// The marks that are seen between two rows.
    #[must_use]
    pub fn marks_between(&self, first: usize, last: usize) -> Vec<Decoration> {
        marks_in_view(&self.sorted, &self.text, &self.rows, first, last)
    }

    /// Draws a row. `marks` are those in view.
    #[must_use]
    pub fn draw_row(&self, row: usize, marks: &[Decoration]) -> DrawnRow {
        let place = self.rows.row(row);
        let tokens = self.coloring.tokens(&self.text, place.line);
        let shown = self.rows.shown_line(&self.text, place, &tokens);
        let mut decorations = shown.decorations.clone();
        let length = shown.text.len();
        let mut add = |range: Range, kind: DecorationKind, class: &Rc<str>| {
            let is_here = range.start.line <= row && row <= range.end.line;
            if !is_here || (range.is_empty() && kind == DecorationKind::Regular) {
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
                kind,
                class: Rc::clone(class),
            });
        };
        for (range, class) in self.bracket_marks(place.line) {
            let range = self.rows.range_to_rows(&self.text, range, Side::Right);
            add(range, DecorationKind::Regular, &class);
        }
        for mark in marks {
            if let Some(class) = &mark.look.inline_class {
                add(mark.range, DecorationKind::Regular, class);
            }
            if let Some(class) = &mark.look.before_class
                && mark.range.start.line == row
            {
                add(
                    Range::new(mark.range.start, mark.range.start),
                    DecorationKind::Before,
                    class,
                );
            }
        }
        let line = draw_line(LineInput {
            text: &shown.text,
            tokens: &shown.tokens,
            decorations,
            indent: shown.first_column - 1,
            tab_size: self.text.tab_size(),
            start_visible_column: shown.start_visible_column,
            longest: Some(LONGEST_LINE),
            shows_control_characters: true,
            space_signs: None,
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
        let selection = self.cursor.selection_in_rows();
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
            selection: selection.range(),
            cursor: selection.cursor,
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
