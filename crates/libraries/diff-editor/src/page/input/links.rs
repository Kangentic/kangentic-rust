//! The links in a text: how they look, and how a click with the key held follows one. A port of `links.js` and
//! `clickLinkGesture.js`.

use std::rc::Weak;

use web_sys::{KeyboardEvent, MouseEvent};

use super::marks::marks;
use super::mouse::target_of;
use super::target::Target;
use crate::page::Error;
use crate::page::diff::{BOTH, Event, Side, State, act, at};
use crate::page::dom::timer::Timer;
use crate::ranges::{Position, Range};
use crate::view::cursor::Selection;
use crate::view::draw::overlays::Look;
use crate::view::notices::links::{Leads, Link, leads, links};
use crate::view::pane::Owner;
use crate::view::scroll::{Reveal, Room};
use crate::view::text::font::Platform;

/// What the original calls a text. A link to a name in it has this before the place.
const ADDRESS: &str = "inmemory://model/1";

/// What is known of the links of one text.
#[derive(Default)]
pub(in crate::page) struct Linking {
    pub links: Vec<Link>,
    /// The one that a click would follow.
    active: Option<usize>,
    /// The place in the text the pointer moved to last, and whether the key was held.
    moved: Option<(Option<Position>, bool)>,
    /// The line a button went down on with the key held.
    pressed: Option<usize>,
}

/// The key that makes a link one to click.
fn is_key(platform: Platform, event: &KeyboardEvent) -> bool {
    event.key()
        == if platform == Platform::Mac {
            "Meta"
        } else {
            "Control"
        }
}

impl State {
    /// Finds the links once what runs now is done.
    pub(in crate::page) fn find_links(&mut self) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        self.linking_soon = Some(Timer::after(0, move || act(&itself, Self::show_links))?);
        Ok(())
    }

    fn show_links(&mut self) -> Result<(), Error> {
        for side in BOTH {
            let pane = self.pane(side);
            let found = links(pane.text(), pane.coloring().language().name(), ADDRESS);
            let linking = &mut self.linking[at(side)];
            (linking.links, linking.active) = (found, None);
            self.mark_links(side);
        }
        Ok(())
    }

    fn mark_links(&mut self, side: Side) {
        let Linking { links, active, .. } = &self.linking[at(side)];
        let look = |class: &str| Look {
            inline_class: Some(class.into()),
            ..Look::default()
        };
        let is_active = |index: usize| *active == Some(index);
        let ranges = |wanted: bool| -> Vec<Range> {
            let all = links.iter().enumerate();
            let own = all.filter(|(index, _)| is_active(*index) == wanted);
            own.map(|(_, link)| link.range).collect()
        };
        let mut all = marks(ranges(false), look("detected-link"));
        all.extend(marks(ranges(true), look("detected-link-active")));
        self.side(side).pane.mark(Owner::Links, all);
        self.wants_frame = true;
    }

    fn activate_link(&mut self, side: Side, link: Option<usize>) {
        let linking = &mut self.linking[at(side)];
        if linking.active != link {
            linking.active = link;
            self.mark_links(side);
        }
    }

    /// The link a place is in or at the end of.
    fn link_at(&self, side: Side, place: Position) -> Option<usize> {
        let links = &self.linking[at(side)].links;
        let is_there = |link: &Link| link.range.start <= place && place <= link.range.end;
        links.iter().position(is_there)
    }

    fn holds_link_key(&self, event: &MouseEvent) -> bool {
        if self.platform == Platform::Mac {
            event.meta_key()
        } else {
            event.ctrl_key()
        }
    }

    /// The place in the text under the pointer, or nothing next to it.
    fn place_on_text(&self, side: Side, event: &MouseEvent) -> (Option<Position>, Option<usize>) {
        let view = &self.sides[at(side)];
        let target = view.target(&view.pointer(event), target_of(event).as_ref());
        let line = target.place().map(|place| view.place_in_text(place).line);
        (self.text_place(side, &target), line)
    }

    fn text_place(&self, side: Side, target: &Target) -> Option<Position> {
        let is_text = matches!(target, Target::Text { .. });
        let place = target.place().filter(|_| is_text)?;
        Some(self.sides[at(side)].place_in_text(place))
    }

    /// Hears that the pointer moved over a text. While a button is down the original tells of no move.
    pub(in crate::page) fn seek_link(&mut self, side: Side, event: &MouseEvent, target: &Target) {
        if self.is_selecting() {
            return;
        }
        let (place, has_key) = (self.text_place(side, target), self.holds_link_key(event));
        self.linking[at(side)].moved = Some((place, has_key));
        self.choose_link(side, place, has_key);
    }

    fn choose_link(&mut self, side: Side, place: Option<Position>, has_key: bool) {
        let place = place.filter(|_| has_key);
        let link = place.and_then(|place| self.link_at(side, place));
        self.activate_link(side, link);
    }

    /// The line of a press that can follow a link.
    pub(in crate::page) fn line_to_press(
        &self,
        side: Side,
        event: &MouseEvent,
        target: &Target,
    ) -> Option<usize> {
        let place = target.place().filter(|_| self.holds_link_key(event))?;
        Some(self.sides[at(side)].place_in_text(place).line)
    }

    pub(in crate::page) fn press_link(&mut self, side: Side, line: Option<usize>) {
        self.linking[at(side)].pressed = line;
    }

    /// Follows a link when the button comes up on the line it went down on, with the key held at both times.
    pub(in crate::page) fn release_link(
        &mut self,
        side: Side,
        event: &MouseEvent,
    ) -> Result<(), Error> {
        let pressed = self.linking[at(side)].pressed;
        if pressed.is_none() || !self.holds_link_key(event) {
            return Ok(());
        }
        let (place, line) = self.place_on_text(side, event);
        let Some(place) = place.filter(|_| line == pressed) else {
            return Ok(());
        };
        let link = self.link_at(side, place);
        let url = link.map(|link| self.linking[at(side)].links[link].url.clone());
        url.map_or(Ok(()), |url| self.follow_link(side, &url))
    }

    pub(in crate::page) fn follow_link(&mut self, side: Side, url: &str) -> Result<(), Error> {
        match leads(url, ADDRESS) {
            Leads::Outside => self.events.push(Event::Followed(url.to_owned())),
            Leads::To(place) => {
                let view = self.side(side);
                let place = view.pane.text().valid(place);
                view.pane.select(Selection::at(place));
                self.follow_cursors()?;
                let view = self.side(side);
                let row = view.pane.cursor_in_rows();
                view.reveal(Range::new(row, row), Reveal::Center, Room::Usual, true);
                self.wants_frame = true;
            }
            Leads::Nowhere => {}
        }
        Ok(())
    }

    /// Hears a key go down while a text has the focus.
    pub(in crate::page) fn link_key_down(&mut self, side: Side, event: &KeyboardEvent) {
        let has_key = if self.platform == Platform::Mac {
            event.meta_key()
        } else {
            event.ctrl_key()
        };
        let is_key = is_key(self.platform, event);
        match self.linking[at(side)].moved {
            Some((place, held)) if is_key || (event.key() == "Alt" && has_key) => {
                self.choose_link(side, place, is_key || held);
            }
            _ if has_key => self.activate_link(side, None),
            _ => {}
        }
    }

    pub(in crate::page) fn link_key_up(&mut self, side: Side, event: &KeyboardEvent) {
        if is_key(self.platform, event) {
            self.activate_link(side, None);
        }
    }

    /// Follows no link until the pointer moves again: `_resetHandler`.
    pub(in crate::page) fn forget_link(&mut self, side: Side) {
        let linking = &mut self.linking[at(side)];
        (linking.moved, linking.pressed) = (None, None);
        self.activate_link(side, None);
    }
}
