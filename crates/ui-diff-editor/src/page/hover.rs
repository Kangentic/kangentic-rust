//! What is told about the place the pointer rests on: who wrote a line, and what the sign of a fold does. A port of what
//! `contentHoverController.js`, `contentHoverWidget.js`, `glyphHoverController.js` and `contentWidgets.js` do for these.
//!
//! The original keeps its box while the pointer comes closer to it, but never gets there: it looks at a place the box
//! never notes. So the box goes when the pointer has been elsewhere for a while, and stays only under the pointer.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use web_sys::{Element, KeyboardEvent, MouseEvent};

use super::diff::{FONT_SIZE, Side, State, act, at};
use super::listen::{Listener, Order};
use super::node::Node;
use super::side::SideView;
use super::target::{Pointer, Target};
use super::timer::Timer;
use super::{Error, document, window};
use crate::ranges::{Position, Range};
use crate::view::overlays::Measure;
use crate::view::pane::ROW_HEIGHT;
use crate::view::scroll::float;
use crate::view::wrap::{Side as BreakSide, as_float};

/// Until it is told, and until the box goes once the pointer is elsewhere, in milliseconds.
const REST: i32 = 300;
/// How far inside the edge of a box the pointer has to be to be on it.
const EDGE: f64 = 3.0;
/// What is kept free at the edges of the window.
const FREE_BESIDE: f64 = 15.0;
const FREE_ABOVE: f64 = 22.0;
/// The same when the side of the line is chosen.
const LEAST_ABOVE: f64 = 30.0;
const LEAST_BELOW: f64 = 24.0;
const NARROWEST: i32 = 150;
const FOLDS_AGAIN: &str = "Fold Unchanged Region";

/// What the app tells about a line: something in the font of code, and what follows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub code: String,
    pub text: String,
}

/// What the pointer rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Anchor {
    /// Characters of the text.
    Text(Range),
    /// The sign beside a row.
    Sign(usize),
}

/// The box.
struct Card {
    /// What is placed in the window.
    outer: Node,
    /// What gets the size of the content, from the outside in. The box of a sign has none.
    sized: Vec<Node>,
    content: web_sys::HtmlElement,
    anchor: Anchor,
    _listeners: Vec<Listener>,
}

#[derive(Default)]
pub(super) struct Hovering {
    /// What there is to tell, by line.
    pub hints: Vec<(usize, Hint)>,
    asked: Option<Anchor>,
    waiting: Option<Timer>,
    reacting: Option<Timer>,
    /// The last move of the pointer.
    moved: Option<MouseEvent>,
    card: Option<Card>,
    is_down: bool,
}

/// `isMousePositionWithinElement`
fn is_on(element: &Element, across: f64, down: f64) -> bool {
    let rect = element.get_bounding_client_rect();
    (rect.left() + EDGE..=rect.right() - EDGE).contains(&across)
        && (rect.top() + EDGE..=rect.bottom() - EDGE).contains(&down)
}

pub(super) fn window_size() -> Result<(f64, f64), Error> {
    let window = window()?;
    let size = |value: wasm_bindgen::JsValue| value.as_f64().ok_or(Error::Missing("size"));
    Ok((size(window.inner_width()?)?, size(window.inner_height()?)?))
}

impl Card {
    fn is_on(&self, event: &MouseEvent) -> bool {
        is_on(
            &self.outer.element,
            f64::from(event.client_x()),
            f64::from(event.client_y()),
        )
    }

    fn holds(&self, target: Option<&Element>) -> bool {
        target.is_some_and(|target| self.outer.element.contains(Some(target)))
    }

    fn has_focus(&self) -> bool {
        let active = document().ok().and_then(|document| document.active_element());
        self.holds(active.as_ref())
    }
}

impl SideView {
    /// What the pointer rests on, when something can be told about it.
    fn anchor(&self, pointer: &Pointer, target: &Target) -> Option<Anchor> {
        let in_text = |range: Range| {
            let (start, end) = (self.place_in_text(range.start), self.place_in_text(range.end));
            Some(Anchor::Text(Range::new(start, end)))
        };
        match target {
            Target::Text { range, .. } => in_text(*range),
            Target::Empty(place) => {
                let is_below = self.height_at(pointer) > as_float(self.pane.layout().height());
                let distance = self.across_text(pointer) - float(self.reader().width(place.line));
                let is_near = !is_below && distance < self.pane.font().half / 2.0;
                is_near.then(|| in_text(Range::new(*place, *place)))?
            }
            Target::Glyphs(place) => Some(Anchor::Sign(place.line)),
            _ => None,
        }
    }

    fn has_sign(&self, row: usize) -> bool {
        let marks = self.pane.marks_between(row, row);
        marks.iter().any(|mark| mark.look.glyph_class.is_some())
    }

    /// Where the box of a text goes, for its size with the border.
    fn place_above(
        &self,
        anchor: Position,
        (width, height): (f64, f64),
    ) -> Result<Option<(f64, f64)>, Error> {
        let pane = &self.pane;
        let place = pane.rows().to_rows(pane.text(), anchor, BreakSide::Either);
        let measured = self.reader().pieces(place.line, place.column, place.column);
        let Some(left) = measured.and_then(|measured| Some(measured.pieces.first()?.left)) else {
            return Ok(None);
        };
        let rect = self.editor.element.get_bounding_client_rect();
        let (window_width, window_height) = window_size()?;
        let top = rect.top() + as_float(pane.layout().top(place.line)) - float(pane.down().position());
        let bottom = top + as_float(ROW_HEIGHT);
        let above = (top - LEAST_ABOVE).min(height);
        let below = (window_height - bottom - LEAST_BELOW).min(height);
        let down = if above.max(below) <= above {
            (top - height).max(FREE_ABOVE)
        } else {
            bottom
        };
        let left = rect.left() + left - float(pane.across().position()) + float(pane.sizes().margin);
        let last = (rect.right() + width).min(window_width - FREE_BESIDE) - width;
        let across = left.min(last).max(FREE_BESIDE.max(rect.left() - width));
        Ok(Some((across, down)))
    }

    /// The same for the box of a sign.
    fn place_beside(&self, row: usize, height: f64) -> (f64, f64) {
        let rect = self.editor.element.get_bounding_client_rect();
        let sizes = self.pane.sizes();
        let top = as_float(self.pane.layout().top(row)) - float(self.pane.down().position());
        let top = (top - (height - as_float(ROW_HEIGHT)) / 2.0).round();
        let down = top.min(float(sizes.height) - height).max(0.0);
        (rect.left() + float(sizes.glyphs), rect.top() + down)
    }
}

impl State {
    /// Hears that the pointer moved over a text.
    pub(super) fn hover(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        if self.is_selecting() {
            return Ok(());
        }
        let hovering = &mut self.hovering[at(side)];
        let card = hovering.card.as_ref();
        let is_on_card = card.is_some_and(|card| card.is_on(event));
        if hovering.is_down && !is_on_card {
            return self.stop_hovering(side);
        }
        hovering.moved = Some(event.clone());
        if is_on_card || card.is_some_and(Card::has_focus) {
            hovering.reacting = None;
            return Ok(());
        }
        let waits = card.is_some_and(|card| matches!(card.anchor, Anchor::Text(_)));
        if !waits {
            return self.react(side);
        }
        if self.hovering[at(side)].reacting.is_none() {
            let itself = Weak::clone(&self.itself);
            let timer = Timer::after(REST, move || {
                act(&itself, move |state| {
                    state.hovering[at(side)].reacting = None;
                    state.react(side)
                });
            })?;
            self.hovering[at(side)].reacting = Some(timer);
        }
        Ok(())
    }

    fn react(&mut self, side: Side) -> Result<(), Error> {
        let Some(event) = self.hovering[at(side)].moved.clone() else {
            return Ok(());
        };
        let view = &self.sides[at(side)];
        let pointer = view.pointer(&event);
        let element = event.target().and_then(|target| target.dyn_into().ok());
        let target = view.target(&pointer, element.as_ref());
        let Some(anchor) = view.anchor(&pointer, &target) else {
            return self.stop_hovering(side);
        };
        let hovering = &mut self.hovering[at(side)];
        if hovering.asked == Some(anchor) {
            return Ok(());
        }
        let is_sign = |anchor: &Anchor| matches!(anchor, Anchor::Sign(_));
        let old = hovering.card.as_ref().map(|card| card.anchor);
        if is_sign(&anchor) || old.as_ref().is_some_and(is_sign) {
            self.stop_hovering(side)?;
        }
        let itself = Weak::clone(&self.itself);
        let hovering = &mut self.hovering[at(side)];
        hovering.asked = Some(anchor);
        hovering.waiting = Some(Timer::after(REST, move || {
            act(&itself, move |state| state.tell(side, anchor));
        })?);
        Ok(())
    }

    /// Hears that the pointer left a text.
    pub(super) fn leave(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        let hovering = &mut self.hovering[at(side)];
        hovering.moved = None;
        hovering.reacting = None;
        if hovering.card.as_ref().is_some_and(|card| card.is_on(event)) {
            return Ok(());
        }
        self.stop_hovering(side)
    }

    /// Hears that a button went down or up on a text.
    pub(super) fn hover_pressed(
        &mut self,
        side: Side,
        event: &MouseEvent,
        is_down: bool,
    ) -> Result<(), Error> {
        let hovering = &mut self.hovering[at(side)];
        hovering.is_down = is_down;
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok());
        let card = hovering.card.as_ref();
        if !is_down || card.is_some_and(|card| card.holds(target.as_ref()) || card.is_on(event)) {
            return Ok(());
        }
        self.stop_hovering(side)
    }

    /// Tells nothing, now and later.
    pub(super) fn stop_hovering(&mut self, side: Side) -> Result<(), Error> {
        let hovering = &mut self.hovering[at(side)];
        hovering.asked = None;
        hovering.waiting = None;
        let Some(card) = hovering.card.take() else {
            return Ok(());
        };
        let had_focus = card.has_focus();
        card.outer.element.remove();
        if had_focus {
            self.focus(side)?;
        }
        Ok(())
    }

    fn tell(&mut self, side: Side, anchor: Anchor) -> Result<(), Error> {
        let view = &self.sides[at(side)];
        let hovering = &self.hovering[at(side)];
        let row = Node::new("div", "")?;
        match anchor {
            Anchor::Sign(line) if view.has_sign(line) => {
                row.element.set_class_name("hover-row markdown-hover");
                row.add(&hover_contents(None, FOLDS_AGAIN)?)?;
            }
            Anchor::Text(range) => {
                // A text before a line counts for its first character too.
                let is_at_start = range.end.column <= 2;
                let hints = hovering.hints.iter();
                let mut hints = hints.filter(|(line, _)| is_at_start && *line == range.start.line);
                let Some((_, hint)) = hints.next() else {
                    return self.forget_card(side);
                };
                row.element.set_class_name("hover-row hover-row-with-copy");
                row.attribute("tabindex", "0")?;
                let contents = Node::new("div", "hover-row-contents")?;
                let words = Node::new("div", "markdown-hover")?;
                words.add(&hover_contents(Some(&hint.code), &hint.text)?)?;
                contents.add(&words)?;
                row.add(&contents)?;
                let copy = Node::new("div", "")?;
                for (name, value) in [
                    ("tabindex", "0"),
                    ("class", "button hover-copy-button codicon codicon-copy"),
                    ("role", "button"),
                    ("aria-label", "Copy"),
                ] {
                    copy.attribute(name, value)?;
                }
                row.add(&copy)?;
            }
            Anchor::Sign(_) => return self.forget_card(side),
        }
        self.show_card(side, anchor, &row)
    }

    /// Takes the box away when the new place has nothing to tell. What was asked for stays known.
    fn forget_card(&mut self, side: Side) -> Result<(), Error> {
        let asked = self.hovering[at(side)].asked;
        self.stop_hovering(side)?;
        self.hovering[at(side)].asked = asked;
        Ok(())
    }

    fn show_card(&mut self, side: Side, anchor: Anchor, row: &Node) -> Result<(), Error> {
        let mut card = match self.hovering[at(side)].card.take() {
            Some(card) => card,
            None => self.new_card(side, anchor)?,
        };
        card.anchor = anchor;
        card.content.set_text_content(None);
        card.content.append_child(&row.element)?;
        let view = &self.sides[at(side)];
        let place = match anchor {
            Anchor::Sign(row) => {
                let height = f64::from(card.outer.element.client_height());
                Some(view.place_beside(row, height))
            }
            Anchor::Text(range) => {
                let sizes = view.pane.sizes();
                let size = card.fit(float(sizes.width), float(sizes.height));
                view.place_above(range.start, size)?
            }
        };
        if let Some((left, top)) = place {
            card.outer.pixels("left", left);
            card.outer.pixels("top", top);
            card.outer.style("visibility", "inherit");
        }
        self.hovering[at(side)].card = Some(card);
        Ok(())
    }

    fn new_card(&self, side: Side, anchor: Anchor) -> Result<Card, Error> {
        let hover = Node::new("div", "monaco-hover fade-in")?;
        hover.attribute("tabindex", "0")?;
        hover.attribute("role", "tooltip")?;
        let mut area = Node::new("div", "monaco-scrollable-element ")?;
        area.attribute("role", "presentation")?;
        area.styles(&[("position", "relative"), ("overflow", "hidden")]);
        let mut content = Node::new("div", "monaco-hover-content")?;
        content.style("overflow", "hidden");
        area.add(&content)?;
        hover.add(&area)?;
        let is_text = matches!(anchor, Anchor::Text(_));
        let (mut outer, inner) = if is_text {
            let outer = Node::new("div", "monaco-resizable-hover")?;
            outer.add(&hover)?;
            (outer, Some(hover))
        } else {
            (hover, None)
        };
        // It is measured before it is seen.
        outer.styles(&[("position", "fixed"), ("visibility", "hidden")]);
        outer.style("z-index", if is_text { "50" } else { "11" });
        outer.pixels("max-width", window_size()?.0);
        if is_text {
            content.pixels("font-size", FONT_SIZE);
            let height = as_float(ROW_HEIGHT) / f64::from(FONT_SIZE);
            content.style("line-height", &height.to_string());
        }
        self.sides[at(side)].editor.add(&outer)?;
        let (left, pressed, copied) = (
            Weak::clone(&self.itself),
            Weak::clone(&self.itself),
            Weak::clone(&self.itself),
        );
        let element = &outer.element;
        let listeners = vec![
            Listener::new(element, "mouseleave", Order::Usual, move |event: &MouseEvent| {
                let (across, down) = (f64::from(event.client_x()), f64::from(event.client_y()));
                act(&left, move |state| {
                    let editor = &state.sides[at(side)].editor.element;
                    if is_on(editor, across, down) {
                        return Ok(());
                    }
                    state.stop_hovering(side)
                });
            })?,
            Listener::new(element, "keydown", Order::Usual, move |event: &KeyboardEvent| {
                let is_copy = is_copy_button(event.target());
                if event.key() == "Escape" {
                    act(&pressed, move |state| state.stop_hovering(side));
                } else if is_copy && matches!(event.key().as_str(), "Enter" | " ") {
                    event.prevent_default();
                    act(&pressed, move |state| state.copy_hint(side));
                }
            })?,
            Listener::new(element, "click", Order::Usual, move |event: &MouseEvent| {
                if is_copy_button(event.target()) {
                    act(&copied, move |state| state.copy_hint(side));
                }
            })?,
        ];
        Ok(Card {
            outer,
            content: content.element.clone(),
            sized: inner.into_iter().chain([area, content]).collect(),
            anchor,
            _listeners: listeners,
        })
    }

    fn copy_hint(&mut self, side: Side) -> Result<(), Error> {
        if let Some(card) = &self.hovering[at(side)].card {
            let text = card.content.text_content().unwrap_or_default();
            // The browser tells of a clipboard it may not use, and the original does not either.
            let _ = window()?.navigator().clipboard().write_text(text.trim());
        }
        Ok(())
    }
}

fn is_copy_button(target: Option<web_sys::EventTarget>) -> bool {
    let element = target.and_then(|target| target.dyn_into::<Element>().ok());
    element.is_some_and(|element| element.class_list().contains("hover-copy-button"))
}

/// A paragraph, as the original's Markdown draws it.
fn hover_contents(code: Option<&str>, text: &str) -> Result<Node, Error> {
    let contents = Node::new("div", "hover-contents")?;
    let drawn = Node::new("div", "rendered-markdown")?;
    let words = Node::new("p", "")?;
    let page = document()?;
    if let Some(code) = code {
        let own = Node::new("code", "")?;
        own.element.set_text_content(Some(code));
        words.add(&own)?;
        words.element.append_child(&page.create_text_node(" "))?;
    }
    words.element.append_child(&page.create_text_node(text))?;
    words.element.normalize();
    drawn.add(&words)?;
    contents.add(&drawn)?;
    Ok(contents)
}

impl Card {
    fn size(&mut self, name: &'static str, value: &str) {
        for node in &mut self.sized {
            node.style(name, value);
        }
    }

    /// Makes it as large as what is in it, and says how large that is with its border: `handleContentsChanged`.
    fn fit(&mut self, width: f64, height: f64) -> (f64, f64) {
        let (widest, highest) = ((width * 0.66).max(750.0), (height / 4.0).max(250.0));
        self.size("width", "auto");
        self.size("height", "auto");
        self.size("max-width", &format!("{widest}px"));
        self.size("max-height", &format!("{highest}px"));
        self.outer
            .style("--vscode-hover-maxWidth", &format!("{widest}px"));
        // The original starts from the size of the whole text.
        self.outer.pixels("width", width);
        self.outer.pixels("height", height);
        let content = self.content.clone();
        let own = (content.offset_width() + 2, content.offset_height());
        self.size("width", &format!("{}px", own.0));
        self.size("height", &format!("{}px", own.1));
        let own = (content.offset_width(), content.offset_height());
        let row = i32::try_from(ROW_HEIGHT).unwrap_or(0);
        self.outer.pixels("width", own.0.max(NARROWEST.min(own.0)));
        self.outer.pixels("height", own.1.max(row + 8));
        let rect = self.outer.element.get_bounding_client_rect();
        (rect.width().round(), rect.height().round())
    }
}
