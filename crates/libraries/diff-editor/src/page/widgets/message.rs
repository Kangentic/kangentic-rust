//! Tells who types into a text that it cannot be changed. Parts of `messageController.js` and `nativeEditContext.js`.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{
    ClipboardEvent, Element, Event as PageEvent, EventTarget, KeyboardEvent, MouseEvent,
};

use super::aria::{Urgency, tell};
use crate::page::diff::{BOTH, Side, State, act, at};
use crate::page::dom::listen::{Listener, Order};
use crate::page::dom::node::Node;
use crate::page::dom::timer::Timer;
use crate::page::input::hover::window_size;
use crate::page::input::target::Target;
use crate::page::side::SideView;
use crate::page::{Error, document, window};
use crate::ranges::{Position, Range};
use crate::view::draw::overlays::Measure as _;
use crate::view::notices::message::{Area, Bounds, CLASS, READ_ONLY, markup, place_box};
use crate::view::pane::ROW_HEIGHT;
use crate::view::scroll::{Reveal, Room, float};
use crate::view::text::wrap::{Side as BreakSide, as_float};

/// Until a box that fades is gone, in milliseconds, when the browser does not say that it is.
const FADED: i32 = 110;

#[wasm_bindgen]
extern "C" {
    /// What gets typed text without a field. Chromium has it and WebKit does not, and `web-sys` has it only as a trial.
    #[wasm_bindgen(extends = EventTarget)]
    type EditContext;

    #[wasm_bindgen(constructor, catch)]
    fn new() -> Result<EditContext, JsValue>;
}

/// The element of a box, which is taken out of the page with it.
struct Floating(Node);

impl Drop for Floating {
    fn drop(&mut self) {
        self.0.element.remove();
    }
}

/// A box that is there.
struct Shown {
    node: Floating,
    place: Position,
    bounds: Bounds,
    /// Read from the page once.
    size: Option<(f64, f64)>,
    is_under_mouse: bool,
    _listeners: Vec<Listener>,
}

/// A box that is going.
struct Fading {
    _node: Floating,
    _timer: Timer,
    _listener: Listener,
}

#[derive(Default)]
pub(in crate::page) struct Telling {
    shown: Option<Shown>,
    fading: Option<Fading>,
    leaving: Option<Timer>,
}

impl Telling {
    pub(in crate::page) fn is_shown(&self) -> bool {
        self.shown.is_some()
    }
}

/// Whether a change of typed text has something in it. The browser tells of some that have nothing.
fn changes_text(event: &PageEvent) -> bool {
    let read = |name: &str| js_sys::Reflect::get(event, &name.into()).unwrap_or(JsValue::UNDEFINED);
    let has_text = read("text")
        .as_string()
        .is_some_and(|text| !text.is_empty());
    has_text || read("updateRangeStart") != read("updateRangeEnd")
}

/// Whether a key would type something: one letter, or a new line.
fn types(event: &KeyboardEvent) -> bool {
    let key = event.key();
    let is_letter = key.chars().count() == 1 || key == "Enter";
    is_letter && !event.ctrl_key() && !event.meta_key() && !event.default_prevented()
}

impl SideView {
    /// Where a box beside a place stands, or nothing while the row of the place is not in view.
    pub(in crate::page) fn place_box(
        &self,
        place: Position,
        size: (f64, f64),
        wants_below: bool,
    ) -> Result<Option<crate::view::notices::message::Placed>, Error> {
        let pane = &self.pane;
        let place = pane.rows().to_rows(pane.text(), place, BreakSide::Right);
        let visible = pane.visible();
        // A row in view can be measured.
        let is_visible = (visible.first..=visible.last).contains(&place.line);
        let measured = is_visible
            .then(|| self.reader().pieces(place.line, place.column, place.column))
            .flatten();
        let left = measured.and_then(|measured| Some(measured.pieces.first()?.left.round()));
        let Some(left) = left else {
            return Ok(None);
        };
        let rect = self.editor.element.get_bounding_client_rect();
        let editor = Area {
            left: rect.left(),
            top: rect.top(),
            width: rect.width(),
            height: rect.height(),
        };
        let row = Area {
            left: left - float(pane.across().position()) + float(pane.sizes().margin),
            top: as_float(pane.layout().top(place.line)) - float(pane.down().position()),
            width: 0.0,
            height: as_float(ROW_HEIGHT),
        };
        Ok(Some(place_box(
            window_size()?,
            editor,
            row,
            size,
            wants_below,
        )))
    }
}

impl State {
    /// Hears of all that would change a text.
    pub(in crate::page) fn listen_to_typing(&mut self) -> Result<(), Error> {
        let has_edit_context = js_sys::Reflect::has(window()?.as_ref(), &"EditContext".into())?;
        for side in BOTH {
            let input = self.side(side).input.element.clone();
            if has_edit_context {
                let context = EditContext::new()?;
                js_sys::Reflect::set(&input, &"editContext".into(), &context)?;
                self.hear(
                    &context,
                    "textupdate",
                    Order::Usual,
                    move |state, event: &PageEvent| {
                        if changes_text(event) {
                            state.refuse_edit(side)?;
                        }
                        Ok(())
                    },
                );
                for name in ["compositionstart", "compositionend"] {
                    self.hear(&context, name, Order::Usual, move |state, _: &PageEvent| {
                        state.refuse_edit(side)
                    });
                }
                self.hear(
                    &input,
                    "beforeinput",
                    Order::Usual,
                    move |state, event: &PageEvent| {
                        let kind = js_sys::Reflect::get(event, &"inputType".into())?;
                        if matches!(
                            kind.as_string().as_deref(),
                            Some("insertParagraph" | "insertLineBreak")
                        ) {
                            state.refuse_edit(side)?;
                        }
                        Ok(())
                    },
                );
            } else {
                // The original only ever ran where there is one. The keys say nearly the same.
                self.hear(
                    &input,
                    "keydown",
                    Order::Usual,
                    move |state, event: &KeyboardEvent| {
                        if types(event) {
                            // A space would scroll the page, which it does not where it is typed.
                            event.prevent_default();
                            state.refuse_edit(side)?;
                        }
                        Ok(())
                    },
                );
            }
        }
        // Without a selection of its own the browser sends a paste to the page, as it does a copy.
        let page = document()?;
        self.hear(
            &page,
            "paste",
            Order::First,
            |state, event: &ClipboardEvent| state.refuse_paste(event),
        );
        Ok(())
    }

    fn refuse_paste(&mut self, event: &ClipboardEvent) -> Result<(), Error> {
        let Some(side) = BOTH
            .into_iter()
            .find(|side| self.sides[at(*side)].is_focused)
        else {
            return Ok(());
        };
        event.prevent_default();
        let pasted = event
            .clipboard_data()
            .and_then(|data| data.get_data("text/plain").ok());
        if pasted.is_some_and(|pasted| !pasted.is_empty()) {
            self.refuse_edit(side)?;
        }
        Ok(())
    }

    /// Says that the text cannot be changed, beside the cursor.
    pub(in crate::page) fn refuse_edit(&mut self, side: Side) -> Result<(), Error> {
        tell(Urgency::Alert, READ_ONLY)?;
        self.telling[at(side)] = Telling::default();
        let view = self.side(side);
        let place = view.pane.selection().cursor;
        let row = view.pane.cursor_in_rows();
        view.reveal(
            Range::new(row, row),
            Reveal::CenterIfOutside,
            Room::Usual,
            false,
        );
        let mut node = Node::new("div", &format!("{CLASS} fadeIn"))?;
        node.attribute("widgetId", "messageoverlay")?;
        node.attribute("monaco-visible-content-widget", "true")?;
        node.styles(&[
            ("margin-left", "-6px"),
            ("position", "fixed"),
            ("display", "block"),
            ("visibility", "hidden"),
        ]);
        node.pixels("max-width", window_size()?.0);
        node.element.set_inner_html(&markup());
        view.editor.add(&node)?;
        let listeners = [("mouseenter", true), ("mouseleave", false)].map(|(name, is_there)| {
            let itself = Weak::clone(&self.itself);
            Listener::on(&node.element, name, Order::First, move |_: &MouseEvent| {
                act(&itself, move |state| {
                    if let Some(shown) = &mut state.telling[at(side)].shown {
                        shown.is_under_mouse = is_there;
                    }
                    Ok(())
                });
            })
        });
        self.telling[at(side)].shown = Some(Shown {
            node: Floating(node),
            place,
            bounds: Bounds::new(place.line),
            size: None,
            is_under_mouse: false,
            _listeners: listeners.into(),
        });
        self.wants_frame = true;
        Ok(())
    }

    /// Lets the box fade away.
    pub(in crate::page) fn close_message(&mut self, side: Side) -> Result<(), Error> {
        let telling = &mut self.telling[at(side)];
        telling.leaving = None;
        let Some(shown) = telling.shown.take() else {
            return Ok(());
        };
        shown.node.0.element.class_list().add_1("fadeOut")?;
        let ends = || {
            let itself = Weak::clone(&self.itself);
            move || {
                act(&itself, move |state| {
                    state.telling[at(side)].fading = None;
                    Ok(())
                });
            }
        };
        let (timed, faded) = (ends(), ends());
        let listener = Listener::on(
            &shown.node.0.element,
            "animationend",
            Order::Usual,
            move |_: &PageEvent| faded(),
        );
        self.telling[at(side)].fading = Some(Fading {
            _node: shown.node,
            _timer: Timer::after(FADED, timed)?,
            _listener: listener,
        });
        Ok(())
    }

    /// Hears that the focus left a text. It can have gone into the box.
    pub(in crate::page) fn message_loses_focus(&mut self, side: Side) -> Result<(), Error> {
        if !self.telling[at(side)].is_shown() {
            return Ok(());
        }
        let itself = Weak::clone(&self.itself);
        self.telling[at(side)].leaving = Some(Timer::after(0, move || {
            act(&itself, move |state| {
                state.telling[at(side)].leaving = None;
                let active: Option<Element> = document()?.active_element();
                let active = active.as_ref().map(JsCast::unchecked_ref);
                let stays =
                    |shown: &Shown| shown.is_under_mouse || shown.node.0.element.contains(active);
                if state.telling[at(side)].shown.as_ref().is_some_and(stays) {
                    return Ok(());
                }
                state.close_message(side)
            });
        })?);
        Ok(())
    }

    /// Hears that the pointer moved over a text.
    pub(in crate::page) fn message_sees_mouse(
        &mut self,
        side: Side,
        target: &Target,
    ) -> Result<(), Error> {
        if self.is_selecting() {
            return Ok(());
        }
        let place = target
            .place()
            .map(|place| self.sides[at(side)].place_in_text(place));
        let shown = self.telling[at(side)].shown.as_mut();
        if let (Some(place), Some(shown)) = (place, shown)
            && !shown.bounds.holds(place)
        {
            return self.close_message(side);
        }
        Ok(())
    }

    /// Puts the box where its row is now.
    pub(in crate::page) fn place_message(&mut self, side: Side) -> Result<(), Error> {
        let Some(shown) = &mut self.telling[at(side)].shown else {
            return Ok(());
        };
        let node = &mut shown.node.0;
        let size = *shown.size.get_or_insert_with(|| {
            let rect = node.element.get_bounding_client_rect();
            (rect.width().round(), rect.height().round())
        });
        let Some(placed) = self.sides[at(side)].place_box(shown.place, size, false)? else {
            node.style("visibility", "hidden");
            return Ok(());
        };
        node.pixels("left", placed.left);
        node.pixels("top", placed.top);
        node.style("visibility", "inherit");
        let below = if placed.is_below { " below" } else { "" };
        node.class(&format!("{CLASS} fadeIn{below}"));
        Ok(())
    }
}
