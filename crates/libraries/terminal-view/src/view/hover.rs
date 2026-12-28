//! The link under the mouse.
//!
//! Follows `Linkifier.ts` of xterm.js.
//! Copyright (c) 2019 The xterm.js authors. MIT License.

use std::cell::Cell;
use std::rc::Rc;

use super::{Effect, Hit, View};
use crate::links::{Ask, Found, Link, PROGRAM, written_on};
use crate::model::Dirty;
use crate::select::Point;

fn hit(found: Found) -> Hit {
    Hit {
        finder: found.finder.checked_sub(1),
        link: found.link,
    }
}

impl View {
    const fn columns(&self) -> i32 {
        self.content().columns() as i32
    }

    pub(super) fn hover_at(&mut self, x: f64, y: f64) {
        self.hover.mouse = Some((x, y));
        self.hover.is_inside = true;
        let at = self.link_cell_at(x, y);
        if self.hover.last_cell == Some(at) {
            return;
        }
        if self.hover.row != at.y || self.hover.was_resized {
            self.leave_link(None);
            self.ask_for_links(at);
            self.hover.was_resized = false;
        } else if !self.hover.is_on_current(at, self.columns()) {
            self.leave_link(None);
            self.look_in_answers(at);
        }
        self.hover.last_cell = Some(at);
    }

    fn ask_for_links(&mut self, at: Point) {
        self.hover.start_line(at.y);
        let is_answered = Rc::new(Cell::new(false));
        for finder in 0..self.finders {
            let ask = Ask {
                finder,
                at,
                is_answered: Rc::clone(&is_answered),
            };
            if finder == PROGRAM {
                let links = written_on(self.content(), at.y, self.is_web_address);
                self.answer(&ask, links);
            } else {
                self.effects.push(Effect::Ask(ask));
            }
        }
    }

    fn look_in_answers(&mut self, at: Point) {
        if !self.hover.has_answers() {
            self.hover.start_line(at.y);
        }
        let mut is_answered = false;
        for finder in 0..self.finders {
            if self.hover.is_known(finder) {
                is_answered = self.show_answer(finder, at, is_answered);
            }
        }
    }

    /// The page's answer to an [`Effect::Ask`]. None is for a line with no links.
    pub fn answer(&mut self, ask: &Ask, links: Option<Vec<Link>>) {
        if !self.hover.is_inside {
            return;
        }
        self.hover.add_answer(ask.finder, links);
        let is_answered = self.show_answer(ask.finder, ask.at, ask.is_answered.get());
        ask.is_answered.set(is_answered);
        self.hover.drop_overlaps(self.finders, self.columns());
    }

    /// Returns whether one of the answers so far had a link for the cell.
    fn show_answer(&mut self, finder: usize, at: Point, is_answered: bool) -> bool {
        let Some(found) = self
            .hover
            .pick(finder, at, is_answered, self.finders, self.columns())
        else {
            return is_answered;
        };
        // The mouse can have moved on while the page looked.
        if let Some((x, y)) = self.hover.mouse
            && found.covers(self.link_cell_at(x, y), self.columns())
        {
            self.hover.current = Some(found.clone());
            self.redraw_style();
            self.effects.push(Effect::Enter(hit(found)));
        }
        true
    }

    /// Leaves the current link. With `rows`, only when it lies on those lines.
    pub(super) fn leave_link(&mut self, rows: Option<(i32, i32)>) {
        if self.hover.mouse.is_none() {
            return;
        }
        let is_among = self.hover.current.as_ref().is_some_and(|found| {
            rows.is_none_or(|(first, last)| {
                first == 0 || last == 0 || (found.link.start.y >= first && found.link.end.y <= last)
            })
        });
        if is_among && let Some(found) = self.hover.current.take() {
            self.redraw_style();
            self.effects.push(Effect::Leave(hit(found)));
        }
    }

    /// The rows were drawn, so a link on them can be gone or be a different one.
    pub(super) fn look_at_link_again(&mut self, rows: Dirty) {
        let Some(found) = &self.hover.current else {
            return;
        };
        let top = self.content().buffer().display_top;
        // A frame from the first row on is most likely a scroll, so links above the view go too.
        let first = if rows.first == 0 {
            0
        } else {
            rows.first + 1 + top
        };
        let last = top + 1 + rows.last;
        if found.link.start.y < first || found.link.end.y > last {
            return;
        }
        self.leave_link(Some((first, last)));
        if let Some((x, y)) = self.hover.mouse {
            self.ask_for_links(self.link_cell_at(x, y));
        }
    }

    pub(super) fn open_link_at(&mut self, x: f64, y: f64) {
        let at = self.link_cell_at(x, y);
        if let Some(found) = &self.hover.current
            && self.hover.pressed.as_ref() == Some(&found.link)
            && found.covers(at, self.columns())
        {
            self.effects.push(Effect::Open(hit(found.clone())));
        }
    }
}
