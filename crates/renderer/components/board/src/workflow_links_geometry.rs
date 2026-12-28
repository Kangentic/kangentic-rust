//! The lines between linked cards: where each starts, bends and ends.

use indexmap::IndexMap;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardBox {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub height: f64,
    /// The middle of its title row. Without it, a place near the card's top.
    #[serde(default)]
    pub port_y: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkRequest {
    pub key: String,
    pub from_id: String,
    pub from: CardBox,
    pub to_id: String,
    pub to: CardBox,
}

pub const PORT_RADIUS: f64 = 5.0;
pub const ARROWHEAD_PATH: &str = "M0 1 L9 5 L0 9 z";
/// The size of an arrowhead, in widths of its line.
pub const ARROWHEAD_STROKES: f64 = 5.0;
const ARROWHEAD_BOX: f64 = 10.0;
const ARROWHEAD_TIP: f64 = 9.0;

#[must_use]
pub fn arrowhead_length(stroke_width: f64) -> f64 {
    (ARROWHEAD_TIP / ARROWHEAD_BOX) * ARROWHEAD_STROKES * stroke_width
}

const SAME_COLUMN_TOLERANCE: f64 = 24.0;
const SAME_COLUMN_BOW: f64 = 56.0;
/// Where a card without a measured title row has its port, at most.
const PORT_FROM_TOP: f64 = 44.0;
const SHORTEST_HANDLE: f64 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

/// A ring at the side of a card where lines meet it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    pub key: String,
    pub card_id: String,
    pub x: f64,
    pub y: f64,
    pub outgoing: bool,
    pub incoming: bool,
}

fn port_of(card: &CardBox, side: Side) -> Point {
    Point {
        x: match side {
            Side::Left => card.left,
            Side::Right => card.right,
        },
        y: card
            .port_y
            .unwrap_or_else(|| card.top + (card.height / 2.0).min(PORT_FROM_TOP)),
    }
}

/// Where a line meets the ring of the port.
fn rim_of(card: &CardBox, side: Side) -> Point {
    let port = port_of(card, side);
    Point {
        x: port.x
            + match side {
                Side::Left => -PORT_RADIUS,
                Side::Right => PORT_RADIUS,
            },
        y: port.y,
    }
}

struct Sides {
    from: Side,
    to: Side,
    same_column: bool,
}

fn sides_of(from: &CardBox, to: &CardBox) -> Sides {
    let (from_side, to_side, same_column) = if (from.left - to.left).abs() < SAME_COLUMN_TOLERANCE {
        (Side::Right, Side::Right, true)
    } else if to.left > from.left {
        (Side::Right, Side::Left, false)
    } else {
        (Side::Left, Side::Right, false)
    };
    Sides {
        from: from_side,
        to: to_side,
        same_column,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkPath {
    pub key: String,
    pub path: String,
}

fn curve(start: Point, first_x: f64, second_x: f64, end: Point) -> String {
    let [start_x, start_y, first_x, second_x, end_x, end_y] =
        [start.x, start.y, first_x, second_x, end.x, end.y].map(Number::new);
    format!("M {start_x} {start_y} C {first_x} {start_y}, {second_x} {end_y}, {end_x} {end_y}")
}

/// Each line stops `end_inset` before its port, which is the room for the arrowhead.
#[must_use]
pub fn link_paths(links: &[LinkRequest], end_inset: f64) -> Vec<LinkPath> {
    let path = |link: &LinkRequest| {
        let sides = sides_of(&link.from, &link.to);
        let start = rim_of(&link.from, sides.from);
        let rim = rim_of(&link.to, sides.to);
        if sides.same_column {
            let end = Point {
                x: rim.x + end_inset,
                y: rim.y,
            };
            return curve(
                start,
                start.x + SAME_COLUMN_BOW,
                end.x + SAME_COLUMN_BOW,
                end,
            );
        }
        let direction = match sides.from {
            Side::Right => 1.0,
            Side::Left => -1.0,
        };
        let end = Point {
            x: rim.x - direction * end_inset,
            y: rim.y,
        };
        let handle = SHORTEST_HANDLE.max((end.x - start.x).abs() * 0.5) * direction;
        curve(start, start.x + handle, end.x - handle, end)
    };
    links
        .iter()
        .map(|link| LinkPath {
            key: link.key.clone(),
            path: path(link),
        })
        .collect()
}

/// One port for each side of a card that a line meets, however many do.
#[must_use]
pub fn link_ports(links: &[LinkRequest]) -> Vec<Port> {
    let mut ports: IndexMap<String, Port> = IndexMap::new();
    let mut port_at = |card_id: &str, card: &CardBox, side: Side, outgoing: bool| {
        let side_name = match side {
            Side::Left => "left",
            Side::Right => "right",
        };
        let key = format!("{card_id}:{side_name}");
        let port = ports.entry(key.clone()).or_insert_with(|| {
            let Point { x, y } = port_of(card, side);
            Port {
                key,
                card_id: card_id.to_owned(),
                x,
                y,
                outgoing: false,
                incoming: false,
            }
        });
        if outgoing {
            port.outgoing = true;
        } else {
            port.incoming = true;
        }
    };
    for link in links {
        let sides = sides_of(&link.from, &link.to);
        port_at(&link.from_id, &link.from, sides.from, true);
        port_at(&link.to_id, &link.to, sides.to, false);
    }
    ports.into_values().collect()
}
