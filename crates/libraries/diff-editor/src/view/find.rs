//! Finding a text in one side of the comparison: what is looked for, what was found, and which match is the current one.
//! A port of `findState.js`, `findModel.js`, `findDecorations.js` and `findController.js`, without replacing, and of the
//! keys in `multicursor.js` that put a cursor at the next match or at all of them.

pub mod find_history;
pub mod goto;
pub(super) mod matching;
pub mod quick;
pub mod search;

use std::collections::BTreeSet;
use std::rc::Rc;

use serde::Serialize;

use super::cursor::Selection;
use super::cursor::keys::Toggle;
use super::cursor::occurrences::{Matching, are_same_texts, places_beside, word_at};
use super::draw::overlays::{Decoration, Look, RulerColor};
use super::find::search::{Pattern, Search, goes_over_lines};
use super::pane::Pane;
use super::scroll::float;
use super::text::Text;
use super::text::wrap::as_float;
use crate::ranges::{Position, Range};
use crate::tokens::escape;

/// `MATCHES_LIMIT`
pub const LIMIT: usize = 19_999;
/// Past so many matches the ruler shows where they are only roughly.
const MOST_IN_RULER: usize = 1000;
/// `SEARCH_STRING_MAX_LENGTH`
const LONGEST: usize = 524_288;

/// What the widget says of what was found, and what a screen reader is told of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Counted {
    pub shown: String,
    pub title: String,
    pub told: String,
}

impl Counted {
    /// Of a match and how many there are, as `Find::place` has them: `_updateMatchesCount`.
    #[must_use]
    pub fn new(place: (usize, usize), searched: &str, current: Option<Range>, text: &Text) -> Self {
        let (position, count) = place;
        let has_all = count < LIMIT;
        let title = if has_all {
            String::new()
        } else {
            format!(
                "Only the first {LIMIT} results are highlighted, but all find operations work on the entire text."
            )
        };
        let position = if position == 0 {
            "?".to_owned()
        } else {
            position.to_string()
        };
        let shown = if count == 0 {
            "No results".to_owned()
        } else {
            format!("{position} of {count}{}", if has_all { "" } else { "+" })
        };
        let told = match current.filter(|_| count > 0) {
            None if count == 0 && searched.is_empty() => format!("{shown} found"),
            None => format!("{shown} found for '{searched}'"),
            Some(Range { start, .. }) => {
                let told = format!(
                    "{shown} found for '{searched}', at {}:{}",
                    start.line, start.column
                );
                if (1..=text.count()).contains(&start.line) {
                    format!(
                        "{}, {told}",
                        String::from_utf16_lossy(text.line(start.line))
                    )
                } else {
                    told
                }
            }
        };
        Self { shown, title, told }
    }
}

/// How a text is looked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub matching: Matching,
    pub is_pattern: bool,
}

/// Makes a regular expression, or nothing from what is none. Every one takes whole characters, and one that goes over
/// lines has `^` and `$` at each line.
pub type Compile =
    fn(source: &str, matches_case: bool, goes_over_lines: bool) -> Option<Rc<dyn Pattern>>;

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
    /// None in the list is for the whole text.
    pub scopes: Option<Vec<Range>>,
    /// Counts a match only as a whole word in the same case until the next change, whatever the flags are.
    pub is_for_word: bool,
}

/// A key that adds a match each time it is pressed: `MultiCursorSession`.
struct Session {
    text: String,
    matching: Matching,
    /// The word at the cursor, which the first press selects.
    word: Option<Range>,
    /// It began with nothing selected, so it has flags of its own.
    is_for_word: bool,
    /// What it selected itself. Another selection ends it.
    own: Vec<Selection>,
}

/// What a key that selects matches does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Several {
    /// All that is selected from now on, or none to leave it as it is.
    pub selections: Vec<Selection>,
    /// What to scroll to.
    pub shown: Option<Range>,
    /// Whether the ways to search are to be shown for a moment.
    pub shows_flags: bool,
}

/// The marks of what was found: `FindDecorations`.
struct Found {
    matches: Vec<Range>,
    /// Only here is looked, when there are any.
    scopes: Vec<Range>,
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
    is_for_word: bool,
    scopes: Vec<Range>,
    is_open: bool,
    /// Whether the button for looking only in the selection is on. It can be so without a scope.
    pub is_in_selection: bool,
    /// Which match it is, from 1. 0 is for none of them.
    position: usize,
    count: usize,
    current: Option<Range>,
    found: Option<Found>,
    session: Option<Session>,
    compile: Compile,
}

/// Every match in some ranges, or in the whole text without any: `findMatches`. `most` counts for each range.
fn matches_in(search: &Search, text: &Text, scopes: &[Range], most: usize) -> Vec<Range> {
    let mut scopes = scopes.to_vec();
    scopes.sort_by_key(|scope| scope.start);
    let mut apart: Vec<Range> = Vec::with_capacity(scopes.len().max(1));
    for scope in scopes {
        match apart.last_mut() {
            Some(last) if scope.start < last.end && last.start < scope.end => {
                last.end = last.end.max(scope.end);
            }
            _ => apart.push(scope),
        }
    }
    if apart.is_empty() {
        apart.push(Range::new(Position::new(1, 1), text.end()));
    }
    let found = apart
        .into_iter()
        .map(|scope| search.within(text, scope, most));
    found
        .reduce(|mut all, more| {
            all.extend(more);
            all
        })
        .unwrap_or_default()
}

fn touches(one: Range, other: Range) -> bool {
    one.start <= other.end && other.start <= one.end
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
        let index =
            current.and_then(|current| self.matches.iter().position(|found| *found == current));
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
        Range::new(
            start,
            Position::new(end.line - 1, text.last_column(end.line - 1)),
        )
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
            is_for_word: false,
            scopes: Vec::new(),
            is_open: false,
            is_in_selection: false,
            position: 0,
            count: 0,
            current: None,
            found: None,
            session: None,
            compile,
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How is looked for now.
    #[must_use]
    pub fn flags(&self) -> Flags {
        if self.is_for_word {
            Flags {
                matching: Matching {
                    case: true,
                    whole_words: true,
                },
                is_pattern: false,
            }
        } else {
            self.flags
        }
    }

    /// What the reader set, also while a key looks for a word in its own way.
    #[must_use]
    pub fn own_flags(&self) -> Flags {
        self.flags
    }

    /// What the reader set, with one of them turned from what counts now.
    #[must_use]
    pub fn toggled(&self, toggle: Toggle) -> Flags {
        let now = self.flags();
        let mut flags = self.flags;
        match toggle {
            Toggle::Case => flags.matching.case = !now.matching.case,
            Toggle::WholeWords => flags.matching.whole_words = !now.matching.whole_words,
            Toggle::Pattern => flags.is_pattern = !now.is_pattern,
            Toggle::Scope | Toggle::PreserveCase => {}
        }
        flags
    }

    #[must_use]
    pub fn scopes(&self) -> &[Range] {
        &self.scopes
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
        } = self.flags();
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
        has_new |= self.set_flags(change.flags.unwrap_or(self.flags), change.is_for_word);
        // The original means to compare the old and the new ones, and does not take new ones when each of them differs
        // from an old one. Kept.
        let scopes = change.scopes.filter(|scopes| {
            let differs = |new: &Range| self.scopes.iter().any(|old| old != new);
            scopes.is_empty() || !scopes.iter().all(differs)
        });
        if let Some(scopes) = &scopes {
            self.scopes.clone_from(scopes);
            self.is_in_selection = !scopes.is_empty();
            has_new = true;
        }
        if self.found.is_none() || !has_new {
            return None;
        }
        self.look(pane, scopes, goes_there)
    }

    /// Returns whether it is looked for in another way now. That ends a session.
    fn set_flags(&mut self, flags: Flags, is_for_word: bool) -> bool {
        let before = self.flags();
        self.flags = flags;
        self.is_for_word = is_for_word;
        let now = self.flags();
        if now.matching != before.matching {
            self.session = None;
        }
        now != before
    }

    fn set_place(&mut self, position: usize, count: usize) {
        self.position = position.min(count);
        self.count = count;
    }

    /// Looks again: `research`.
    fn look(&mut self, pane: &Pane, scopes: Option<Vec<Range>>, goes_there: bool) -> Option<Range> {
        let search = self.search();
        let found = self.found.as_mut()?;
        let text = pane.text();
        let mut scopes = scopes.unwrap_or_else(|| std::mem::take(&mut found.scopes));
        for scope in &mut scopes {
            if scope.start.line == scope.end.line {
                continue;
            }
            // Of several lines, all of each.
            let last = scope.end.line - usize::from(scope.end.column == 1);
            *scope = Range::new(
                Position::new(scope.start.line, 1),
                Position::new(last, text.last_column(last)),
            );
        }
        found.matches =
            search.map_or_else(Vec::new, |search| matches_in(&search, text, &scopes, LIMIT));
        found.scopes = scopes;
        found.is_current_marked = false;
        found.current = found.current.filter(|index| *index < found.matches.len());
        found.left.clear();
        let selection = pane.selection().range();
        let is_here = |found: &Range| touches(*found, selection);
        let position = found.matches.iter().position(is_here).map_or_else(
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
        let by_lines = self.flags().is_pattern && self.text.contains(['^', '$']);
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
            // Of several only the first counts. Kept.
            let first = found.scopes.first().copied();
            let within = first.unwrap_or(Range::new(Position::new(1, 1), text.end()));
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
                // Whatever has one match has one from every place.
                look(match way {
                    Way::Next => target.end,
                    Way::Previous => target.start,
                })
                .unwrap_or(target)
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
        if self.flags().is_pattern {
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
        self.set_flags(self.flags, false);
        self.is_in_selection &= self.is_open;
        self.is_open = true;
        self.found = Some(Found {
            matches: Vec::new(),
            scopes: Vec::new(),
            current: None,
            is_current_marked: false,
            left: BTreeSet::new(),
            start: pane.selection().cursor,
        });
        self.look(pane, Some(self.scopes.clone()), false);
    }

    pub fn close(&mut self) {
        self.found = None;
        self.set_flags(self.flags, false);
        self.is_open = false;
        self.scopes.clear();
        self.is_in_selection = false;
    }

    /// Hears that another text is here. The flags are those that count for all viewers.
    pub fn take_text(&mut self, pane: &Pane, flags: Flags) {
        self.found = None;
        self.set_flags(flags, false);
        self.scopes.clear();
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
        // It means to leave out the start of a last line and what is empty, and does not. Kept.
        let selections = pane.cursors().selections();
        self.look_in(
            pane,
            selections.map(|selection| selection.range()).collect(),
        )
    }

    fn look_in(&mut self, pane: &Pane, scopes: Vec<Range>) -> Option<Range> {
        let change = Change {
            scopes: Some(scopes),
            ..Change::default()
        };
        self.change(pane, change, true)
    }

    /// Turns looking only in the selection on or off, by its key.
    pub fn toggle_scope(&mut self, pane: &Pane) -> Option<Range> {
        if !self.scopes.is_empty() {
            return self.look_in(pane, Vec::new());
        }
        self.look_in_selection(pane)
    }

    fn look_in_selection(&mut self, pane: &Pane) -> Option<Range> {
        let selections = pane.cursors().selections();
        let scopes = selections.map(|selection| without_last_start(pane.text(), selection.range()));
        let scopes: Vec<Range> = scopes.filter(|scope| !scope.is_empty()).collect();
        if scopes.is_empty() {
            return None;
        }
        self.look_in(pane, scopes)
    }

    /// The same by its button, which can also be on without a scope.
    pub fn press_scope(&mut self, pane: &Pane) -> Option<Range> {
        self.is_in_selection = !self.is_in_selection;
        if self.is_in_selection {
            self.look_in_selection(pane)
        } else {
            self.look_in(pane, Vec::new())
        }
    }

    // Several cursors

    /// Whether what is looked for counts and not what is selected, as while the field has the focus.
    fn is_searched(&self, is_in_text: bool) -> bool {
        !is_in_text && self.is_open && !self.text.is_empty()
    }

    /// Starts to add matches for the selection, or for the word at the cursor. Nothing without either.
    fn start_session(&self, pane: &Pane, is_in_text: bool) -> Option<Session> {
        let (text, selection) = (pane.text(), pane.selection().range());
        let mut session = Session {
            text: self.text.clone(),
            matching: self.flags().matching,
            word: None,
            is_for_word: false,
            own: Vec::new(),
        };
        if self.is_searched(is_in_text) {
            return Some(session);
        }
        if !selection.is_empty() {
            session.text = text.between(selection, "\n");
            return Some(session);
        }
        let word = word_at(text, pane.coloring(), selection.start)?;
        session.text = text.between(word, "\n");
        session.word = Some(word);
        if !pane.cursors().has_several() {
            session.is_for_word = true;
            session.matching = Matching {
                case: true,
                whole_words: true,
            };
        }
        Some(session)
    }

    /// `_beginSessionIfNeeded`. Returns the session there is now.
    fn need_session(&mut self, pane: &Pane, is_in_text: bool) -> Option<&mut Session> {
        if self.session.is_none()
            && let Some(session) = self.start_session(pane, is_in_text)
        {
            let change = Change {
                text: Some(session.text.clone()),
                is_for_word: session.is_for_word,
                ..Change::default()
            };
            self.change(pane, change, false);
            self.session = Some(session);
        }
        self.session.as_mut()
    }

    /// Adds a cursor at the next place of what is selected: `addSelectionToNextFindMatch`. Once it is selected,
    /// [`Find::select_found`] has to hear of it.
    pub fn add_next(&mut self, pane: &Pane, is_in_text: bool) -> Several {
        let selections: Vec<Selection> = pane.cursors().selections().collect();
        let text = pane.text();
        if self.session.is_none()
            && selections.len() > 1
            && !are_same_texts(text, &selections, self.flags().matching.case)
        {
            // The first press selects the words at the cursors.
            let to_word = |selection: Selection| {
                let place = selection.range().start;
                let word =
                    word_at(text, pane.coloring(), place).filter(|_| selection.range().is_empty());
                word.map_or(selection, selection_of)
            };
            return Several {
                selections: selections.into_iter().map(to_word).collect(),
                ..Several::default()
            };
        }
        let Some(session) = self.need_session(pane, is_in_text) else {
            return Several::default();
        };
        let word = session.word.take();
        let next = word.or_else(|| {
            let from = selections.last()?.range().end;
            let Matching { case, whole_words } = session.matching;
            Search::new(&session.text, case, whole_words)?.next(text, from)
        });
        let added = next.map(|next| selections.into_iter().chain([selection_of(next)]).collect());
        Several {
            selections: added.unwrap_or_default(),
            shown: next,
            shows_flags: word.is_none(),
        }
    }

    /// Selects every place of what is selected, or every match of a pattern: `selectAll`.
    pub fn select_same(&mut self, pane: &Pane, is_in_text: bool) -> Several {
        let text = pane.text();
        let is_by_pattern = self.is_open && !self.text.is_empty() && self.flags().is_pattern;
        let search = if is_by_pattern {
            self.search()
        } else {
            let Some(session) = self.need_session(pane, is_in_text) else {
                return Several::default();
            };
            let Matching { case, whole_words } = session.matching;
            Search::new(&session.text, case, whole_words)
        };
        let found = search.map(|search| matches_in(&search, text, &self.scopes, usize::MAX));
        let mut found = found.unwrap_or_default();
        // The main cursor stays where it was.
        let selection = pane.selection().range();
        if let Some(own) = found.iter().position(|found| touches(*found, selection)) {
            found.swap(0, own);
        }
        Several {
            selections: found.into_iter().map(selection_of).collect(),
            shown: None,
            shows_flags: !is_by_pattern,
        }
    }

    /// Selects every match, also those that are not marked: `selectAllMatches`.
    #[must_use]
    pub fn all_matches(&self, pane: &Pane) -> Vec<Selection> {
        let Some(found) = self.found.as_ref().filter(|_| self.count > 0) else {
            return Vec::new();
        };
        let search = self.search();
        let matches =
            search.map(|search| matches_in(&search, pane.text(), &found.scopes, usize::MAX));
        let mut matches: Vec<Selection> = matches
            .unwrap_or_default()
            .into_iter()
            .map(selection_of)
            .collect();
        let own = pane.selection();
        let is_own = |found: &Selection| found.range() == own.range();
        if let Some(index) = matches.iter().position(is_own) {
            matches[index] = own;
            matches[..=index].rotate_right(1);
        }
        matches
    }

    #[must_use]
    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }

    /// Selects what a key of the session found, and notes that it comes from there.
    pub fn select_found(&mut self, pane: &mut Pane, selections: Vec<Selection>) {
        pane.select_several(selections);
        if let Some(session) = &mut self.session {
            session.own = pane.cursors().selections().collect();
        }
    }

    /// Hears that something else is selected, which ends the adding of matches unless that did it.
    pub fn see_selections(&mut self, pane: &Pane) {
        let selections = pane.cursors().selections();
        let is_other = |session: &Session| !selections.eq(session.own.iter().copied());
        if self.session.as_ref().is_some_and(is_other) {
            self.end_session(pane);
        }
    }

    /// Ends the adding of matches: `_endSession`.
    pub fn end_session(&mut self, pane: &Pane) {
        if self
            .session
            .take()
            .is_some_and(|session| session.is_for_word)
        {
            self.change(pane, Change::default(), false);
        }
    }

    /// The other places the selected text stands. While the field has the focus, what is looked for counts instead, and
    /// the original then takes a pattern for a text. Kept.
    #[must_use]
    pub fn same_texts(&self, pane: &Pane, is_in_text: bool) -> Vec<Range> {
        let Flags {
            matching,
            is_pattern,
        } = self.flags();
        let (text, own) = (pane.text(), pane.selection().range());
        if own.start.line != own.end.line {
            return Vec::new();
        }
        let selections: Vec<Selection> = pane.cursors().selections().collect();
        let (searched, by) = if let Some(session) = &self.session {
            if session.word.is_some() {
                return Vec::new();
            }
            (session.text.clone(), session.matching)
        } else if selections.len() > 1 && !are_same_texts(text, &selections, matching.case) {
            return Vec::new();
        } else if self.is_searched(is_in_text) {
            (self.text.clone(), matching)
        } else if own.is_empty() {
            return Vec::new();
        } else {
            (text.between(own, "\n"), matching)
        };
        let in_case = |text: &str| {
            if matching.case {
                text.to_owned()
            } else {
                text.to_lowercase()
            }
        };
        if self.is_open
            && !is_pattern
            && by == matching
            && in_case(&searched) == in_case(&self.text)
        {
            // The matches show it.
            return Vec::new();
        }
        places_beside(text, &selections, &searched, by)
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
        if !found.scopes.is_empty() {
            let look = Rc::new(line("findScope"));
            marks.extend(found.scopes.iter().map(|scope| mark(*scope, &look)));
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
            Some((_, last)) if as_float(*last) + gap >= as_float(start.line) => {
                *last = end.line.max(*last)
            }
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
