//! What is told about the place the pointer rests on: who wrote a line, where a link leads, why a character has a box,
//! and what the sign of a fold does. A port of what
//! `contentHoverController.js`, `contentHoverWidget.js`, `glyphHoverController.js` and `contentWidgets.js` do for these.
//!
//! The original means to keep its box while the pointer comes closer to it, and to keep of it what fits the next place.
//! It does neither, because it looks at a place the box never notes. So the box stays under the pointer, and otherwise
//! until the pointer is on nothing or there is something else to tell. Kept.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, KeyboardEvent, MouseEvent};

use super::marks::marks;
use super::mouse::target_of;
use super::target::{Pointer, Target};
use crate::page::diff::{FONT_SIZE, Side, State, act, at};
use crate::page::dom::listen::{Listener, Order};
use crate::page::dom::node::Node;
use crate::page::dom::timer::Timer;
use crate::page::side::SideView;
use crate::page::widgets::aria::{Urgency, tell};
use crate::page::{Error, document, window};
use crate::ranges::{Position, Range};
use crate::view::draw::overlays::{Look, Measure};
use crate::view::notices::told::{Message, Word, long_line_message};
use crate::view::notices::unusual::Character;
use crate::view::pane::{Owner, ROW_HEIGHT};
use crate::view::scroll::float;
use crate::view::text::wrap::{Side as BreakSide, as_float};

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

impl Hint {
    /// It is told of the text before a line, and of the first character after that.
    pub(in crate::page) fn at_start_of(self, line: usize) -> Message {
        let place = Position::new(line, 1);
        Message {
            range: Range::new(place, place),
            words: vec![
                Word::Code(self.code),
                Word::Plain(format!(" {}", self.text)),
            ],
            copied: None,
            is_wider: true,
        }
    }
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
    /// What it tells, by row.
    told: Vec<Message>,
    _listeners: Vec<Listener>,
}

#[derive(Default)]
pub(in crate::page) struct Hovering {
    /// What the app has to tell.
    pub hints: Vec<Message>,
    asked: Option<Anchor>,
    waiting: Option<Timer>,
    reacting: Option<Timer>,
    /// Where the pointer moved to last. Drawing takes elements away, so the event would not say it later.
    moved: Option<Option<Anchor>>,
    card: Option<Card>,
    is_down: bool,
}

/// `isMousePositionWithinElement`
fn is_on(element: &Element, across: f64, down: f64) -> bool {
    let rect = element.get_bounding_client_rect();
    (rect.left() + EDGE..=rect.right() - EDGE).contains(&across)
        && (rect.top() + EDGE..=rect.bottom() - EDGE).contains(&down)
}

pub(in crate::page) fn window_size() -> Result<(f64, f64), Error> {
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
        let active = document()
            .ok()
            .and_then(|document| document.active_element());
        self.holds(active.as_ref())
    }
}

impl SideView {
    /// What the pointer rests on, when something can be told about it.
    fn anchor(&self, pointer: &Pointer, target: &Target) -> Option<Anchor> {
        let in_text = |range: Range| {
            let (start, end) = (
                self.place_in_text(range.start),
                self.place_in_text(range.end),
            );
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

    /// Where the box of a text goes, for its size with the border. It starts at `first` when that is near enough.
    fn place_above(
        &self,
        (anchor, first): (Position, usize),
        (width, height): (f64, f64),
    ) -> Result<Option<(f64, f64)>, Error> {
        let pane = &self.pane;
        let (rows, text) = (pane.rows(), pane.text());
        let place = rows.to_rows(text, anchor, BreakSide::Either);
        let row_start = rows.to_text(
            text,
            Position::new(place.line, rows.first_column(place.line)),
        );
        let first = Position::new(anchor.line, first.max(row_start.column));
        let left = |place: Position| {
            let place = rows.to_rows(text, place, BreakSide::Either);
            let measured = self
                .reader()
                .pieces(place.line, place.column, place.column)?;
            Some(measured.pieces.first()?.left.round())
        };
        let (Some(own), Some(first)) = (left(anchor), left(first)) else {
            return Ok(None);
        };
        let room = width - pane.font().full;
        let left = if first < own {
            first.max(own - room)
        } else {
            first.min(own + room)
        };
        let rect = self.editor.element.get_bounding_client_rect();
        let (window_width, window_height) = window_size()?;
        let top =
            rect.top() + as_float(pane.layout().top(place.line)) - float(pane.down().position());
        let bottom = top + as_float(ROW_HEIGHT);
        let above = (top - LEAST_ABOVE).min(height);
        let below = (window_height - bottom - LEAST_BELOW).min(height);
        let down = if above.max(below) <= above {
            (top - height).max(FREE_ABOVE)
        } else {
            bottom
        };
        let left =
            rect.left() + left - float(pane.across().position()) + float(pane.sizes().margin);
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
    pub(in crate::page) fn hover(
        &mut self,
        side: Side,
        event: &MouseEvent,
        (pointer, target): (&Pointer, &Target),
    ) -> Result<(), Error> {
        if self.is_selecting() {
            return Ok(());
        }
        let anchor = self.sides[at(side)].anchor(pointer, target);
        let hovering = &mut self.hovering[at(side)];
        let card = hovering.card.as_ref();
        let element = target_of(event);
        let is_on_card = card.is_some_and(|card| card.holds(element.as_ref()) || card.is_on(event));
        if hovering.is_down && !is_on_card {
            (hovering.moved, hovering.reacting) = (None, None);
            return self.stop_hovering(side);
        }
        hovering.moved = Some(anchor);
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
        // What waits for this is forgotten together with where the pointer was.
        let Some(anchor) = self.hovering[at(side)].moved.flatten() else {
            return self.stop_hovering(side);
        };
        let is_sign = |anchor: &Anchor| matches!(anchor, Anchor::Sign(_));
        let hovering = &self.hovering[at(side)];
        if hovering.asked == Some(anchor) {
            return Ok(());
        }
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
    pub(in crate::page) fn leave(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        let hovering = &mut self.hovering[at(side)];
        hovering.moved = None;
        hovering.reacting = None;
        let to = event.related_target().and_then(|to| to.dyn_into().ok());
        let is_on_card = |card: &Card| card.holds(to.as_ref()) || card.is_on(event);
        if hovering.card.as_ref().is_some_and(is_on_card) {
            return Ok(());
        }
        self.stop_hovering(side)
    }

    /// Hears that a button went down or up on a text.
    pub(in crate::page) fn hover_pressed(
        &mut self,
        side: Side,
        event: &MouseEvent,
        is_down: bool,
    ) -> Result<(), Error> {
        let hovering = &mut self.hovering[at(side)];
        hovering.is_down = is_down;
        let target = target_of(event);
        let card = hovering.card.as_ref();
        if !is_down || card.is_some_and(|card| card.holds(target.as_ref()) || card.is_on(event)) {
            return Ok(());
        }
        self.stop_hovering(side)
    }

    /// Tells nothing, now and later.
    pub(in crate::page) fn stop_hovering(&mut self, side: Side) -> Result<(), Error> {
        let hovering = &mut self.hovering[at(side)];
        hovering.asked = None;
        hovering.waiting = None;
        self.hide_card(side)
    }

    /// Takes the box away. What was asked for stays known.
    fn hide_card(&mut self, side: Side) -> Result<(), Error> {
        let Some(card) = self.hovering[at(side)].card.take() else {
            return Ok(());
        };
        let had_focus = card.has_focus();
        card.outer.element.remove();
        self.side(side).pane.mark(Owner::Hovered, Vec::new());
        self.wants_frame = true;
        if had_focus {
            self.focus(side)?;
        }
        Ok(())
    }

    fn tell(&mut self, side: Side, anchor: Anchor) -> Result<(), Error> {
        match anchor {
            Anchor::Sign(row) if self.sides[at(side)].has_sign(row) => {
                let node = Node::new("div", "hover-row markdown-hover")?;
                node.add(&hover_contents(&[Word::Plain(FOLDS_AGAIN.to_owned())])?)?;
                self.show_card(side, anchor, &[node])
            }
            Anchor::Sign(_) => self.hide_card(side),
            Anchor::Text(range) => {
                let messages = self.messages(side, range);
                if messages.is_empty() {
                    return self.hide_card(side);
                }
                self.show_messages(side, anchor, messages)
            }
        }
    }

    /// All there is to tell of a place: that its line is too long, the rest in the order of the text, and last why
    /// characters have a box.
    fn messages(&self, side: Side, place: Range) -> Vec<Message> {
        let system = self.platform.system();
        let hints = self.hovering[at(side)].hints.iter();
        let hints = hints.filter(|message| message.is_about(place)).cloned();
        let links = self.linking[at(side)].links.iter();
        let links = links.filter(|link| link.range.start.line == place.start.line);
        let links = links.map(|link| link.message(system));
        let mut messages: Vec<Message> = hints
            .chain(links.filter(|link| link.is_about(place)))
            .collect();
        messages.sort_by_key(|message| (message.range.start, message.range.end));
        let length = self.pane(side).text().line(place.start.line).len();
        messages.splice(..0, long_line_message(length, place));
        messages.extend(self.unusual_messages(side, place));
        messages
    }

    fn show_messages(
        &mut self,
        side: Side,
        anchor: Anchor,
        told: Vec<Message>,
    ) -> Result<(), Error> {
        let rows: Vec<Node> = told.iter().map(message_row).collect::<Result<_, _>>()?;
        let ranges = told.iter().map(|message| message.range);
        let all = ranges
            .reduce(|one, other| Range::new(one.start.min(other.start), one.end.max(other.end)));
        let look = Look {
            class: Some("hoverHighlight".into()),
            ..Look::default()
        };
        let pane = &mut self.side(side).pane;
        pane.mark(Owner::Hovered, marks(all.into_iter().collect(), look));
        self.wants_frame = true;
        let mut card = self.card_for(side, anchor)?;
        card.told = told;
        self.hovering[at(side)].card = Some(card);
        self.show_card(side, anchor, &rows)
    }

    /// The box that is there, or a new one.
    fn card_for(&mut self, side: Side, anchor: Anchor) -> Result<Card, Error> {
        match self.hovering[at(side)].card.take() {
            Some(card) => Ok(card),
            None => self.new_card(side, anchor),
        }
    }

    fn show_card(&mut self, side: Side, anchor: Anchor, rows: &[Node]) -> Result<(), Error> {
        let mut card = self.card_for(side, anchor)?;
        card.anchor = anchor;
        card.content.set_text_content(None);
        for row in rows {
            card.content.append_child(&row.element)?;
        }
        let view = &self.sides[at(side)];
        let place = match anchor {
            Anchor::Sign(row) => {
                let height = f64::from(card.outer.element.client_height());
                Some(view.place_beside(row, height))
            }
            Anchor::Text(range) => {
                let sizes = view.pane.sizes();
                let size = card.fit(float(sizes.width), float(sizes.height));
                let starts = card.told.iter().map(|message| message.range.start.column);
                let first = starts.fold(range.start.column, usize::min);
                view.place_above((range.start, first), size)?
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
        let (left, pressed) = (Weak::clone(&self.itself), Weak::clone(&self.itself));
        let element = &outer.element;
        let mut listeners = vec![
            Listener::on(
                element,
                "mouseleave",
                Order::Usual,
                move |event: &MouseEvent| {
                    let (across, down) = (f64::from(event.client_x()), f64::from(event.client_y()));
                    act(&left, move |state| {
                        let editor = &state.sides[at(side)].editor.element;
                        if is_on(editor, across, down) {
                            return Ok(());
                        }
                        state.stop_hovering(side)
                    });
                },
            ),
            Listener::on(
                element,
                "keydown",
                Order::Usual,
                move |event: &KeyboardEvent| {
                    if event.key() == "Escape" {
                        act(&pressed, move |state| state.stop_hovering(side));
                    } else if matches!(event.key().as_str(), "Enter" | " ")
                        && let Some(button) = Button::of(event)
                    {
                        event.prevent_default();
                        act(&pressed, move |state| state.press_in_card(side, button));
                    }
                },
            ),
        ];
        // The middle button follows a link too.
        for name in ["click", "auxclick"] {
            let clicked = Weak::clone(&self.itself);
            let clicks = move |event: &MouseEvent| {
                let button = Button::of(event).filter(|button| match button {
                    Button::Copy(_) => event.button() == 0,
                    Button::Link(_) => event.button() <= 1,
                });
                if let Some(button) = button {
                    event.prevent_default();
                    act(&clicked, move |state| state.press_in_card(side, button));
                }
            };
            listeners.push(Listener::on(element, name, Order::Usual, clicks));
        }
        Ok(Card {
            outer,
            content: content.element.clone(),
            sized: inner.into_iter().chain([area, content]).collect(),
            anchor,
            told: Vec::new(),
            _listeners: listeners,
        })
    }

    fn press_in_card(&mut self, side: Side, button: Button) -> Result<(), Error> {
        let index = match button {
            Button::Link(url) => {
                return match Character::from_url(&url) {
                    Some(character) => self.ask_about(side, &character),
                    None => self.follow_link(side, &url),
                };
            }
            Button::Copy(index) => index,
        };
        let card = self.hovering[at(side)].card.as_ref();
        let text = card.and_then(|card| {
            card.told.get(index)?.copied.clone().or_else(|| {
                let row = card.content.children().item(u32::try_from(index).ok()?)?;
                let row = row.dyn_into::<HtmlElement>().ok()?;
                Some(on_one_line(&row.inner_text()))
            })
        });
        // The button is in a row of the box, and each row says something.
        let text = text.ok_or(Error::Missing("row of a box"))?;
        // The browser tells of a clipboard it may not use, and the original does not either.
        let _ = window()?.navigator().clipboard().write_text(&text);
        tell(Urgency::Status, "Copied to clipboard")
    }
}

/// What can be pressed in a box.
enum Button {
    /// Copies the row with this number.
    Copy(usize),
    Link(String),
}

impl Button {
    fn of(event: &web_sys::Event) -> Option<Self> {
        let element = event.target()?.dyn_into::<Element>().ok()?;
        if let Some(url) = element.get_attribute("data-href") {
            return Some(Self::Link(url));
        }
        if !element.class_list().contains("hover-copy-button") {
            return None;
        }
        let mut before = element.parent_element()?.previous_element_sibling();
        let mut index = 0;
        while let Some(row) = before {
            index += 1;
            before = row.previous_element_sibling();
        }
        Some(Self::Copy(index))
    }
}

/// Every run of blanks as one, which leaves the ends of lines: `getAccessibleContent`.
fn on_one_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for letter in text.chars() {
        let is_blank = letter.is_whitespace() && !matches!(letter, '\n' | '\r');
        if !is_blank {
            line.push(letter);
        } else if !line.ends_with(' ') {
            line.push(' ');
        }
    }
    line
}

fn message_row(message: &Message) -> Result<Node, Error> {
    let row = Node::new("div", "hover-row hover-row-with-copy")?;
    row.attribute("tabindex", "0")?;
    let contents = Node::new("div", "hover-row-contents")?;
    let words = Node::new("div", "markdown-hover")?;
    words.add(&hover_contents(&message.words)?)?;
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
    Ok(row)
}

/// A paragraph, as the original's Markdown draws it.
fn hover_contents(told: &[Word]) -> Result<Node, Error> {
    let contents = Node::new("div", "hover-contents")?;
    let drawn = Node::new("div", "rendered-markdown")?;
    let words = Node::new("p", "")?;
    let page = document()?;
    for word in told {
        match word {
            Word::Plain(text) => {
                words.element.append_child(&page.create_text_node(text))?;
            }
            Word::Code(code) => {
                let own = Node::new("code", "")?;
                own.element.set_text_content(Some(code));
                words.add(&own)?;
            }
            Word::Link {
                text,
                title,
                url,
                href,
            } => {
                let own = Node::new("a", "")?;
                for (name, value) in [
                    ("href", href.as_str()),
                    ("title", title),
                    ("draggable", "false"),
                    ("data-href", url),
                ] {
                    own.attribute(name, value)?;
                }
                own.element.set_text_content(Some(text));
                words.add(&own)?;
            }
        }
    }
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
