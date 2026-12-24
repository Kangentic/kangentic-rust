//! A search, from the find bar to the marks it leaves.
//!
//! Follows `SearchAddon.ts` and `SearchResultTracker.ts` of xterm.js's search addon.
//! Copyright (c) 2017 The xterm.js authors. MIT License.

use super::{Effect, Timer, View};
use crate::find::{Mark, Match, ReadLines, Search};
use crate::model::Content;

/// Output is searched again this long after it stopped.
const FIND_AGAIN: u32 = 200;
const KEEP_LINES: u32 = 15_000;

/// A mark with its line counted from the first line there ever was, so it moves up with its text.
#[derive(Debug)]
struct Placed {
    mark: Mark,
    line: i64,
    on_alternate: bool,
}

#[derive(Debug)]
pub(super) struct Finder {
    pub(super) lines: ReadLines,
    /// What was searched for last. None makes the next search mark everything again.
    term: Option<String>,
    is_open: bool,
    most: usize,
    results: Vec<Match>,
    active: Option<Match>,
    marks: Vec<Placed>,
}

impl Default for Finder {
    fn default() -> Self {
        Self {
            lines: ReadLines::default(),
            term: None,
            is_open: false,
            most: 1000,
            results: Vec::new(),
            active: None,
            marks: Vec::new(),
        }
    }
}

impl Finder {
    pub(super) fn drop_marks(&mut self) {
        self.marks.clear();
    }

    pub(super) fn drop_alternate_marks(&mut self) {
        self.marks.retain(|placed| !placed.on_alternate);
    }

    fn drop_active(&mut self) {
        self.active = None;
        self.marks.retain(|placed| !placed.mark.is_active);
    }

    fn drop_results(&mut self) {
        self.active = None;
        self.results.clear();
        self.marks.clear();
    }

    /// Returns whether there was anything to mark.
    fn add(&mut self, content: &Content, found: Match, is_active: bool) -> bool {
        let count = self.marks.len();
        let trimmed = content.buffer().trimmed as i64;
        self.marks.extend(
            found
                .marks(content.columns() as i32, is_active)
                .map(|mark| Placed {
                    mark,
                    line: i64::from(mark.line) + trimmed,
                    on_alternate: content.is_alternate(),
                }),
        );
        self.marks.len() > count
    }

    pub(super) fn marks<'a>(&'a self, content: &'a Content) -> impl Iterator<Item = Mark> + 'a {
        self.marks.iter().filter_map(|placed| {
            let buffer = if placed.on_alternate {
                content.buffer()
            } else {
                content.normal_buffer()
            };
            let line = i32::try_from(placed.line - buffer.trimmed as i64).ok()?;
            (line >= 0).then_some(Mark { line, ..placed.mark })
        })
    }
}

impl View {
    /// How many matches a search marks and counts at most.
    pub const fn set_find_limit(&mut self, most: usize) {
        self.finder.most = most;
    }

    /// Goes to the next match, towards the top when `is_older`. Letters match in either case.
    pub fn find(&mut self, term: &str, is_older: bool) {
        self.find_and_select(term, is_older, true);
    }

    /// Ends the search. The match stays selected.
    pub fn close_find(&mut self) {
        self.finder.drop_results();
        self.finder.term = None;
        self.finder.is_open = false;
        self.finder.lines.forget();
        self.effects
            .extend([Effect::Stop(Timer::FindAgain), Effect::Stop(Timer::ForgetLines)]);
        self.redraw_marks();
    }

    fn find_and_select(&mut self, term: &str, is_older: bool, scrolls: bool) {
        let content = self.terminal.content();
        self.finder.is_open = true;
        let had_marks = !self.finder.marks.is_empty();
        if term.is_empty() {
            self.finder.drop_results();
            self.clear_selection();
        } else {
            if self.finder.term.as_deref() != Some(term) {
                self.finder.drop_results();
                let results = Search::new(content, &mut self.finder.lines, term).all(self.finder.most);
                for found in &results {
                    self.finder.add(content, *found, false);
                }
                self.finder.results = results;
            }
            let selected = self.selection();
            self.clear_selection();
            self.start(Timer::ForgetLines, KEEP_LINES);
            let is_same = self.finder.term.as_deref() == Some(term);
            let mut search = Search::new(self.terminal.content(), &mut self.finder.lines, term);
            let found = if is_older {
                search.older(selected, is_same)
            } else {
                search.newer(selected, is_same)
            };
            self.finder.drop_active();
            match found {
                Some(found) => self.show_match(found, scrolls),
                None => self.clear_selection(),
            }
        }
        let active = self.finder.active;
        let index = active.and_then(|active| self.finder.results.iter().position(|found| *found == active));
        self.effects.push(Effect::Found {
            index,
            count: self.finder.results.len(),
        });
        self.finder.term = Some(term.to_owned());
        if had_marks || !self.finder.marks.is_empty() {
            self.refresh_all();
        }
    }

    fn show_match(&mut self, found: Match, scrolls: bool) {
        self.select(found.at.x, found.at.y, found.length);
        // xterm counts from the mark, so a match with no cells of its own is not one of the count.
        let is_marked = self.finder.add(self.terminal.content(), found, true);
        self.finder.active = is_marked.then_some(found);
        let top = self.content().buffer().display_top;
        let rows = self.last_row() + 1;
        if scrolls && !(top..top + rows).contains(&found.at.y) {
            self.scroll_lines(found.at.y - top - rows / 2);
        }
    }

    /// The content changed, so what is marked can be out of date.
    pub(super) fn find_again_soon(&mut self) {
        if !self.finder.is_open {
            return;
        }
        if self.finder.term.as_ref().is_some_and(|term| !term.is_empty()) {
            self.start(Timer::FindAgain, FIND_AGAIN);
        } else {
            self.effects.push(Effect::Stop(Timer::FindAgain));
        }
    }

    pub(super) fn find_again(&mut self) {
        if let Some(term) = self.finder.term.take() {
            self.find_and_select(&term, true, false);
        }
    }
}
