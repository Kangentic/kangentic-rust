//! The marks a search leaves on the lines.
//!
//! Follows `DecorationService.ts` and `SortedList.ts` of xterm.js.
//! Copyright (c) 2022 The xterm.js authors. MIT License.
//!
//! xterm keeps the marks in a list it takes to be sorted by line, and looks a mark up by its line to
//! take it out. A mark that is on its way out counts as line -1 wherever it stands, so the look-up can
//! walk past the next one. That one then stays on the screen until the terminal is reset. This is kept:
//! the list below goes out of order the same way.

use std::collections::BTreeMap;
use std::mem;

use crate::find::Mark;
use crate::model::Content;

/// The line of a mark that is gone.
const GONE: i64 = -1;

/// A mark with its line counted from the first line there ever was, so it moves up with its text.
#[derive(Debug)]
struct Placed {
    mark: Mark,
    line: i64,
    on_alternate: bool,
}

#[derive(Debug, Default)]
pub(super) struct Marks {
    /// By number, in the order they were made.
    placed: BTreeMap<u64, Placed>,
    next: u64,
    /// The numbers, sorted by line as far as xterm keeps them so.
    order: Vec<u64>,
    /// Numbers that still have to go into `order`.
    added: Vec<u64>,
    /// Places in `order` that still have to go out of it.
    removed: Vec<usize>,
    /// `Buffer::trimmed` of the normal and the alternate screen.
    trimmed: [i64; 2],
}

impl Marks {
    pub(super) fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }

    pub(super) fn clear(&mut self) {
        *self = Self {
            next: self.next,
            ..Self::default()
        };
    }

    fn line(&self, number: u64) -> i64 {
        match self.placed.get(&number) {
            Some(placed) if placed.mark.is_stale => GONE,
            Some(placed) => (placed.line - self.trimmed[usize::from(placed.on_alternate)]).max(0),
            None => GONE,
        }
    }

    pub(super) fn add(&mut self, content: &Content, mark: Mark) {
        self.take_out_removed();
        let on_alternate = content.is_alternate();
        let line = i64::from(mark.line) + self.trimmed[usize::from(on_alternate)];
        self.placed.insert(
            self.next,
            Placed {
                mark,
                line,
                on_alternate,
            },
        );
        self.added.push(self.next);
        self.next += 1;
    }

    fn put_in_added(&mut self) {
        let mut added = mem::take(&mut self.added);
        added.sort_by_key(|number| self.line(*number));
        let mut added = added.into_iter().peekable();
        let mut order = Vec::with_capacity(self.order.len() + added.len());
        for number in mem::take(&mut self.order) {
            while let Some(new) = added.next_if(|new| self.line(*new) <= self.line(number)) {
                order.push(new);
            }
            order.push(number);
        }
        order.extend(added);
        self.order = order;
    }

    fn take_out_removed(&mut self) {
        let mut removed = mem::take(&mut self.removed);
        removed.sort_unstable();
        let mut removed = removed.into_iter().peekable();
        let mut place = 0;
        self.order.retain(|_| {
            place += 1;
            removed.next_if_eq(&(place - 1)).is_none()
        });
    }

    /// Where the look-up of a line ends: at its first mark, or anywhere when the list is out of order.
    fn search(&self, line: i64) -> usize {
        let (mut first, mut end) = (0, self.order.len());
        while first < end {
            let mut middle = first.midpoint(end - 1);
            let found = self.line(self.order[middle]);
            if found > line {
                end = middle;
            } else if found < line {
                first = middle + 1;
            } else {
                while middle > 0 && self.line(self.order[middle - 1]) == line {
                    middle -= 1;
                }
                return middle;
            }
        }
        first
    }

    fn remove(&mut self, number: u64) {
        if !self.added.is_empty() {
            self.put_in_added();
        }
        let line = self.line(number);
        let start = self.search(line);
        let same_line = self.order[start.min(self.order.len())..]
            .iter()
            .take_while(|other| self.line(**other) == line);
        let place = same_line.into_iter().position(|other| *other == number);
        if let Some(place) = place {
            self.removed.push(start + place);
            self.placed.remove(&number);
        } else if let Some(placed) = self.placed.get_mut(&number) {
            placed.mark.is_stale = true;
        }
    }

    /// Takes a mark out whose line is not there any more.
    fn remove_with_line(&mut self, number: u64) {
        if let Some(placed) = self.placed.get_mut(&number) {
            placed.mark.is_stale = true;
            self.remove(number);
        }
    }

    fn numbers(&self, wanted: impl Fn(&Placed) -> bool) -> Vec<u64> {
        let placed = self.placed.iter();
        placed
            .filter(|(_, placed)| !placed.mark.is_stale && wanted(placed))
            .map(|(number, _)| *number)
            .collect()
    }

    /// Whether one of the lines dropped from the top since `before` had a mark.
    pub(super) fn were_on_dropped(&self, content: &Content, before: u64) -> bool {
        let dropped = before as i64..content.buffer().trimmed as i64;
        self.placed.values().any(|placed| {
            !placed.mark.is_stale
                && placed.on_alternate == content.is_alternate()
                && dropped.contains(&placed.line)
        })
    }

    /// Takes in how many lines were dropped from the top, with the marks on them.
    pub(super) fn follow(&mut self, content: &Content) {
        self.trimmed[0] = content.normal_buffer().trimmed as i64;
        if content.is_alternate() {
            self.trimmed[1] = content.buffer().trimmed as i64;
        }
        let trimmed = self.trimmed;
        let is_dropped = |placed: &Placed| placed.line < trimmed[usize::from(placed.on_alternate)];
        for number in self.numbers(is_dropped) {
            self.remove_with_line(number);
        }
        self.placed.retain(|_, placed| !is_dropped(placed));
        self.settle();
    }

    pub(super) fn drop_active(&mut self) {
        for number in self.numbers(|placed| placed.mark.is_active) {
            self.remove(number);
        }
    }

    pub(super) fn drop_found(&mut self) {
        for number in self.numbers(|placed| !placed.mark.is_active) {
            self.remove(number);
        }
    }

    /// The alternate screen closed. A mark that stays because of the list is on the normal screen now.
    pub(super) fn drop_alternate(&mut self, content: &Content) {
        self.follow(content);
        for number in self.numbers(|placed| placed.on_alternate) {
            self.remove_with_line(number);
        }
        self.settle();
        for placed in self
            .placed
            .values_mut()
            .filter(|placed| placed.on_alternate)
        {
            placed.on_alternate = false;
            placed.line += self.trimmed[0] - self.trimmed[1];
        }
        self.trimmed[1] = 0;
    }

    /// What xterm does with the next frame.
    pub(super) fn settle(&mut self) {
        self.put_in_added();
        self.take_out_removed();
    }

    pub(super) fn iter<'a>(&'a self, content: &'a Content) -> impl Iterator<Item = Mark> + 'a {
        self.placed.values().filter_map(|placed| {
            let buffer = if placed.on_alternate {
                content.buffer()
            } else {
                content.normal_buffer()
            };
            let line = i32::try_from(placed.line - buffer.trimmed as i64).ok()?;
            (line >= 0).then_some(Mark {
                line,
                ..placed.mark
            })
        })
    }
}
