//! The hint of a button in the find widget, and what is placed under its field. Parts of `hoverService.js`,
//! `hoverWidget.js` and `contextview.js`.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, MouseEvent};

use crate::page::diff::{Side, State, act, at};
use crate::page::dom::listen::{Listener, Order};
use crate::page::dom::node::Node;
use crate::page::dom::timer::Timer;
use crate::page::input::hover::window_size;
use crate::page::{Error, document, window};

/// Until it goes once the pointer left its button, in milliseconds.
const LEAVE_WAIT: i32 = 200;
/// The size of the arrow that points at the button.
const ARROW: f64 = 3.0;
const BORDERS: f64 = 2.0;
/// How far to the right of the mouse one without an arrow stands.
const BESIDE_MOUSE: f64 = 10.0;

/// Hints that belong together. After one of them the next comes at once, without fading in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::page) enum Group {
    /// The ways to search, in the field.
    Ways,
    /// The same ways in the small widget.
    SmallWays,
    /// The buttons beside the field.
    Buttons,
}

pub(in crate::page) struct Tip {
    side: Side,
    target: Element,
    text: String,
    /// None for one beside the mouse, which has no arrow.
    group: Option<Group>,
    /// Where the mouse came in.
    across: f64,
    /// None until it is shown.
    view: Option<HtmlElement>,
    coming: Option<Timer>,
    leaving: Option<Timer>,
    _listeners: [Listener; 3],
}

impl Drop for Tip {
    fn drop(&mut self) {
        if let Some(view) = &self.view {
            view.remove();
        }
    }
}

/// Makes the element for something that lies over a text. It goes in the outer element of that text.
pub(in crate::page) fn context_view(class: &str, layer: &str) -> Result<Node, Error> {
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
pub(in crate::page) fn on_pixels(place: f64, end: Option<f64>) -> Result<f64, Error> {
    let ratio = window()?.device_pixel_ratio();
    let whole = |place: f64| (place * ratio + 0.5).floor() / ratio;
    Ok(end.map_or_else(|| whole(place), |end| whole(end) - whole(end - place)))
}

impl State {
    /// Listens for the mouse on an element for as long as the listeners are kept, and shows its hint. One without a
    /// group stands beside the mouse and has no arrow.
    pub(in crate::page) fn listen_for_tip(
        &self,
        side: Side,
        target: &Element,
        group: Option<Group>,
        text: impl Fn(&Element) -> String + 'static,
    ) -> [Listener; 2] {
        let own = target.clone();
        let over = self.listener_on(
            target,
            "mouseover",
            Order::Usual,
            move |state, event: &MouseEvent| {
                state.see_tip_target(side, &own, text(&own), group, f64::from(event.client_x()))
            },
        );
        let own = target.clone();
        let left = self.listener_on(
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
        );
        [over, left]
    }

    /// Brings the hint of what the mouse is on: at once after one of its group, and else when the page has done the rest.
    /// Until then a press reaches the button, also where the hint will cover it.
    fn see_tip_target(
        &mut self,
        side: Side,
        target: &Element,
        text: String,
        group: Option<Group>,
        across: f64,
    ) -> Result<(), Error> {
        if let Some(tip) = self.tip.as_mut().filter(|tip| tip.text == text) {
            if tip.target == *target {
                tip.leaving = None;
            }
            return Ok(());
        }
        let shown = self.tip.as_ref().filter(|tip| tip.view.is_some());
        let follows_other = group.is_some() && shown.is_some_and(|tip| tip.group == group);
        self.tip = None;
        self.tip = Some(Tip {
            side,
            target: target.clone(),
            text,
            group,
            across,
            view: None,
            coming: None,
            leaving: None,
            _listeners: self.listen_for_tip_end(target)?,
        });
        if follows_other {
            return self.show_tip("");
        }
        let itself = Weak::clone(&self.itself);
        let coming = Timer::after(0, move || act(&itself, |state| state.show_tip(" fade-in")))?;
        if let Some(tip) = &mut self.tip {
            tip.coming = Some(coming);
        }
        Ok(())
    }

    fn show_tip(&mut self, fades: &str) -> Result<(), Error> {
        // Its timer goes with it, so there is one whenever this is called.
        let tip = self.tip.as_mut().ok_or(Error::Missing("hint"))?;
        let target = &tip.target;
        let across = tip.group.is_none().then_some(tip.across);
        let mut view = context_view("top left", "2576")?;
        let mut frame = Node::new("div", "workbench-hover-container")?;
        let arrow = across
            .is_none()
            .then(|| Node::new("div", "workbench-hover-pointer"));
        let mut arrow = arrow.transpose()?;
        let with_arrow = if arrow.is_some() { " with-pointer" } else { "" };
        let class = format!("monaco-hover{fades} workbench-hover compact{with_arrow}");
        let mut hover = Node::new("div", &class)?;
        hover.attribute("tabindex", "0")?;
        hover.attribute("role", "tooltip")?;
        let mut area = Node::new("div", "monaco-scrollable-element ")?;
        area.attribute("role", "presentation")?;
        area.styles(&[("position", "relative"), ("overflow", "hidden")]);
        let mut content = Node::new("div", "monaco-hover-content")?;
        content.style("overflow", "hidden");
        let row = Node::new("div", "hover-row markdown-hover")?;
        let mut words = Node::new("div", "hover-contents")?;
        words.element.set_text_content(Some(&tip.text));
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
        let outer = &self.sides[at(tip.side)].outer;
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
        tip.view = Some(view.element);
        Ok(())
    }

    fn listen_for_tip_end(&self, target: &Element) -> Result<[Listener; 3], Error> {
        let end = || {
            let itself = Weak::clone(&self.itself);
            move |pressed: Option<Element>| {
                act(&itself, |state| {
                    let view = state.tip.as_ref().and_then(|tip| tip.view.as_ref());
                    let is_in_it =
                        pressed.is_some_and(|on| view.is_some_and(|view| view.contains(Some(&on))));
                    if !is_in_it {
                        state.tip = None;
                    }
                    Ok(())
                });
            }
        };
        let (pressed, clicked, left) = (end(), end(), end());
        let (page, window) = (document()?, window()?);
        Ok([
            Listener::on(
                &page,
                "mousedown",
                Order::Usual,
                move |event: &MouseEvent| {
                    pressed(
                        event
                            .target()
                            .and_then(|target| target.dyn_into::<Element>().ok()),
                    );
                },
            ),
            Listener::on(target, "click", Order::Usual, move |_: &MouseEvent| {
                clicked(None)
            }),
            Listener::on(&window, "blur", Order::Usual, move |_: &web_sys::Event| {
                left(None)
            }),
        ])
    }
}
