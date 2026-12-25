//! Finding a text in one side of the comparison: what is looked for, what was found, and which match is the current one.
//! A port of `findState.js`, `findModel.js`, `findDecorations.js` and `findController.js`, without replacing.

use std::collections::BTreeSet;
use std::rc::Rc;

use super::cursor::Selection;
use super::occurrences::{Matching, places_beside, same_texts, word_at};
use super::overlays::{Decoration, Look, RulerColor};
use super::pane::Pane;
use super::scroll::float;
use super::search::{Pattern, Search, goes_over_lines};
use super::text::Text;
use super::wrap::as_float;
use crate::ranges::{Position, Range};
use crate::tokens::escape;

/// `MATCHES_LIMIT`
pub const LIMIT: usize = 19_999;
/// Past so many matches the ruler shows where they are only roughly.
const MOST_IN_RULER: usize = 1000;
/// `SEARCH_STRING_MAX_LENGTH`
const LONGEST: usize = 524_288;

/// How a text is looked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub matching: Matching,
    pub is_pattern: bool,
}

/// Makes a regular expression, or nothing from what is none. Every one takes whole characters, and one that goes over
/// lines has `^` and `$` at each line.
pub type Compile = fn(source: &str, matches_case: bool, goes_over_lines: bool) -> Option<Rc<dyn Pattern>>;

/// What the text to look for is taken from when the widget opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// It stays what it was.
    Nothing,
    /// The selection within one line, or the word at the cursor.
    Line,
    /// The same for a selection of several lines.
    Lines,
}

/// Which way to go through the matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Next,
    Previous,
}

/// What changes in how something is looked for. What is `None` stays.
#[derive(Clone, Debug, Default)]
pub struct Change {
    pub text: Option<String>,
    pub flags: Option<Flags>,
    pub scope: Option<Option<Range>>,
}

/// The marks of what was found: `FindDecorations`.
struct Found {
    matches: Vec<Range>,
    /// Only here is looked.
    scope: Option<Range>,
    /// The match that was the current one last. Another search leaves this as it is, though it takes its look away.
    current: Option<usize>,
    is_current_marked: bool,
    /// The matches that were the current one since the search. They have the look of few matches.
    left: BTreeSet<usize>,
    /// Where a search goes on from.
    start: Position,
}

/// What is looked for in a text, and what was found: `FindReplaceState`.
pub struct Find {
    text: String,
    flags: Flags,
    scope: Option<Range>,
    is_open: bool,
    /// Whether the button for looking only in the selection is on. It can be so without a scope.
    pub is_in_selection: bool,
    /// Which match it is, from 1. 0 is for none of them.
    position: usize,
    count: usize,
    current: Option<Range>,
    found: Option<Found>,
    compile: Compile,
}

fn starts(range: Range) -> (Position, Position) {
    (range.start, range.end)
}

impl Found {
    fn index_after(&self, place: Position) -> Option<usize> {
        let after = self.matches.iter().position(|found| found.start >= place);
        after.or((!self.matches.is_empty()).then_some(0))
    }

    fn index_before(&self, place: Position) -> Option<usize> {
        let before = self.matches.iter().rposition(|found| found.end <= place);
        before.or(self.matches.len().checked_sub(1))
    }

    fn near(&self, place: Position, way: Way) -> Option<Range> {
        let index = match way {
            Way::Next => self.index_after(place),
            Way::Previous => self.index_before(place),
        };
        index.map(|index| self.matches[index])
    }

    /// Marks a match as the current one, or none. Says which one it is, from 1.
    fn set_current(&mut self, current: Option<Range>) -> usize {
        let index = current.and_then(|current| self.matches.iter().position(|found| *found == current));
        if let Some(old) = self.current {
            self.left.insert(old);
        }
        self.current = index;
        self.is_current_marked = index.is_some();
        index.map_or(0, |index| index + 1)
    }
}

/// The place one column further, or one line when the pattern looks at the ends of lines.
fn step(text: &Text, place: Position, by_lines: bool, way: Way) -> Position {
    let Position { line, column } = place;
    let last = text.last_column(line);
    match way {
        Way::Next if by_lines || column == last => {
            Position::new(if line == text.count() { 1 } else { line + 1 }, 1)
        }
        Way::Next => Position::new(line, column + 1),
        Way::Previous if by_lines || column == 1 => {
            let line = if line == 1 { text.count() } else { line - 1 };
            Position::new(line, text.last_column(line))
        }
        Way::Previous => Position::new(line, column - 1),
    }
}

/// The selection, without the last line when it only has the start of that.
fn without_last_start(text: &Text, selection: Range) -> Range {
    let Range { start, end } = selection;
    if end.column == 1 && end.line > start.line {
        Range::new(start, Position::new(end.line - 1, text.last_column(end.line - 1)))
    } else {
        selection
    }
}

impl Find {
    #[must_use]
    pub fn new(flags: Flags, compile: Compile) -> Self {
        Self {
            text: String::new(),
            flags,
            scope: None,
            is_open: false,
            is_in_selection: false,
            position: 0,
            count: 0,
            current: None,
            found: None,
            compile,
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn flags(&self) -> Flags {
        self.flags
    }

    #[must_use]
    pub fn scope(&self) -> Option<Range> {
        self.scope
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Which match is the current one, from 1, and how many there are.
    #[must_use]
    pub fn place(&self) -> (usize, usize) {
        (self.position, self.count)
    }

    /// The match that was gone to last.
    #[must_use]
    pub fn current(&self) -> Option<Range> {
        self.current
    }

    fn search(&self) -> Option<Search> {
        let Flags {
            matching: Matching { case, whole_words },
            is_pattern,
        } = self.flags;
        if !is_pattern {
            return Search::new(&self.text, case, whole_words);
        }
        if self.text.is_empty() {
            return None;
        }
        let pattern = (self.compile)(&self.text, case, goes_over_lines(&self.text))?;
        Some(Search::by_pattern(&self.text, pattern, whole_words))
    }

    /// Changes how something is looked for. Returns the match to go to, when `goes_there`.
    pub fn change(&mut self, pane: &Pane, change: Change, goes_there: bool) -> Option<Range> {
        let mut has_new = false;
        if let Some(text) = change.text.filter(|text| *text != self.text) {
            self.text = text;
            has_new = true;
        }
        if let Some(flags) = change.flags.filter(|flags| *flags != self.flags) {
            self.flags = flags;
            has_new = true;
        }
        // The original means to compare the old and the new one, and takes a new one only when it is the same or when
        // there was none. Kept.
        let scope = change.scope.filter(|scope| match (scope, self.scope) {
            (Some(new), Some(old)) => *new == old,
            _ => true,
        });
        if let Some(scope) = scope {
            self.scope = scope;
            self.is_in_selection = scope.is_some();
            has_new = true;
        }
        if self.found.is_none() || !has_new {
            return None;
        }
        self.look(pane, scope, goes_there)
    }

    fn set_place(&mut self, position: usize, count: usize) {
        self.position = position.min(count);
        self.count = count;
    }

    /// Looks again: `research`.
    fn look(&mut self, pane: &Pane, scope: Option<Option<Range>>, goes_there: bool) -> Option<Range> {
        let search = self.search();
        let found = self.found.as_mut()?;
        let text = pane.text();
        let scope = scope.unwrap_or(found.scope).map(|scope| {
            if scope.start.line == scope.end.line {
                return scope;
            }
            // Of several lines, all of each.
            let last = scope.end.line - usize::from(scope.end.column == 1);
            Range::new(
                Position::new(scope.start.line, 1),
                Position::new(last, text.last_column(last)),
            )
        });
        let within = scope.unwrap_or(Range::new(Position::new(1, 1), text.end()));
        found.matches = search.map_or_else(Vec::new, |search| search.within(text, within, LIMIT));
        found.scope = scope;
        found.is_current_marked = false;
        found.current = found.current.filter(|index| *index < found.matches.len());
        found.left.clear();
        let selection = pane.selection().range();
        let touches = |found: &Range| found.start <= selection.end && selection.start <= found.end;
        let position = found.matches.iter().position(touches).map_or_else(
            || {
                let is_before = |found: &Range| starts(*found) < starts(selection);
                found.matches.partition_point(is_before)
            },
            |index| index + 1,
        );
        let (count, start) = (found.matches.len(), found.start);
        self.set_place(position, count);
        if goes_there {
            self.go(pane, start, Way::Next)
        } else {
            None
        }
    }

    /// Finds the match after a place or before it, and makes it the current one.
    fn go(&mut self, pane: &Pane, from: Position, way: Way) -> Option<Range> {
        let text = pane.text();
        let by_lines = self.flags.is_pattern && self.text.contains(['^', '$']);
        let is_at = |found: &Range, place: Position| found.is_empty() && found.start == place;
        let found = self.found.as_ref()?;
        let target = if found.matches.len() < LIMIT {
            let target = found.near(from, way)?;
            if is_at(&target, from) {
                found.near(step(text, from, by_lines, way), way)?
            } else {
                target
            }
        } else {
            let search = self.search()?;
            let within = found.scope.unwrap_or(Range::new(Position::new(1, 1), text.end()));
            let look = |from: Position| {
                let from = match way {
                    Way::Next if within.end < from || from < within.start => within.start,
                    Way::Previous if within.end < from || from < within.start => within.end,
                    _ => from,
                };
                let look = |from: Position| match way {
                    Way::Next => search.next(text, from),
                    Way::Previous => search.previous(text, from),
                };
                let target = look(from)?;
                if is_at(&target, from) {
                    look(step(text, from, by_lines, way))
                } else {
                    Some(target)
                }
            };
            let target = look(from)?;
            if within.start <= target.start && target.end <= within.end {
                target
            } else {
                look(match way {
                    Way::Next => target.end,
                    Way::Previous => target.start,
                })?
            }
        };
        let found = self.found.as_mut()?;
        let position = found.set_current(Some(target));
        let count = found.matches.len();
        self.set_place(position, count);
        self.current = Some(target);
        Some(target)
    }

    /// Goes on from the selection. Nothing while the widget is closed.
    fn go_on(&mut self, pane: &Pane, way: Way) -> Option<Range> {
        let Range { start, end } = pane.selection().range();
        let from = match way {
            Way::Next => end,
            Way::Previous => start,
        };
        self.go(pane, from, way)
    }

    /// The text to look for that a selection stands for: `getSelectionSearchString`.
    fn seed(pane: &Pane, seed: Seed) -> Option<String> {
        let selection = pane.selection().range();
        let is_wanted = match seed {
            Seed::Nothing => false,
            Seed::Line => selection.start.line == selection.end.line,
            Seed::Lines => true,
        };
        if !is_wanted {
            return None;
        }
        let range = if selection.is_empty() {
            word_at(pane.text(), pane.coloring(), selection.start)?
        } else {
            selection
        };
        let text = pane.text().between(range, pane.text().line_end());
        let is_short = text.encode_utf16().count() < LONGEST;
        (is_short && !text.is_empty()).then_some(text)
    }

    fn escaped(&self, text: &str) -> String {
        if self.flags.is_pattern {
            escape(text)
        } else {
            text.to_owned()
        }
    }

    /// Opens the widget, or starts anew when it is open.
    pub fn open(&mut self, pane: &Pane, seed: Seed) {
        self.found = None;
        if let Some(text) = Self::seed(pane, seed) {
            // A selection of lines is taken as it is, even for a pattern.
            self.text = if seed == Seed::Lines {
                text
            } else {
                self.escaped(&text)
            };
        }
        self.is_in_selection &= self.is_open;
        self.is_open = true;
        self.found = Some(Found {
            matches: Vec::new(),
            scope: None,
            current: None,
            is_current_marked: false,
            left: BTreeSet::new(),
            start: pane.selection().cursor,
        });
        self.look(pane, Some(self.scope), false);
    }

    pub fn close(&mut self) {
        self.found = None;
        self.is_open = false;
        self.scope = None;
        self.is_in_selection = false;
    }

    /// Hears that another text is here. The flags are those that count for all viewers.
    pub fn take_text(&mut self, pane: &Pane, flags: Flags) {
        self.found = None;
        self.flags = flags;
        self.scope = None;
        self.is_in_selection = false;
        if self.is_open {
            self.open(pane, Seed::Nothing);
        }
    }

    /// Goes to the next or the previous match. When that is where the selection is already, the widget opens anew.
    pub fn go_by_key(&mut self, pane: &Pane, way: Way) -> Option<Range> {
        let found = self.go_on(pane, way);
        if found.is_some_and(|found| selection_of(found) != pane.selection()) {
            return found;
        }
        let seed = if self.text.is_empty() {
            Seed::Line
        } else {
            Seed::Nothing
        };
        self.open(pane, seed);
        self.go_on(pane, way)
    }

    /// Looks for the selection or the word at the cursor from now on, and goes to where it stands next.
    pub fn go_to_same(&mut self, pane: &Pane, way: Way) -> Option<Range> {
        if let Some(text) = Self::seed(pane, Seed::Line) {
            let text = Some(self.escaped(&text));
            let change = Change {
                text,
                ..Change::default()
            };
            self.change(pane, change, false);
        }
        if !self.is_open {
            self.open(pane, Seed::Nothing);
        }
        self.go_on(pane, way)
    }

    /// Hears that the reader moved the cursor. A search goes on from there. Returns whether a match looks different now.
    pub fn see_cursor(&mut self, cursor: Position) -> bool {
        let Some(found) = &mut self.found else {
            return false;
        };
        let had_current = found.current.is_some();
        found.start = cursor;
        found.set_current(None);
        had_current
    }

    /// Hears that the field got the focus. Where only the selection counts, it is read again.
    pub fn see_focus(&mut self, pane: &Pane) -> Option<Range> {
        if !self.is_in_selection {
            return None;
        }
        // It means to leave out the start of a last line, and does not. Kept.
        self.look_in(pane, Some(pane.selection().range()))
    }

    fn look_in(&mut self, pane: &Pane, scope: Option<Range>) -> Option<Range> {
        let change = Change {
            scope: Some(scope),
            ..Change::default()
        };
        self.change(pane, change, true)
    }

    /// Turns looking only in the selection on or off, by its key.
    pub fn toggle_scope(&mut self, pane: &Pane) -> Option<Range> {
        if self.scope.is_some() {
            return self.look_in(pane, None);
        }
        self.look_in_selection(pane)
    }

    fn look_in_selection(&mut self, pane: &Pane) -> Option<Range> {
        let selection = without_last_start(pane.text(), pane.selection().range());
        if selection.is_empty() {
            return None;
        }
        self.look_in(pane, Some(selection))
    }

    /// The same by its button, which can also be on without a scope.
    pub fn press_scope(&mut self, pane: &Pane) -> Option<Range> {
        self.is_in_selection = !self.is_in_selection;
        if self.is_in_selection {
            self.look_in_selection(pane)
        } else {
            self.look_in(pane, None)
        }
    }

    /// The other places the selected text stands. While the field has the focus, what is looked for counts instead, and
    /// the original then takes a pattern for a text. Kept.
    #[must_use]
    pub fn same_texts(&self, pane: &Pane, is_in_text: bool) -> Vec<Range> {
        let Flags { matching, is_pattern } = self.flags;
        let (text, selection) = (pane.text(), pane.selection());
        if !is_in_text && self.is_open && !self.text.is_empty() {
            return if is_pattern {
                places_beside(text, selection, &self.text, matching)
            } else {
                Vec::new()
            };
        }
        let in_case = |text: &str| {
            if matching.case {
                text.to_owned()
            } else {
                text.to_lowercase()
            }
        };
        let selected = text.between(selection.range(), "\n");
        if self.is_open && !is_pattern && in_case(&selected) == in_case(&self.text) {
            // The matches show it.
            return Vec::new();
        }
        same_texts(text, selection, matching)
    }

    /// How what was found is marked in the text.
    #[must_use]
    pub fn marks(&self, pane: &Pane) -> Vec<Decoration> {
        let Some(found) = &self.found else {
            return Vec::new();
        };
        let class = |name: &str| Some(Rc::from(name));
        let [usual, current, rough] = [
            Look {
                class: class("findMatch"),
                inline_class: class("findMatchInline"),
                ruler: Some(RulerColor::Found),
                shows_empty: true,
                order: 10,
                ..Look::default()
            },
            Look {
                class: class("currentFindMatch"),
                inline_class: class("currentFindMatchInline"),
                ruler: Some(RulerColor::Found),
                shows_empty: true,
                order: 13,
                ..Look::default()
            },
            Look {
                class: class("findMatch"),
                shows_empty: true,
                ..Look::default()
            },
        ]
        .map(Rc::new);
        let mark = |range: Range, look: &Rc<Look>| Decoration {
            range,
            look: Rc::clone(look),
        };
        let line = |name: &str| Look {
            class: class(name),
            is_whole_line: true,
            ..Look::default()
        };
        let has_many = found.matches.len() > MOST_IN_RULER;
        let is_current = |index: usize| found.is_current_marked && found.current == Some(index);
        let matches = found.matches.iter().enumerate().map(|(index, range)| {
            let look = if is_current(index) {
                &current
            } else if has_many && !found.left.contains(&index) {
                &rough
            } else {
                &usual
            };
            mark(*range, look)
        });
        let mut marks: Vec<Decoration> = matches.collect();
        if has_many {
            let look = Rc::new(Look {
                ruler: Some(RulerColor::Found),
                ..Look::default()
            });
            let ranges = rough_places(&found.matches, pane);
            marks.extend(ranges.into_iter().map(|range| mark(range, &look)));
        }
        if let Some(index) = found.current.filter(|_| found.is_current_marked) {
            let range = without_last_start(pane.text(), found.matches[index]);
            marks.push(mark(range, &Rc::new(line("rangeHighlight"))));
        }
        if let Some(scope) = found.scope {
            marks.push(mark(scope, &Rc::new(line("findScope"))));
        }
        marks
    }
}

/// Where in the ruler something is found, with what is close to each other as one.
fn rough_places(matches: &[Range], pane: &Pane) -> Vec<Range> {
    let pixels_per_line = float(pane.sizes().height) / as_float(pane.text().count());
    let gap = (3.0 / pixels_per_line).ceil().max(2.0);
    let mut lines: Vec<(usize, usize)> = Vec::new();
    for Range { start, end } in matches {
        match lines.last_mut() {
            Some((_, last)) if as_float(*last) + gap >= as_float(start.line) => *last = end.line.max(*last),
            _ => lines.push((start.line, end.line)),
        }
    }
    let first = |line: usize| Position::new(line, 1);
    let ranges = lines
        .into_iter()
        .map(|(start, end)| Range::new(first(start), first(end)));
    ranges.collect()
}

/// The next or the previous match, as a selection: from its start to its end.
#[must_use]
pub fn selection_of(found: Range) -> Selection {
    Selection {
        anchor: found.start,
        cursor: found.end,
    }
}
