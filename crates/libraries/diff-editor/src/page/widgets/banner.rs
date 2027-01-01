//! The bar above a text, in the page. Parts of `bannerController.js` and `link.js`.

use std::rc::Weak;

use web_sys::{KeyboardEvent, MouseEvent};

use crate::page::Error;
use crate::page::diff::{Side, State, act, at};
use crate::page::dom::listen::{Listener, Order};
use crate::page::dom::node::Node;
use crate::page::input::mouse::{stop, target_of};
use crate::view::notices::banner::{Banner, CLASS, HEIGHT, Many};

#[derive(Default)]
pub(in crate::page) struct Bannering {
    pub banner: Banner,
    /// What is in the page, and of what it tells.
    drawn: Option<(Many, Node, Vec<Listener>)>,
}

impl Bannering {
    /// How much of the height of a text its bar takes.
    pub(in crate::page) fn height(&self) -> i64 {
        if self.banner.shown().is_some() {
            HEIGHT
        } else {
            0
        }
    }
}

/// The part of the bar an event is on.
fn is_on(event: &web_sys::Event, part: &str) -> bool {
    let found = target_of(event).and_then(|target| target.closest(part).ok().flatten());
    found.is_some()
}

impl State {
    /// Puts the bar there or takes it away, and gives the text the rest of the height.
    pub(in crate::page) fn show_banner(&mut self, side: Side) -> Result<(), Error> {
        if !self.draw_banner(side)? {
            return Ok(());
        }
        self.size_sides()?;
        self.check_selecting();
        Ok(())
    }

    /// The same without the height, for who sizes the texts next. Returns whether anything changed.
    pub(in crate::page) fn draw_banner(&mut self, side: Side) -> Result<bool, Error> {
        let bannering = &mut self.bannering[at(side)];
        let wanted = bannering.banner.shown();
        if bannering.drawn.as_ref().map(|(many, ..)| *many) == wanted {
            return Ok(false);
        }
        if let Some((_, node, _)) = bannering.drawn.take() {
            node.element.remove();
        }
        self.tip = None;
        let Some(many) = wanted else {
            return Ok(true);
        };
        let node = Node::new("div", CLASS)?;
        node.attribute("tabindex", "0")?;
        node.attribute("aria-label", many.message())?;
        node.element.set_inner_html(&many.markup());
        let outer = &self.sides[at(side)].outer;
        outer.element.prepend_with_node_1(&node.element)?;
        let itself = Weak::clone(&self.itself);
        // The cross has a name for a screen reader and, as with Monaco, no hint.
        let listeners = vec![
            Listener::on(
                &node.element,
                "click",
                Order::Usual,
                move |event: &MouseEvent| {
                    if is_on(event, ".action-item") {
                        stop(event);
                        act(&itself, move |state| {
                            state.bannering[at(side)].banner.close();
                            state.show_banner(side)
                        });
                    } else if is_on(event, ".monaco-link") {
                        // It changes a setting that no editor reads, so the bar stays and so do its characters. Kept.
                        stop(event);
                    }
                },
            ),
            Listener::on(
                &node.element,
                "keydown",
                Order::Usual,
                move |event: &KeyboardEvent| {
                    if is_on(event, ".monaco-link") && matches!(event.key().as_str(), "Enter" | " ")
                    {
                        stop(event);
                    }
                },
            ),
        ];
        self.bannering[at(side)].drawn = Some((many, node, listeners));
        Ok(true)
    }
}
