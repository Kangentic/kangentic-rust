//! The hint of a button in the find widget, and what is placed under its field. Parts of `hoverService.js`,
//! `hoverWidget.js` and `contextview.js`.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, MouseEvent};

use super::diff::{Side, State, act, at};
use super::hover::window_size;
use super::listen::{Listener, Order};
use super::node::Node;
use super::timer::Timer;
use super::{Error, document, window};

/// Until it goes once the pointer left its button, in milliseconds.
const LEAVE_WAIT: i32 = 200;
/// The size of the arrow that points at the button.
const ARROW: f64 = 3.0;
const BORDERS: f64 = 2.0;
/// How far to the right of the mouse one without an arrow stands.
const BESIDE_MOUSE: f64 = 10.0;

pub(super) struct Tip {
    target: Element,
    text: String,
    /// Whether it is one of a button of the widget. After one of those the next comes without fading in.
    is_of_button: bool,
    view: HtmlElement,
    leaving: Option<Timer>,
    _listeners: Vec<Listener>,
}

impl Drop for Tip {
    fn drop(&mut self) {
        self.view.remove();
    }
}

/// Makes the element for something that lies over a text. It goes in the outer element of that text.
pub(super) fn context_view(class: &str, layer: &str) -> Result<Node, Error> {
    let mut view = Node::new("div", &format!("context-view monaco-component {class}"))?;
    view.styles(&[
        ("top", "0px"),
        ("left", "0px"),
        ("z-index", layer),
        ("position", "absolute"),
        ("width", "initial"),
    ]);
    Ok(view)
}

/// The nearest place on whole pixels of the screen, where the edge at `end` of what is drawn has to be on one.
pub(super) fn on_pixels(place: f64, end: Option<f64>) -> Result<f64, Error> {
    let ratio = window()?.device_pixel_ratio();
    let whole = |place: f64| (place * ratio + 0.5).floor() / ratio;
    Ok(end.map_or_else(|| whole(place), |end| whole(end) - whole(end - place)))
}

impl State {
    /// Listens for the mouse on an element for as long as the listeners are kept, and shows its hint. One `at_mouse` has
    /// no arrow.
    pub(super) fn listen_for_tip(
        &self,
        side: Side,
        target: &Element,
        at_mouse: bool,
        text: impl Fn(&Element) -> String + 'static,
    ) -> Result<[Listener; 2], Error> {
        let own = target.clone();
        let over = self.listener(
            target,
            "mouseover",
            Order::Usual,
            move |state, event: &MouseEvent| {
                let across = at_mouse.then(|| f64::from(event.client_x()));
                state.show_tip(side, &own, text(&own), across)
            },
        )?;
        let own = target.clone();
        let left = self.listener(
            target,
            "mouseleave",
            Order::Usual,
            move |state, _: &MouseEvent| {
                let itself = Weak::clone(&state.itself);
                if let Some(tip) = state.tip.as_mut().filter(|tip| tip.target == own) {
                    tip.leaving = Some(Timer::after(LEAVE_WAIT, move || {
                        act(&itself, |state| {
                            state.tip = None;
                            Ok(())
                        });
                    })?);
                }
                Ok(())
            },
        )?;
        Ok([over, left])
    }

    fn show_tip(
        &mut self,
        side: Side,
        target: &Element,
        text: String,
        across: Option<f64>,
    ) -> Result<(), Error> {
        if let Some(tip) = self.tip.as_mut().filter(|tip| tip.text == text) {
            if tip.target == *target {
                tip.leaving = None;
            }
            return Ok(());
        }
        let is_of_button = across.is_none();
        let follows_other = self.tip.as_ref().is_some_and(|tip| tip.is_of_button) && is_of_button;
        let fades = if follows_other { "" } else { " fade-in" };
        self.tip = None;
        let mut view = context_view("top left", "2576")?;
        let mut frame = Node::new("div", "workbench-hover-container")?;
        let arrow = across
            .is_none()
            .then(|| Node::new("div", "workbench-hover-pointer"));
        let mut arrow = arrow.transpose()?;
        let with_arrow = if arrow.is_some() { " with-pointer" } else { "" };
        let mut hover = Node::new(
            "div",
            &format!("monaco-hover{fades} workbench-hover compact{with_arrow}"),
        )?;
        hover.attribute("tabindex", "0")?;
        hover.attribute("role", "tooltip")?;
        let mut area = Node::new("div", "monaco-scrollable-element ")?;
        area.attribute("role", "presentation")?;
        area.styles(&[("position", "relative"), ("overflow", "hidden")]);
        let mut content = Node::new("div", "monaco-hover-content")?;
        content.style("overflow", "hidden");
        let row = Node::new("div", "hover-row markdown-hover")?;
        let mut words = Node::new("div", "hover-contents")?;
        words.element.set_text_content(Some(&text));
        words.style("white-space", "pre-wrap");
        row.add(&words)?;
        content.add(&row)?;
        area.add(&content)?;
        hover.add(&area)?;
        if let Some(arrow) = &arrow {
            frame.add(arrow)?;
        }
        frame.add(&hover)?;
        view.add(&frame)?;
        let outer = &self.sides[at(side)].outer;
        outer.add(&view)?;

        let page_width = document()?
            .document_element()
            .map_or(0.0, |root| f64::from(root.client_width()));
        let highest = window_size()?.1 / 2.0;
        let rect = target.get_bounding_client_rect();
        let size = |pixels: i32| f64::from(pixels);
        let shift = if arrow.is_some() { ARROW } else { 0.0 };
        let height = size(hover.element.client_height()).min(highest);
        let is_below = rect.top() - height - shift < 0.0;
        let borders = size(hover.element.offset_height() - content.element.offset_height());
        hover.pixels("max-height", highest);
        content.pixels("max-height", (highest - borders).max(0.0));
        if arrow.is_some() {
            let (padding, margin) = if is_below {
                ("padding-top", "margin-top")
            } else {
                ("padding-bottom", "margin-bottom")
            };
            frame.pixels(padding, ARROW);
            frame.pixels(margin, -ARROW);
        }
        let width = size(hover.element.client_width());
        let center = rect.left() + rect.width() / 2.0;
        let mut left = across.map_or(center - width / 2.0, |across| across + BESIDE_MOUSE);
        if across.is_none() && left + width + BORDERS >= page_width {
            hover.class(&format!(
                "monaco-hover{fades} workbench-hover compact with-pointer right-aligned"
            ));
            left = (page_width - width - BORDERS - 2.0).max(0.0);
        }
        if left < 0.0 {
            left = rect.left() + 2.0;
        }
        if let Some(arrow) = &mut arrow {
            arrow.class(if is_below {
                "workbench-hover-pointer top"
            } else {
                "workbench-hover-pointer bottom"
            });
            let middle = width / 2.0 - ARROW;
            let is_on_target = (rect.left()..=rect.right()).contains(&(left + middle));
            arrow.pixels(
                "left",
                if is_on_target {
                    middle
                } else {
                    center - left - ARROW
                },
            );
        }
        let top = if is_below {
            view.class("context-view monaco-component bottom left");
            on_pixels(rect.bottom() + shift, None)?
        } else {
            let end = rect.top() - shift;
            on_pixels(end - size(view.element.offset_height()), Some(end))?
        };
        let own = outer.element.get_bounding_client_rect();
        view.pixels("top", top - own.top());
        view.pixels("left", on_pixels(left, None)? - own.left());
        let listeners = self.listen_for_tip_end(target, &hover.element)?;
        self.tip = Some(Tip {
            target: target.clone(),
            text,
            is_of_button,
            view: view.element,
            leaving: None,
            _listeners: listeners,
        });
        Ok(())
    }

    fn listen_for_tip_end(
        &self,
        target: &Element,
        hover: &HtmlElement,
    ) -> Result<Vec<Listener>, Error> {
        let end = || {
            let itself = Weak::clone(&self.itself);
            move || {
                act(&itself, |state| {
                    state.tip = None;
                    Ok(())
                });
            }
        };
        let (pressed, clicked, left) = (end(), end(), end());
        let hover = hover.clone();
        let (page, window) = (document()?, window()?);
        Ok(vec![
            Listener::new(
                &page,
                "mousedown",
                Order::Usual,
                move |event: &MouseEvent| {
                    let target = event
                        .target()
                        .and_then(|target| target.dyn_into::<Element>().ok());
                    if !hover.contains(target.as_deref()) {
                        pressed();
                    }
                },
            )?,
            Listener::new(target, "click", Order::Usual, move |_: &MouseEvent| {
                clicked()
            })?,
            Listener::new(&window, "blur", Order::Usual, move |_: &web_sys::Event| {
                left()
            })?,
        ])
    }
}
