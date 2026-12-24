//! A scrollbar. A port of `abstractScrollbar.js` and `scrollbarVisibilityController.js`.
#![expect(
    dead_code,
    reason = "the mouse, the selection and find come next and use the rest"
)]

use web_sys::HtmlElement;

use super::Error;
use super::node::Node;
use super::timer::Timer;
use crate::view::pane::{ACROSS_BAR, DOWN_BAR};
use crate::view::scroll::{Axis, Bar, whole};

/// How far to the side of the bar the pointer may go before a drag goes back to where it started, on Windows.
const LEAVES_AT: f64 = 140.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Across,
    Down,
}

/// A slider that is being dragged.
struct Drag {
    bar: Bar,
    position: i64,
    /// Where the pointer was, along the bar and to its side.
    start: (f64, f64),
}

pub(super) struct BarView {
    pub node: Node,
    pub slider: Node,
    direction: Direction,
    bar: Option<Bar>,
    is_needed: bool,
    is_wanted: bool,
    is_shown: bool,
    showing: Option<Timer>,
    drag: Option<Drag>,
}

impl BarView {
    pub(super) fn new(direction: Direction) -> Result<Self, Error> {
        // The class comes from here alone, because a timer sets it too.
        let mut node = Node::silent("")?;
        node.element.set_class_name(class(direction, false));
        node.style("position", "absolute");
        let mut slider = Node::new("div", "slider")?;
        slider.styles(&[("position", "absolute"), ("top", "0px"), ("left", "0px")]);
        match direction {
            Direction::Across => {
                node.pixels("height", ACROSS_BAR);
                node.styles(&[("left", "0px"), ("bottom", "0px")]);
                slider.pixels("height", ACROSS_BAR);
            }
            Direction::Down => {
                node.pixels("width", DOWN_BAR);
                node.styles(&[("right", "0px"), ("top", "0px")]);
                slider.pixels("width", DOWN_BAR);
            }
        }
        slider.styles(&[("transform", "translate3d(0px, 0px, 0px)"), ("contain", "strict")]);
        node.add(&slider)?;
        Ok(Self {
            node,
            slider,
            direction,
            bar: None,
            is_needed: false,
            is_wanted: false,
            is_shown: false,
            showing: None,
            drag: None,
        })
    }

    /// Shows where the text is scrolled to.
    pub(super) fn draw(&mut self, axis: Axis) -> Result<(), Error> {
        let opposite = match self.direction {
            Direction::Across => DOWN_BAR,
            Direction::Down => 0,
        };
        let bar = Bar::new(axis, opposite);
        if self.bar == Some(bar) {
            return Ok(());
        }
        self.bar = Some(bar);
        let along = match self.direction {
            Direction::Across => "width",
            Direction::Down => "height",
        };
        self.node.pixels(along, bar.length);
        self.slider.pixels(along, bar.slider);
        let transform = match self.direction {
            Direction::Across => "left",
            Direction::Down => "top",
        };
        self.slider.pixels(transform, bar.slider_at);
        self.is_needed = bar.is_needed;
        self.update()
    }

    /// Whether it should be seen, when there is something to scroll.
    pub(super) fn want(&mut self, is_wanted: bool) -> Result<(), Error> {
        self.is_wanted = is_wanted;
        self.update()
    }

    fn update(&mut self) -> Result<(), Error> {
        let is_shown = self.is_needed && self.is_wanted;
        if is_shown == self.is_shown {
            return Ok(());
        }
        self.is_shown = is_shown;
        let element = self.node.element.clone();
        if is_shown {
            let class = class(self.direction, true);
            // It would not fade in when both classes came at once.
            self.showing = Some(Timer::after(0, move || element.set_class_name(class))?);
        } else {
            self.showing = None;
            let fades = if self.is_needed { " fade" } else { "" };
            element.set_class_name(&format!("{}{fades}", class(self.direction, false)));
        }
        Ok(())
    }

    fn along(&self, across: f64, down: f64) -> (f64, f64) {
        match self.direction {
            Direction::Across => (across, down),
            Direction::Down => (down, across),
        }
    }

    /// Where to scroll to for a press on the bar beside its slider. `across` and `down` count from its corner.
    pub(super) fn pressed_at(&self, across: f64, down: f64) -> Option<i64> {
        let bar = self.bar?;
        Some(bar.position_at(self.along(across, down).0))
    }

    /// Whether a height of the window is on the slider.
    pub(super) fn has_slider_at(&self, down: f64) -> bool {
        let top = self.node.element.get_bounding_client_rect().top();
        self.bar.is_some_and(|bar| {
            let start = top + bar.slider_at;
            (start..=start + bar.slider).contains(&down)
        })
    }

    pub(super) fn start_drag(&mut self, axis: Axis, across: f64, down: f64) {
        self.slider.class("slider active");
        self.drag = Some(Drag {
            bar: Bar::new(
                axis,
                if self.direction == Direction::Across {
                    DOWN_BAR
                } else {
                    0
                },
            ),
            position: axis.position(),
            start: self.along(across, down),
        });
    }

    /// Where to scroll to while the slider is dragged.
    pub(super) fn dragged_to(&self, across: f64, down: f64, is_windows: bool) -> Option<i64> {
        let drag = self.drag.as_ref()?;
        let (along, beside) = self.along(across, down);
        if is_windows && (beside - drag.start.1).abs() > LEAVES_AT {
            return Some(drag.position);
        }
        Some(drag.bar.position_after(along - drag.start.0))
    }

    pub(super) fn is_dragged(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn end_drag(&mut self) {
        self.drag = None;
        self.slider.class("slider");
    }

    pub(super) fn element(&self) -> &HtmlElement {
        &self.node.element
    }

    /// How long the slider is and where it is, for the marker beside both texts.
    pub(super) fn slider(&self) -> (i64, i64) {
        self.bar
            .map_or((0, 0), |bar| (whole(bar.slider_at), whole(bar.slider)))
    }
}

fn class(direction: Direction, is_shown: bool) -> &'static str {
    match (direction, is_shown) {
        (Direction::Across, true) => "visible scrollbar horizontal",
        (Direction::Across, false) => "invisible scrollbar horizontal",
        (Direction::Down, true) => "visible scrollbar vertical",
        (Direction::Down, false) => "invisible scrollbar vertical",
    }
}
