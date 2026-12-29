//! A link that is being drawn from a port.

use std::rc::Rc;

use super::geometry::{HandleBounds, HandleType, Point, Viewport, auto_pan};
use super::pointers::{Area, squared_distance};
use super::state::{Connection, PortName};

/// How far a pointer goes before a link is drawn.
const LINK_THRESHOLD_PX: f64 = 1.0;

/// The port under the pointer, or near it, as the page has it.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenPort {
    pub name: PortName,
    /// Whether a link may end there at all, before anybody is asked about these two cards.
    pub takes_links: bool,
}

impl SeenPort {
    /// `None` for what does not say its card.
    pub fn read(
        has_class: impl Fn(&str) -> bool,
        key: Option<String>,
        id: Option<String>,
    ) -> Option<Self> {
        let handle_type = if has_class("target") {
            HandleType::Target
        } else {
            HandleType::Source
        };
        let is_open = has_class("connectable") && has_class("connectableend");
        let name = PortName {
            key: key?.into(),
            id,
            handle_type,
        };
        Some(Self {
            name,
            takes_links: is_open && handle_type == HandleType::Target,
        })
    }
}

/// The port a link would end at, by the card's own measures.
#[derive(Debug, Clone)]
pub struct FoundPort {
    pub name: PortName,
    pub handle: HandleBounds,
    /// Where its card is.
    pub card: Point,
}

/// What a link would end at.
#[derive(Debug, Clone, Default)]
pub struct LinkEnd {
    /// Whether a port is near by the measures of the cards.
    pub is_near: bool,
    pub may_link: bool,
    /// `None` for a port that was not there when its card was measured.
    pub port: Option<FoundPort>,
}

#[derive(Debug)]
pub struct Linking {
    key: Rc<str>,
    handle: HandleBounds,
    /// Where the line starts on the canvas. It stays there when the card is gone.
    from_point: Point,
    area: Area,
    start: Point,
    is_drawn: bool,
    is_auto_panning: bool,
    pointer: Point,
    /// The card a release now links with.
    target: Option<Rc<str>>,
}

impl Linking {
    pub fn new(key: Rc<str>, handle: HandleBounds, card: Point, area: Area, client: Point) -> Self {
        Self {
            key,
            from_point: handle.center(card),
            handle,
            area,
            start: client,
            is_drawn: false,
            is_auto_panning: false,
            pointer: area.inside(client),
            target: None,
        }
    }

    pub const fn key(&self) -> &Rc<str> {
        &self.key
    }

    pub fn handle_id(&self) -> Option<&str> {
        self.handle.id.as_deref()
    }

    /// In the canvas, on the screen.
    pub const fn pointer(&self) -> Point {
        self.pointer
    }

    /// `false` before the pointer has gone some way. `card` is where the card is now.
    pub fn go(&mut self, client: Point, card: Option<Point>) -> bool {
        let is_far = squared_distance(self.start, client) > LINK_THRESHOLD_PX * LINK_THRESHOLD_PX;
        self.is_drawn |= is_far;
        if self.is_drawn {
            self.pointer = self.area.inside(client);
            if let Some(card) = card {
                self.from_point = self.handle.center(card);
            }
        }
        self.is_drawn
    }

    /// `true` once: from now on the canvas moves along while the pointer is near its edge.
    pub const fn starts_auto_pan(&mut self) -> bool {
        !std::mem::replace(&mut self.is_auto_panning, true)
    }

    pub fn auto_pan(&self) -> Point {
        auto_pan(self.pointer, self.area.size)
    }

    /// The link to `end`, for the canvas as it was before the pointer moved it along. `target` is the card there.
    pub fn end_at(
        &mut self,
        end: LinkEnd,
        target: Option<Rc<str>>,
        viewport: Viewport,
    ) -> Connection {
        self.target = target.filter(|_| end.may_link);
        let is_valid = (end.is_near || end.may_link).then_some(end.may_link);
        let snapped = end.port.as_ref().filter(|_| end.may_link);
        Connection {
            from: PortName {
                key: Rc::clone(&self.key),
                id: self.handle.id.clone(),
                handle_type: HandleType::Source,
            },
            from_point: self.from_point,
            from_side: self.handle.position,
            pointer: self.pointer,
            to_point: snapped.map_or(self.pointer, |port| {
                viewport.to_screen(port.handle.center(port.card))
            }),
            to_side: snapped.map_or(self.handle.position.opposite(), |port| port.handle.position),
            to: end.port.map(|port| port.name),
            is_valid,
        }
    }

    /// The two cards a release links now.
    pub fn into_link(self) -> Option<(Rc<str>, Rc<str>)> {
        Some((self.key, self.target?))
    }
}
