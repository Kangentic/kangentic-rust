//! The boxes around characters that look like others or cannot be seen. A port of `unicodeHighlighter.js`.
//!
//! Left out: the list to choose from behind "Adjust settings", which changes settings that the app forgets again.

use std::rc::Weak;

use js_sys::{Array, Intl, Object, Reflect};

use crate::page::Error;
use crate::page::diff::{BOTH, Side, State, act, at};
use crate::page::dom::timer::Timer;
use crate::page::input::marks::marks;
use crate::ranges::Range;
use crate::view::draw::overlays::Look;
use crate::view::notices::told::{Message, Word};
use crate::view::notices::unusual::{Found, Unusual, is_in_comment, may_have_unusual};
use crate::view::pane::Owner;

/// Until they are looked for in a new text, in milliseconds.
const REST: i32 = 250;

#[derive(Default)]
pub(in crate::page) struct Boxing {
    waiting: Option<Timer>,
    /// Made when a text has a character that could be one.
    finder: Option<Unusual>,
    found: [Vec<Range>; 2],
    /// The text on the left was in the other one once. The original turns its boxes off for that, and never on again.
    leaves_original: bool,
    has_started: bool,
}

/// The language numbers are written in, which is the one of the system.
fn language() -> String {
    let format = Intl::NumberFormat::new(&Array::new(), &Object::new());
    let locale = Reflect::get(&format.resolved_options(), &"locale".into());
    locale
        .ok()
        .and_then(|locale| locale.as_string())
        .unwrap_or_default()
}

impl State {
    /// Finds them after a while.
    pub(in crate::page) fn find_unusual(&mut self) -> Result<(), Error> {
        self.boxing.found = Default::default();
        let itself = Weak::clone(&self.itself);
        let show = move || act(&itself, Self::show_unusual);
        self.boxing.waiting = Some(Timer::after(REST, show)?);
        Ok(())
    }

    fn show_unusual(&mut self) -> Result<(), Error> {
        for side in BOTH {
            let text = self.sides[at(side)].pane.text();
            let is_left_out = side == Side::Original && self.boxing.leaves_original;
            if is_left_out || !may_have_unusual(text) {
                self.boxing.found[at(side)].clear();
            } else {
                let finder = self
                    .boxing
                    .finder
                    .get_or_insert_with(|| Unusual::new(&language()));
                let (found, many) = match finder.find(text) {
                    Found::All(found) => (found, None),
                    Found::Many(many) => (Vec::new(), Some(many)),
                };
                self.boxing.found[at(side)] = found;
                self.bannering[at(side)].banner.see(many);
                self.show_banner(side)?;
            }
            self.mark_unusual(side);
        }
        Ok(())
    }

    /// Frames those that are not in a comment, as far as the colors say by now.
    pub(in crate::page) fn mark_unusual(&mut self, side: Side) {
        let found = &self.boxing.found[at(side)];
        let pane = &mut self.sides[at(side)].pane;
        let shown = found.iter().copied();
        let shown = shown.filter(|range| !is_in_comment(pane.text(), pane.coloring(), *range));
        let look = Look {
            class: Some("unicode-highlight".into()),
            shows_empty: true,
            ..Look::default()
        };
        let shown = marks(shown.collect(), look);
        pane.mark(Owner::Unusual, shown);
        self.wants_frame = true;
    }

    /// Hears whether the texts are side by side. The app shows the viewer before it has a width, so one that may be
    /// inline when narrow starts that way.
    pub(in crate::page) fn see_sides_for_unusual(&mut self) -> Result<(), Error> {
        let is_first = !std::mem::replace(&mut self.boxing.has_started, true);
        let is_inline = !self.is_side_by_side || (is_first && self.options.is_inline_when_narrow);
        if is_inline && !self.boxing.leaves_original {
            self.boxing.leaves_original = true;
            self.boxing.found[at(Side::Original)].clear();
            self.mark_unusual(Side::Original);
            self.bannering[at(Side::Original)].banner.see(None);
            // The texts get their sizes next.
            self.draw_banner(Side::Original)?;
        }
        Ok(())
    }

    /// What is told of those at a place. Of two that would be told the same, one is.
    pub(in crate::page) fn unusual_messages(&self, side: Side, place: Range) -> Vec<Message> {
        let pane = self.pane(side);
        let (text, coloring) = (pane.text(), pane.coloring());
        let mut told: Vec<Message> = Vec::new();
        let finder = self.boxing.finder.as_ref();
        for range in &self.boxing.found[at(side)] {
            if range.start.line != place.start.line || is_in_comment(text, coloring, *range) {
                continue;
            }
            let message = finder.and_then(|finder| finder.message(text, coloring, *range));
            let Some(message) = message.filter(|message| message.is_about(place)) else {
                continue;
            };
            if !told.iter().any(|other| reason(other) == reason(&message)) {
                told.push(message);
            }
        }
        told
    }
}

/// All before the link to the settings.
fn reason(message: &Message) -> &[Word] {
    message.words.split_last().map_or(&[], |(_, before)| before)
}
