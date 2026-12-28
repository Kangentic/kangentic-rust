//! What is under the pointer. A port of `mouseTarget.js`.

use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, MouseEvent, Node as PageNode, Range as PageRange};

use super::document;
use super::side::SideView;
use crate::ranges::{Position, Range};
use crate::view::layout::PlacedZone;
use crate::view::line::Place;
use crate::view::overlays::Measure;
use crate::view::pane::ROW_HEIGHT;
use crate::view::scroll::{float, round, whole};
use crate::view::wrap::{Side as BreakSide, as_float};

#[wasm_bindgen]
extern "C" {
    /// A document that finds the character at a place. `web-sys` leaves this one out, because no standard has it.
    type CaretDocument;

    #[wasm_bindgen(method, catch, js_name = caretRangeFromPoint)]
    fn caret_range_from_point(
        this: &CaretDocument,
        x: f64,
        y: f64,
    ) -> Result<Option<PageRange>, JsValue>;
}

/// Where the pointer is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pointer {
    /// In the window.
    pub across: f64,
    pub down: f64,
    /// From the corner of the text, in its own pixels.
    pub own_across: f64,
    pub own_down: f64,
    /// Where the text is in the window.
    pub top: f64,
    pub height: f64,
}

/// The rows a zone stands between.
#[derive(Clone, Copy, Debug)]
pub(super) struct AtZone {
    pub id: usize,
    pub before: Option<Position>,
    pub after: Option<Position>,
    /// The nearer of the two.
    pub place: Position,
}

/// A place is in rows.
#[derive(Clone, Copy, Debug)]
pub(super) enum Target {
    Unknown,
    Widget,
    /// The end of the row beside it.
    Scrollbar(Position),
    Zone(AtZone),
    Glyphs(Position),
    Numbers(Position),
    Signs(Position),
    /// Right of a row, or below the last.
    Empty(Position),
    Text {
        place: Position,
        is_injected: bool,
        /// The two ends of the character the pointer is on, or the place alone.
        range: Range,
    },
}

impl Target {
    pub(super) fn place(&self) -> Option<Position> {
        match self {
            Self::Unknown | Self::Widget => None,
            Self::Zone(zone) => Some(zone.place),
            Self::Scrollbar(place)
            | Self::Glyphs(place)
            | Self::Numbers(place)
            | Self::Signs(place)
            | Self::Empty(place)
            | Self::Text { place, .. } => Some(*place),
        }
    }
}

/// What the browser says is at a place.
enum Hit {
    Text {
        place: Position,
        is_injected: bool,
        element: Element,
    },
    Other(Option<Element>),
}

fn parent(node: Option<&PageNode>) -> Option<PageNode> {
    node?.parent_node()
}

fn is_row(node: Option<&PageNode>) -> bool {
    let element = node.and_then(|node| node.dyn_ref::<Element>());
    element.is_some_and(|element| element.class_name() == "view-line")
}

fn length_of(node: &PageNode) -> usize {
    node.text_content()
        .map_or(0, |text| text.encode_utf16().count())
}

impl SideView {
    pub(super) fn pointer(&self, event: &MouseEvent) -> Pointer {
        self.pointer_at(f64::from(event.client_x()), f64::from(event.client_y()))
    }

    pub(super) fn pointer_at(&self, across: f64, down: f64) -> Pointer {
        let element = &self.editor.element;
        let rect = element.get_bounding_client_rect();
        let scale = |shown: f64, own: i32| {
            if own == 0 {
                1.0
            } else {
                shown / f64::from(own)
            }
        };
        Pointer {
            across,
            down,
            own_across: (across - rect.left()) / scale(rect.width(), element.offset_width()),
            own_down: (down - rect.top()) / scale(rect.height(), element.offset_height()),
            top: rect.top(),
            height: rect.height(),
        }
    }

    /// How far down the whole text the pointer is.
    pub(super) fn height_at(&self, pointer: &Pointer) -> f64 {
        (float(self.pane.down().position()) + pointer.own_down).max(0.0)
    }

    /// The row at a height.
    pub(super) fn row_at(&self, height: f64) -> usize {
        self.pane.layout().row_at(from_top(height))
    }

    pub(super) fn is_in_margin(&self, pointer: &Pointer) -> bool {
        (0.0..float(self.pane.sizes().margin)).contains(&pointer.own_across)
    }

    pub(super) fn end_of_row(&self, row: usize) -> Position {
        Position::new(row, self.pane.rows().last_column(self.pane.text(), row))
    }

    /// `getZoneAtCoord`
    pub(super) fn zone_at(&self, height: f64) -> Option<AtZone> {
        let PlacedZone { zone, top } = self.pane.layout().zone_at(from_top(height))?;
        let after =
            (zone.after != self.pane.rows().count()).then(|| Position::new(zone.after + 1, 1));
        let before = (zone.after > 0).then(|| self.end_of_row(zone.after));
        let is_upper_half = height < as_float(top) + as_float(zone.height) / 2.0;
        let place = match (before, after) {
            (Some(before), Some(after)) => {
                if is_upper_half {
                    before
                } else {
                    after
                }
            }
            (before, after) => before.or(after)?,
        };
        Some(AtZone {
            id: zone.id,
            before,
            after,
            place,
        })
    }

    /// Finds what is under the pointer. `element` is what the browser sent the event to. Without it, as while the mouse is
    /// dragged, the browser is asked.
    pub(super) fn target(&self, pointer: &Pointer, element: Option<&Element>) -> Target {
        let mut hit = None;
        let element = match element {
            Some(element) => element.clone(),
            None => match hit.insert(self.hit(pointer)) {
                Hit::Text { element, .. } | Hit::Other(Some(element)) => element.clone(),
                Hit::Other(None) => return Target::Unknown,
            },
        };
        let target = self.target_in(pointer, &element, hit.as_ref());
        if let Some(target) = target {
            return target;
        }
        // The rows are under the pointer, and the browser finds no text in them.
        match hit.unwrap_or_else(|| self.hit(pointer)) {
            Hit::Text {
                place, is_injected, ..
            } => self.near(pointer, place, is_injected),
            Hit::Other(Some(other)) if other != element => self
                .target_in(pointer, &other, None)
                .unwrap_or(Target::Unknown),
            Hit::Other(_) => Target::Unknown,
        }
    }

    /// All that needs no look at the characters of a row. Nothing when it does.
    fn target_in(&self, pointer: &Pointer, element: &Element, hit: Option<&Hit>) -> Option<Target> {
        let is_in = |container: &web_sys::HtmlElement| container.contains(Some(element));
        if !is_in(self.guard()) {
            return Some(Target::Unknown);
        }
        if is_in(&self.widgets.element) || is_in(&self.overlay.element) {
            return Some(Target::Widget);
        }
        let is_scrolled = is_in(&self.scrolled.element);
        let class = element.class_name();
        let mut names = class.split_ascii_whitespace();
        let height = self.height_at(pointer);
        if is_scrolled && names.any(|name| name == "slider" || name == "scrollbar") {
            return Some(Target::Scrollbar(self.end_of_row(self.row_at(height))));
        }
        if let Some(zone) = self.zone_at(height) {
            return Some(Target::Zone(zone));
        }
        let total = as_float(self.pane.layout().height());
        let sizes = self.pane.sizes();
        if self.is_in_margin(pointer) {
            let place = if height > total {
                self.end_of_row(self.pane.rows().count())
            } else {
                Position::new(self.row_at(height), 1)
            };
            let across = pointer.own_across - float(sizes.glyphs);
            return Some(if across <= 0.0 {
                Target::Glyphs(place)
            } else if across <= float(sizes.numbers_width) {
                Target::Numbers(place)
            } else {
                Target::Signs(place)
            });
        }
        let across = self.across_text(pointer);
        let is_on = |(_, left, top): &&(Position, f64, f64)| {
            (*left..=left + 2.0).contains(&across)
                && (*top..=top + as_float(ROW_HEIGHT)).contains(&height)
        };
        if let Some((place, ..)) = self.cursor_places().iter().find(is_on) {
            let place = *place;
            return Some(Target::Text {
                place,
                is_injected: false,
                range: Range::new(place, place),
            });
        }
        if *element == *self.input.element {
            let place = self.pane.selection().cursor;
            return Some(Target::Text {
                place,
                is_injected: false,
                range: Range::new(place, place),
            });
        }
        let lines = self.lines_element();
        if !lines.contains(Some(element)) {
            return Some(if is_scrolled {
                Target::Scrollbar(self.end_of_row(self.row_at(height)))
            } else {
                Target::Unknown
            });
        }
        if height > total {
            return Some(Target::Empty(self.end_of_row(self.pane.rows().count())));
        }
        if element != lines {
            let row = self.row_at(height);
            let end = self.end_of_row(row);
            if end.column == 1 || across >= float(self.reader().width(row)) {
                return Some(Target::Empty(end));
            }
        }
        match hit {
            Some(Hit::Text {
                place, is_injected, ..
            }) => Some(self.near(pointer, *place, *is_injected)),
            Some(Hit::Other(_)) => Some(Target::Unknown),
            None => None,
        }
    }

    /// How far right the pointer is in the whole text.
    pub(super) fn across_text(&self, pointer: &Pointer) -> f64 {
        float(self.pane.across().position()) + pointer.own_across - float(self.pane.sizes().margin)
    }

    /// Of the characters around the one the browser found, the end that is nearest:
    /// `createMouseTargetFromHitTestPosition`.
    fn near(&self, pointer: &Pointer, place: Position, is_injected: bool) -> Target {
        let across = self.across_text(pointer);
        let mut reader = self.reader();
        let row = place.line;
        if across > float(reader.width(row)) {
            return Target::Empty(place);
        }
        let mut left = |column: usize| {
            let measured = reader.pieces(row, column, column)?;
            Some((round(measured.pieces.first()?.left), column))
        };
        let Some(own) = left(place.column) else {
            return Target::Unknown;
        };
        if (across - own.0).abs() < 1.0 {
            return Target::Text {
                place,
                is_injected,
                range: Range::new(place, place),
            };
        }
        let mut points = vec![own];
        if place.column > 1 {
            points.extend(left(place.column - 1));
        }
        if place.column < self.end_of_row(row).column {
            points.extend(left(place.column + 1));
        }
        points.sort_by(|one, other| one.0.total_cmp(&other.0));
        let around = points
            .windows(2)
            .find(|pair| (pair[0].0..=pair[1].0).contains(&across));
        let Some(pair) = around else {
            return Target::Text {
                place,
                is_injected,
                range: Range::new(place, place),
            };
        };
        let is_first = (pair[0].0 - across).abs() < (pair[1].0 - across).abs();
        let [first, last] = [pair[0].1, pair[1].1].map(|column| Position::new(row, column));
        Target::Text {
            place: if is_first { first } else { last },
            is_injected,
            range: Range::new(first.min(last), first.max(last)),
        }
    }

    /// Asks the browser which character is there: `doHitTest`.
    fn hit(&self, pointer: &Pointer) -> Hit {
        let height = self.height_at(pointer);
        let row = self.row_at(height);
        let top = as_float(self.pane.layout().top(row));
        let is_below = row == self.pane.rows().count() && height > top + as_float(ROW_HEIGHT);
        if !is_below {
            // It is possible to click between two rows, so the middle of the row counts.
            let middle = pointer.down + top + as_float(ROW_HEIGHT / 2) - height;
            let down = if middle <= pointer.top {
                pointer.top + 1.0
            } else if middle >= pointer.top + pointer.height {
                pointer.top + pointer.height - 1.0
            } else {
                middle
            };
            let hit = self.hit_at(pointer.across, down);
            if matches!(hit, Hit::Text { .. }) {
                return hit;
            }
        }
        self.hit_at(pointer.across, pointer.down)
    }

    fn hit_at(&self, across: f64, down: f64) -> Hit {
        let range = document().ok().and_then(|document| {
            let document: CaretDocument = JsValue::from(document).unchecked_into();
            document.caret_range_from_point(across, down).ok()?
        });
        let start = range
            .and_then(|range| Some((range.start_container().ok()?, range.start_offset().ok()?)));
        let Some((node, offset)) = start else {
            return Hit::Other(None);
        };
        // The text of a span, in a span for the row, in the row. Or the span itself.
        let is_text = node.node_type() == PageNode::TEXT_NODE;
        let span = if is_text {
            node.parent_node()
        } else {
            Some(node.clone())
        };
        let row = parent(parent(span.as_ref()).as_ref());
        let element = span
            .as_ref()
            .and_then(|span| span.dyn_ref::<Element>().cloned());
        let Some(element) = element else {
            return Hit::Other(None);
        };
        if !is_row(row.as_ref()) {
            return Hit::Other(Some(element));
        }
        let character = if is_text {
            usize::try_from(offset).unwrap_or(0)
        } else {
            length_of(&node)
        };
        match self.place_of(&element, row.as_ref(), character) {
            Some(place) => {
                let rows = self.pane.rows();
                Hit::Text {
                    is_injected: rows.is_injected(place),
                    place: rows.settled(place, BreakSide::Either),
                    element,
                }
            }
            None => Hit::Other(Some(element)),
        }
    }

    /// `getPositionFromDOMInfo`
    fn place_of(
        &self,
        span: &Element,
        row: Option<&PageNode>,
        character: usize,
    ) -> Option<Position> {
        let row = self.row_of(row?.dyn_ref()?)?;
        if self.end_of_row(row).column == 1 {
            return Some(Position::new(row, 1));
        }
        let mut part = 0;
        let mut before = span.previous_sibling();
        while let Some(node) = before {
            part += 1;
            before = node.previous_sibling();
        }
        let places = self.places_of(row)?;
        let column = places.offset_of(Place { part, character }, length_of(span)) + 1;
        Some(Position::new(
            row,
            column.max(self.pane.rows().first_column(row)),
        ))
    }
}

/// A height as whole pixels. All places in a layout are whole, so nothing is lost.
fn from_top(height: f64) -> usize {
    usize::try_from(whole(height.floor())).unwrap_or(0)
}
