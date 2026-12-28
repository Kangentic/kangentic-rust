//! What all charts have in common: the room they take, the layers they draw in, their tooltip, and how they
//! hear the pointer and the keyboard.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `ResponsiveContainer.js`,
//! `RechartsWrapper.js`, `TooltipBoundingBox.js`, `CartesianAxis.js`, `CartesianGrid.js`. The elements and their
//! names are the original's, those with nothing in them too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::core::current_scope_id;
use dioxus::prelude::*;
use kangentic_page::effects::use_effect_on;
use kangentic_page::page::{self, ElementRef, Frame, Listener, SizeWatch, WebEvent};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use super::layout::Size;
use super::number::{text, text4};
use super::pointing::{ChartKey, Field, Pointing, Seen, Spot, tip_place};
use super::shapes::{Area, Point, square_bar};

/// Writes a value as text. Two are equal when one is a clone of the other, so keep it where it is made.
#[derive(Clone)]
pub struct Format(Rc<dyn Fn(f64) -> String>);

impl Format {
    pub fn new(write: impl Fn(f64) -> String + 'static) -> Self {
        Self(Rc::new(write))
    }

    #[must_use]
    pub fn write(&self, value: f64) -> String {
        (self.0)(value)
    }
}

impl PartialEq for Format {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Measures the width and height of a label.
pub type TextSize = Rc<dyn Fn(&str) -> (f64, f64)>;

/// What a chart starts with where no page can measure it. A test gives it with `use_context_provider`.
#[derive(Clone)]
pub struct ChartStart {
    pub size: Size,
    pub pointing: Pointing,
    /// The width and height of the tooltip.
    pub tip: Option<(f64, f64)>,
    pub text_size: TextSize,
}

fn use_chart_start() -> Option<ChartStart> {
    use_hook(try_consume_context::<ChartStart>)
}

/// The size of the element a chart fills.
#[derive(Clone)]
pub struct Room {
    size: Signal<Option<Size>>,
    element: ElementRef,
    watch: Rc<RefCell<Option<SizeWatch>>>,
}

pub fn use_room() -> Room {
    let start = use_chart_start();
    Room {
        size: use_signal(|| start.map(|start| start.size)),
        element: page::use_element_ref(),
        watch: use_hook(Rc::default),
    }
}

fn measure_room(element: &ElementRef, mut size: Signal<Option<Size>>) {
    let measured = element.get().map(|element| Size {
        width: f64::from(element.client_width()),
        height: f64::from(element.client_height()),
    });
    if *size.peek() != measured {
        size.set(measured);
    }
}

impl Room {
    /// Draws `chart` in an element as large as the one around it. There is no chart where there is no room.
    pub fn draw(&self, chart: impl FnOnce(Size) -> Element) -> Element {
        let size = (self.size)().filter(|size| size.width > 0.0 && size.height > 0.0);
        let chart = size.map(chart);
        let room = self.clone();
        rsx! {
            div {
                class: "recharts-responsive-container",
                style: "width: 100%; height: 100%; min-width: 0px;",
                onmounted: move |event| {
                    room.element.keep(&event);
                    measure_room(&room.element, room.size);
                    let (element, size) = (room.element.clone(), room.size);
                    let watch = SizeWatch::new(move || measure_room(&element, size));
                    if let (Some(watch), Some(element)) = (&watch, room.element.get()) {
                        watch.watch(&element);
                    }
                    *room.watch.borrow_mut() = watch;
                },
                div { style: "width: 0px; height: 0px; overflow: visible;", {chart} }
            }
        }
    }
}

/// How the browser would draw a label of an axis. It measures each text once.
#[derive(Clone)]
pub struct TextSizes {
    start: Option<ChartStart>,
    known: Rc<RefCell<HashMap<String, (f64, f64)>>>,
}

pub fn use_text_sizes() -> TextSizes {
    TextSizes {
        start: use_chart_start(),
        known: use_hook(Rc::default),
    }
}

impl TextSizes {
    fn of(&self, label: &str) -> (f64, f64) {
        if let Some(start) = &self.start {
            return (start.text_size)(label);
        }
        if let Some(size) = self.known.borrow().get(label) {
            return *size;
        }
        let size = measure_text(label).unwrap_or_default();
        self.known.borrow_mut().insert(label.to_owned(), size);
        size
    }

    #[must_use]
    pub fn width(&self, label: &str) -> f64 {
        self.of(label).0
    }

    #[must_use]
    pub fn height(&self, label: &str) -> f64 {
        self.of(label).1
    }
}

/// The one element all charts measure their labels in. It stays in the page.
const MEASURE_ID: &str = "recharts_measurement_span";

fn measure_text(label: &str) -> Option<(f64, f64)> {
    let document = page::document()?;
    let element = match document.get_element_by_id(MEASURE_ID) {
        Some(element) => element,
        None => {
            let element = document.create_element("span").ok()?;
            element.set_id(MEASURE_ID);
            let style = "position: absolute; top: -20000px; left: 0; padding: 0; margin: 0; border: none; \
                 white-space: pre; font-size: 11px;";
            element.set_attribute("aria-hidden", "true").ok()?;
            element.set_attribute("style", style).ok()?;
            document.body()?.append_child(&element).ok()?;
            element
        }
    };
    element.set_text_content(Some(label));
    let area = element.get_bounding_client_rect();
    Some((area.width(), area.height()))
}

/// What waits for the next frame.
type Waiting = Rc<RefCell<Option<Frame>>>;

fn call_off(waiting: &Waiting) {
    let ended = waiting.borrow_mut().take();
    drop(ended);
}

/// The width and height of the tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct TipSize {
    /// The last one measured. It is nothing while the tooltip is empty.
    measured: (f64, f64),
    /// The last one with something in it. The tooltip is placed by it.
    filled: Option<(f64, f64)>,
}

impl TipSize {
    /// Lets a change of a pixel be.
    fn then(self, measured: (f64, f64)) -> Self {
        let is_other = |one: f64, other: f64| (one - other).abs() > 1.0;
        if !is_other(self.measured.0, measured.0) && !is_other(self.measured.1, measured.1) {
            return self;
        }
        let has_size = measured.0 > 0.0 && measured.1 > 0.0;
        Self {
            measured,
            filled: if has_size {
                Some(measured)
            } else {
                self.filled
            },
        }
    }
}

/// What a chart remembers of the pointer and the keyboard.
#[derive(Clone)]
pub struct Chart {
    /// Tells its elements from those of another chart.
    pub number: usize,
    pointing: Signal<Pointing>,
    tip_size: Signal<TipSize>,
    wrapper: ElementRef,
    /// The move of the mouse that waits for the next frame.
    mouse: Waiting,
    /// The one of a finger. Neither replaces the other.
    finger: Waiting,
    /// A finger tapped the chart. Its tooltip stays until something outside is touched.
    tap: Rc<RefCell<Vec<Listener>>>,
}

impl PartialEq for Chart {
    fn eq(&self, other: &Self) -> bool {
        self.pointing == other.pointing
    }
}

pub fn use_chart() -> Chart {
    let start = use_chart_start();
    let tip = start.as_ref().and_then(|start| start.tip);
    Chart {
        number: use_hook(|| current_scope_id().0),
        pointing: use_signal(|| start.map(|start| start.pointing).unwrap_or_default()),
        tip_size: use_signal(|| TipSize {
            measured: tip.unwrap_or_default(),
            filled: tip,
        }),
        wrapper: page::use_element_ref(),
        mouse: use_hook(Rc::default),
        finger: use_hook(Rc::default),
        tap: use_hook(Rc::default),
    }
}

impl Chart {
    /// What is pointed at in a chart of `count` buckets. Draws the component again when that changes.
    #[must_use]
    pub fn seen(&self, count: usize) -> Seen {
        self.pointing.read().seen(count)
    }

    pub fn point(&self, change: impl FnOnce(Pointing) -> Pointing) {
        let mut pointing = self.pointing;
        let before = *pointing.peek();
        let next = before.then(change);
        if next != before {
            pointing.set(next);
        }
    }

    /// Runs `call` before the next frame, in place of the one that waits there.
    fn at_next_frame(&self, place: &Waiting, call: impl FnOnce(&Self) + 'static) {
        call_off(place);
        let waiting = Rc::downgrade(place);
        // The frame is kept by the chart, so what it keeps of the chart must keep no frame.
        let chart = Self {
            mouse: Rc::default(),
            finger: Rc::default(),
            ..self.clone()
        };
        let frame = Frame::new(move || {
            if let Some(waiting) = waiting.upgrade() {
                call_off(&waiting);
            }
            call(&chart);
        });
        *place.borrow_mut() = frame;
    }

    /// A point of the page, from the chart's top left in whole pixels.
    fn point_in(&self, x: f64, y: f64) -> Option<Point> {
        let element = self.wrapper.get()?;
        let area = element.get_bounding_client_rect();
        let scale = |drawn: f64, size: i32| {
            if size > 0 {
                drawn / f64::from(size)
            } else {
                1.0
            }
        };
        let own: Option<&HtmlElement> = element.dyn_ref();
        let (width, height) = own.map_or((0, 0), |own| (own.offset_width(), own.offset_height()));
        let round = kangentic_shared_domain::js::round;
        Some(Point {
            x: round((x - area.left()) / scale(area.width(), width)),
            y: round((y - area.top()) / scale(area.height(), height)),
        })
    }

    fn leave(&self) {
        if self.tap.borrow().is_empty() {
            call_off(&self.mouse);
            self.point(Pointing::left);
        }
    }

    /// Keeps the tooltip of a tap, which the browser follows with a `mouseleave`.
    fn hold_tap(&self) {
        let Some(document) = page::document() else {
            return;
        };
        let listen = |name| {
            let (held, mouse) = (Rc::downgrade(&self.tap), Rc::downgrade(&self.mouse));
            let (pointing, wrapper) = (self.pointing, self.wrapper.clone());
            Listener::capture(&document, name, move |event| {
                if wrapper.contains(page::target_node(&event).as_ref()) {
                    return;
                }
                if let Some(held) = held.upgrade() {
                    let ended = held.take();
                    drop(ended);
                }
                if let Some(mouse) = mouse.upgrade() {
                    call_off(&mouse);
                }
                let mut pointing = pointing;
                let next = pointing.peek().then(Pointing::left);
                pointing.set(next);
            })
        };
        let listeners = vec![listen("pointerdown"), listen("pointermove")];
        let ended = self.tap.replace(listeners);
        drop(ended);
    }

    /// The pointer is on a part of a ring.
    pub fn enter(&self, spot: Spot) {
        self.point(|pointing| pointing.moved_to(Some(spot)));
    }

    /// The pointer left a part of a ring.
    pub fn exit(&self) {
        self.point(Pointing::left);
    }

    /// A part of a ring was clicked.
    pub fn click(&self, spot: Spot) {
        self.point(|pointing| pointing.clicked(Some(spot)));
    }
}

/// What the pointer can be on.
#[derive(Debug, Clone, PartialEq)]
pub enum Spots {
    /// The buckets of a chart with axes.
    Buckets(Field),
    /// The middle of each part of a ring. The parts themselves say when the pointer is on them.
    Parts(Vec<Point>),
}

impl Spots {
    fn count(&self) -> usize {
        match self {
            Self::Buckets(field) => field.buckets.len(),
            Self::Parts(parts) => parts.len(),
        }
    }

    fn at(&self, point: Point) -> Option<Spot> {
        match self {
            Self::Buckets(field) => field.at(point),
            Self::Parts(_) => None,
        }
    }

    fn by_keyboard(&self) -> Vec<Point> {
        match self {
            Self::Buckets(field) => field.by_keyboard(),
            Self::Parts(parts) => parts.clone(),
        }
    }
}

/// Gives what the tooltip says of a bucket or part, and draws it. Another one draws the open
/// tooltip again.
#[derive(Clone)]
pub struct Tips<Tip> {
    text_of: Rc<dyn Fn(usize) -> Tip>,
    draw: fn(Tip) -> Element,
}

impl<Tip> Tips<Tip> {
    /// The tooltip is measured again when `text_of` gives another value than before.
    pub fn new(text_of: impl Fn(usize) -> Tip + 'static, draw: fn(Tip) -> Element) -> Self {
        Self {
            text_of: Rc::new(text_of),
            draw,
        }
    }
}

impl<Tip> PartialEq for Tips<Tip> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.text_of, &other.text_of)
    }
}

/// The parts of a chart, by the layer they are in.
#[derive(Default)]
pub struct Layers {
    /// Layer -100.
    pub grid: Option<Element>,
    /// Before layer 100 and in none: a ring with nothing to share.
    pub loose: Option<Element>,
    /// Layer 100.
    pub shape: Option<Element>,
    /// Layer 200.
    pub bar_cursor: Option<Element>,
    /// Layer 300.
    pub bars: Option<Element>,
    /// Layer 500.
    pub axes: Option<Element>,
    /// Layer 600.
    pub dots: Option<Element>,
    /// Layer 1100.
    pub line_cursor: Option<Element>,
    /// Layer 1200.
    pub active_dot: Option<Element>,
    /// Layer 2000.
    pub labels: Option<Element>,
}

/// A chart in its room. `Tip` is what its tooltip says.
pub struct Stage<Tip> {
    pub size: Size,
    pub spots: Spots,
    /// The part the chart draws its values in.
    pub plot: Area,
    /// None for a chart with no tooltip.
    pub tips: Option<Tips<Tip>>,
    /// Gets the bucket a click opens.
    pub onclick: Option<EventHandler<usize>>,
    pub layers: Layers,
}

fn layer(depth: i32, inside: Option<Element>) -> Element {
    rsx! {
        g {
            class: "recharts-zIndex-layer_{depth}",
            style: "outline: none;",
            tabindex: "-1",
            {inside}
        }
    }
}

/// Whether the key was meant for the drawing itself, and not for a control in it.
fn is_on_surface(event: &web_sys::Event) -> bool {
    let target = event
        .target()
        .and_then(|target| target.dyn_into::<WebElement>().ok());
    target.is_some_and(|target| target.class_list().contains("recharts-surface"))
}

impl<Tip: Clone + PartialEq + 'static> Stage<Tip> {
    pub fn draw(self, chart: &Chart) -> Element {
        let Self {
            size,
            spots,
            plot,
            tips,
            onclick,
            layers,
        } = self;
        let is_ring = matches!(spots, Spots::Parts(_));
        let count = spots.count();
        let (width, height) = (text(size.width), text(size.height));
        let around = is_ring.then_some("50%");
        let spots = Rc::new(spots);

        let hover = {
            let (chart, spots) = (chart.clone(), Rc::clone(&spots));
            move |event: MouseEvent| {
                let at = event.client_coordinates();
                let point = chart.point_in(at.x, at.y).filter(|_| !is_ring);
                if let Some(point) = point {
                    let spots = Rc::clone(&spots);
                    chart.at_next_frame(&chart.mouse, move |chart| {
                        chart.point(|pointing| pointing.moved_to(spots.at(point)));
                    });
                }
            }
        };
        let touch = {
            let (chart, spots) = (chart.clone(), Rc::clone(&spots));
            move |event: TouchEvent| {
                let touches = event.touches();
                let Some(at) = touches.first().map(|touch| touch.client_coordinates()) else {
                    return;
                };
                let Some(point) = chart.point_in(at.x, at.y) else {
                    return;
                };
                let spots = Rc::clone(&spots);
                chart.at_next_frame(&chart.finger, move |chart| {
                    let spot = match &*spots {
                        Spots::Buckets(field) => field.at(point),
                        Spots::Parts(parts) => part_under(at.x, at.y).and_then(|index| {
                            let at = *parts.get(index)?;
                            Some(Spot { index, at })
                        }),
                    };
                    // A finger beside the plot leaves the tooltip where it is.
                    if spot.is_some() {
                        chart.point(|pointing| pointing.moved_to(spot));
                    }
                });
            }
        };
        let click = {
            let (chart, spots) = (chart.clone(), Rc::clone(&spots));
            move |event: MouseEvent| {
                let web = event.web();
                let pointer = web
                    .as_ref()
                    .and_then(|event| event.dyn_ref::<web_sys::PointerEvent>());
                if !is_ring && pointer.is_some_and(|event| event.pointer_type() == "touch") {
                    chart.hold_tap();
                }
                let at = event.client_coordinates();
                let spot = chart.point_in(at.x, at.y).and_then(|point| spots.at(point));
                chart.point(|pointing| pointing.clicked(spot));
                if let Some(onclick) = onclick {
                    // The original asks which bucket is shown, and reads none as 0. So a click beside the plot
                    // opens the first bucket.
                    let shown = chart.pointing.peek().seen(count).index;
                    onclick.call(shown.unwrap_or(0));
                }
            }
        };
        let keydown = {
            let (chart, spots) = (chart.clone(), Rc::clone(&spots));
            move |event: KeyboardEvent| {
                let held = event.modifiers();
                if held.alt() || held.ctrl() || held.meta() {
                    return;
                }
                let Some(key) = ChartKey::from_name(&event.key().to_string()) else {
                    return;
                };
                if event.web().is_some_and(|event| is_on_surface(&event)) {
                    event.prevent_default();
                }
                chart.point(|pointing| pointing.pressed(key, &spots.by_keyboard()));
            }
        };
        rsx! {
            div {
                class: "recharts-wrapper",
                style: "position: relative; cursor: default; width: {width}px; height: {height}px;",
                "width": "{width}",
                "height": "{height}",
                onmounted: {
                    let chart = chart.clone();
                    move |event| chart.wrapper.keep(&event)
                },
                onmouseenter: hover.clone(),
                onmousemove: hover,
                onmouseleave: {
                    let chart = chart.clone();
                    move |_| chart.leave()
                },
                ontouchmove: touch,
                onclick: click,
                onfocusin: {
                    let (chart, spots) = (chart.clone(), Rc::clone(&spots));
                    move |_| chart.point(|pointing| pointing.focused(&spots.by_keyboard()))
                },
                onfocusout: {
                    let chart = chart.clone();
                    move |_| chart.point(Pointing::blurred)
                },
                onkeydown: keydown,
                if let Some(tips) = tips {
                    TipBox {
                        chart: chart.clone(),
                        tips,
                        count,
                        room: if is_ring {
                            Area { width: size.width, height: size.height, ..Area::default() }
                        } else {
                            plot
                        },
                    }
                }
                svg {
                    class: "recharts-surface",
                    style: "width: 100%; height: 100%; display: block;",
                    role: "application",
                    tabindex: "0",
                    width: "{width}",
                    height: "{height}",
                    view_box: "0 0 {width} {height}",
                    "cx": around,
                    "cy": around,
                    title {}
                    desc {}
                    {layer(-100, layers.grid)}
                    {layer(-50, None)}
                    defs {
                        clipPath { id: "recharts{chart.number}-clip",
                            rect {
                                x: text(plot.x),
                                y: text(plot.y),
                                width: text(plot.width),
                                height: text(plot.height),
                            }
                        }
                    }
                    {layers.loose}
                    {layer(100, layers.shape)}
                    {layer(200, layers.bar_cursor)}
                    {layer(300, layers.bars)}
                    {layer(400, None)}
                    {layer(500, layers.axes)}
                    {layer(600, layers.dots)}
                    {layer(1000, None)}
                    {layer(1100, layers.line_cursor)}
                    {layer(1200, layers.active_dot)}
                    {layer(1900, None)}
                    {layer(2000, layers.labels)}
                }
            }
        }
    }
}

/// The part of a ring at a point of the page.
fn part_under(x: f64, y: f64) -> Option<usize> {
    #[expect(clippy::cast_possible_truncation, reason = "a place on a screen")]
    let element = page::document()?.element_from_point(x as f32, y as f32)?;
    element
        .get_attribute("data-recharts-item-index")?
        .parse()
        .ok()
}

/// The box a tooltip stands in. It is in the page all the time, so that it can be measured.
#[component]
fn TipBox<Tip: Clone + PartialEq + 'static>(
    chart: Chart,
    tips: Tips<Tip>,
    count: usize,
    room: Area,
) -> Element {
    let element = page::use_element_ref();
    let watch = use_hook(|| Rc::new(RefCell::new(None::<SizeWatch>)));
    let escaped = chart.clone();
    page::use_document_bubble(true, "keydown", move |event| {
        if page::is_key(&event, "Escape") {
            escaped.point(Pointing::escaped);
        }
    });

    let seen = chart.seen(count);
    let is_shown = seen.index.is_some() && !seen.is_dismissed;
    let place = seen
        .at
        .zip((chart.tip_size)().filled)
        .map(|(at, (width, height))| {
            let place = Point {
                x: tip_place(at.x, width, room.x, room.width),
                y: tip_place(at.y, height, room.y, room.height),
            };
            (at, place)
        });
    let class = match place {
        None => "recharts-tooltip-wrapper",
        Some((at, place)) => match (place.x >= at.x, place.y >= at.y) {
            (true, true) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-right recharts-tooltip-wrapper-bottom"
            }
            (true, false) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-right recharts-tooltip-wrapper-top"
            }
            (false, true) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-left recharts-tooltip-wrapper-bottom"
            }
            (false, false) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-left recharts-tooltip-wrapper-top"
            }
        },
    };
    let visibility = if is_shown { "visible" } else { "hidden" };
    // An attribute of its own, because dioxus keeps what a changed `style` leaves out.
    let transform =
        place.map(|(_, place)| format!("translate({}px, {}px)", text(place.x), text(place.y)));
    let tip = seen.index.map(|index| (tips.text_of)(index));
    let tip_size = chart.tip_size;
    // Another text is measured at once. The watch below tells only before the next picture.
    use_effect_on(tip.clone(), {
        let element = element.clone();
        move |_| measure_tip(&element, tip_size)
    });
    rsx! {
        div {
            class,
            style: "visibility: {visibility}; pointer-events: none; position: absolute; top: 0px; left: 0px; z-index: 10;",
            transform,
            "xmlns": "http://www.w3.org/1999/xhtml",
            tabindex: "-1",
            onmounted: move |event| {
                element.keep(&event);
                let measured = element.clone();
                let observer = SizeWatch::new(move || measure_tip(&measured, tip_size));
                if let (Some(observer), Some(element)) = (&observer, element.get()) {
                    observer.watch(&element);
                }
                *watch.borrow_mut() = observer;
            },
            {tip.map(tips.draw)}
        }
    }
}

fn measure_tip(element: &ElementRef, mut size: Signal<TipSize>) {
    let Some(measured) = element.get().and_then(|element| layout_size(&element)) else {
        return;
    };
    let before = *size.peek();
    let next = before.then(measured);
    if next != before {
        size.set(next);
    }
}

/// How large the element is laid out, to a part of a pixel. A window that is drawn smaller does not change it.
fn layout_size(element: &WebElement) -> Option<(f64, f64)> {
    let style = page::window()?.get_computed_style(element).ok()??;
    let value = |name| style.get_property_value(name).unwrap_or_default();
    let pixels = |name| value(name).strip_suffix("px")?.parse::<f64>().ok();
    if let (Some(width), Some(height)) = (pixels("width"), pixels("height"))
        && element.get_client_rects().length() > 0
    {
        if value("box-sizing") == "border-box" {
            return Some((width, height));
        }
        let around = |names: [&'static str; 4]| names.into_iter().filter_map(pixels).sum::<f64>();
        return Some((
            width
                + around([
                    "padding-left",
                    "padding-right",
                    "border-left-width",
                    "border-right-width",
                ]),
            height
                + around([
                    "padding-top",
                    "padding-bottom",
                    "border-top-width",
                    "border-bottom-width",
                ]),
        ));
    }
    let own: &HtmlElement = element.dyn_ref()?;
    Some((
        f64::from(own.offset_width()),
        f64::from(own.offset_height()),
    ))
}

/// The lines behind a chart with axes, at these heights.
pub fn grid(plot: Area, lines: &[f64], stroke: &'static str) -> Element {
    rsx! {
        g { class: "recharts-cartesian-grid",
            g { class: "recharts-cartesian-grid-horizontal",
                for (index, y) in lines.iter().enumerate() {
                    line {
                        key: "{index}",
                        stroke,
                        stroke_width: "1",
                        fill: "none",
                        x: text(plot.x),
                        y: text(plot.y),
                        width: text(plot.width),
                        height: text(plot.height),
                        x1: text(plot.x),
                        y1: text(*y),
                        x2: text(plot.right()),
                        y2: text(*y),
                    }
                }
            }
        }
    }
}

/// One element with nothing in it for each label that shows: the charts have no marks at their axes.
fn marks(class: &'static str, count: usize) -> Option<Element> {
    (count > 0).then(|| {
        rsx! {
            g { class,
                for index in 0..count {
                    g { key: "{index}", class: "recharts-layer recharts-cartesian-axis-tick" }
                }
            }
        }
    })
}

/// The line under the chart, and the marks of both axes.
pub fn axes(plot: Area, x_count: usize, y_count: usize, stroke: &'static str) -> Element {
    let ground = text(plot.bottom());
    rsx! {
        g { class: "recharts-layer recharts-cartesian-axis recharts-xAxis xAxis",
            line {
                class: "recharts-cartesian-axis-line",
                "angle": "0",
                "orientation": "bottom",
                height: "30",
                x: text(plot.x),
                y: "{ground}",
                width: text(plot.width),
                stroke,
                fill: "none",
                x1: text(plot.x),
                y1: "{ground}",
                x2: text(plot.right()),
                y2: "{ground}",
            }
            g { class: "recharts-cartesian-axis-ticks recharts-xAxis-ticks",
                {marks("recharts-cartesian-axis-tick-lines recharts-xAxis-tick-lines", x_count)}
            }
        }
        g { class: "recharts-layer recharts-cartesian-axis recharts-yAxis yAxis",
            g { class: "recharts-cartesian-axis-ticks recharts-yAxis-ticks",
                {marks("recharts-cartesian-axis-tick-lines recharts-yAxis-tick-lines", y_count)}
            }
        }
    }
}

/// A label and where it stands on its axis.
pub type Label = (f64, String);

/// The labels of both axes.
pub fn labels(
    plot: Area,
    x_labels: Vec<Label>,
    y_labels: Vec<Label>,
    fill: &'static str,
) -> Element {
    let under = text(plot.bottom() + 8.0);
    rsx! {
        if !x_labels.is_empty() {
            g { class: "recharts-cartesian-axis-tick-labels recharts-xAxis-tick-labels",
                for (index, (at, label)) in x_labels.into_iter().enumerate() {
                    g { key: "{index}", class: "recharts-layer recharts-cartesian-axis-tick-label",
                        text {
                            class: "recharts-text recharts-cartesian-axis-tick-value",
                            style: "fill: {fill};",
                            "orientation": "bottom",
                            width: text(plot.width),
                            height: "30",
                            stroke: "none",
                            fill,
                            font_size: "11",
                            x: text(at),
                            y: "{under}",
                            text_anchor: "middle",
                            tspan { x: text(at), dy: "0.71em", "{label}" }
                        }
                    }
                }
            }
        }
        if !y_labels.is_empty() {
            g { class: "recharts-cartesian-axis-tick-labels recharts-yAxis-tick-labels",
                for (index, (at, label)) in y_labels.into_iter().enumerate() {
                    g { key: "{index}", class: "recharts-layer recharts-cartesian-axis-tick-label",
                        text {
                            class: "recharts-text recharts-cartesian-axis-tick-value",
                            style: "fill: {fill};",
                            "orientation": "left",
                            width: "52",
                            height: text(plot.height),
                            stroke: "none",
                            fill,
                            font_size: "11",
                            x: "44",
                            y: text(at),
                            text_anchor: "end",
                            tspan { x: "44", dy: "0.355em", "{label}" }
                        }
                    }
                }
            }
        }
    }
}

/// The light behind the bar that is pointed at.
#[component]
pub fn BarCursor(chart: Chart, field: Field, band: f64, fill: &'static str) -> Element {
    let seen = chart.seen(field.buckets.len());
    let Some(at) = seen.at.filter(|_| seen.index.is_some()) else {
        return rsx! {};
    };
    let area = Area {
        x: at.x - band / 2.0,
        y: field.plot.y + 0.5,
        width: band,
        height: field.plot.height - 1.0,
    };
    rsx! {
        path {
            class: "recharts-rectangle recharts-tooltip-cursor",
            fill,
            fill_opacity: "0.35",
            stroke: "#ccc",
            pointer_events: "none",
            "width": text4(area.width),
            "height": text4(area.height),
            "x": text4(area.x),
            "y": text4(area.y),
            "radius": "0",
            d: square_bar(area),
        }
    }
}

/// The line through the point that is pointed at.
#[component]
pub fn LineCursor(chart: Chart, field: Field, stroke: &'static str) -> Element {
    let seen = chart.seen(field.buckets.len());
    let Some(at) = seen.at.filter(|_| seen.index.is_some()) else {
        return rsx! {};
    };
    let plot = field.plot;
    let ends = [plot.y, plot.bottom()].map(|y| Point { x: at.x, y });
    rsx! {
        path {
            class: "recharts-curve recharts-tooltip-cursor",
            stroke,
            stroke_width: "1",
            fill: "#ccc",
            pointer_events: "none",
            "width": text(plot.width),
            "height": text(plot.height),
            d: super::shapes::line(&ends),
        }
    }
}
