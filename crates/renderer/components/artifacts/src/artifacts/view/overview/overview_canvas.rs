use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::queue_effect;
use dioxus::prelude::*;
use js_sys::{Array, Object, Reflect};
use kangentic_shared_content::artifacts::marks::moved_past_slop;
use kangentic_shared_content::artifacts::view_zoom::{
    GLIDE_MS, KEYBOARD_ZOOM_STEP, MIN_ZOOM, WheelTurn, wheel_pan, wheel_zoom, zoom_at,
};
use kangentic_shared_content::artifacts::viewer_protocol::{ViewerViewState, ViewerZoomKey};
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, ViewerFit};
use kangentic_ui_common::page::{self, ElementRef, Listener, SizeWatch, use_element_ref};
use kangentic_ui_hooks::input::InputEvent;
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{DomRect, HtmlElement, MouseEvent, PointerEvent, WheelEvent};

use super::canvas_dots::CANVAS_DOTS;
use super::overview_layout::{
    OVERVIEW_EDGE, OverviewLayout, OverviewSize, ZOOM_CONTROL_ROOM, fit_layout, full_size_layout,
    held_overview, room_under, shift_into_view,
};
use super::zoom_control::ZoomControl;
use crate::app::use_artifacts_app;
use crate::artifacts::view::agent::artifact_tool_choice::artifact_zoom_key;
use crate::artifacts::view::designer_sign::DesignerDots;
use crate::page_state::{is_key_taken, motion_reduced};

#[wasm_bindgen]
extern "C" {
    /// `Element.animate`, which `web-sys` offers only behind a build flag.
    type Animated;
    #[wasm_bindgen(method, js_name = animate)]
    fn play(this: &Animated, keyframes: &JsValue, options: &JsValue) -> Glide;

    type Glide;
    #[wasm_bindgen(method)]
    fn cancel(this: &Glide);
}

const GLIDE_EASING: &str = "cubic-bezier(0.33, 1, 0.68, 1)";

/// What the zoom control shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    zoom: f64,
    fitted: bool,
}

/// A press that may become a drag of the cards.
#[derive(Debug, Clone, Copy)]
struct Drag {
    pointer_id: i32,
    start: (f64, f64),
    at: (f64, f64),
    moving: bool,
}

/// The cards and where they are. It writes their place to the page itself, so a drag draws no component.
struct Canvas {
    surface: ElementRef,
    layer: ElementRef,
    place: Cell<ViewerViewState>,
    columns: Cell<usize>,
    fitted: Cell<bool>,
    glides: RefCell<Vec<Glide>>,
    drag: Cell<Option<Drag>>,
    /// The press moved the cards, so the click it ends in opens none.
    dragged: Cell<bool>,
    shown: Signal<Shown>,
}

fn place_at(x: f64, y: f64, zoom: f64) -> ViewerViewState {
    ViewerViewState {
        x: Number::new(x),
        y: Number::new(y),
        zoom: Number::new(zoom),
        fit: None,
    }
}

fn html(element: &ElementRef) -> Option<HtmlElement> {
    element.get()?.dyn_into().ok()
}

/// Where an event is in the window. On a scaled display a pointer is between two whole pixels, and `web-sys` reads
/// `clientX` as a whole number.
pub(crate) fn point(event: &MouseEvent) -> (f64, f64) {
    let read = |name: &str| {
        let value = Reflect::get(event, &name.into()).ok();
        value.and_then(|value| value.as_f64()).unwrap_or_default()
    };
    (read("clientX"), read("clientY"))
}

/// One keyframe with one property.
fn keyframe(property: &str, value: &str) -> JsValue {
    let frame = Object::new();
    // Fails only for a frozen object.
    let _ = Reflect::set(&frame, &property.into(), &value.into());
    frame.into()
}

fn glide_between(element: &web_sys::Element, property: &str, from: &str, to: &str) -> Glide {
    let frames = Array::of2(&keyframe(property, from), &keyframe(property, to));
    let options = Object::new();
    for (name, value) in [
        ("duration", GLIDE_MS.into()),
        ("easing", GLIDE_EASING.into()),
    ] {
        // Fails only for a frozen object.
        let _ = Reflect::set(&options, &JsValue::from(name), &value);
    }
    element.unchecked_ref::<Animated>().play(&frames, &options)
}

impl Canvas {
    /// The surface with its size, once it has one.
    fn sized_surface(&self) -> Option<(HtmlElement, OverviewSize)> {
        let surface = html(&self.surface)?;
        let size = OverviewSize {
            width: f64::from(surface.client_width()),
            height: f64::from(surface.client_height()),
        };
        (size.width != 0.0 && size.height != 0.0).then_some((surface, size))
    }

    fn held(&self, place: &ViewerViewState) -> Option<ViewerViewState> {
        let (_, view) = self.sized_surface()?;
        let layer = html(&self.layer)?;
        let cards = OverviewSize {
            width: f64::from(layer.offset_width()),
            height: f64::from(layer.offset_height()),
        };
        let under = room_under(card_count(&layer), self.columns.get());
        Some(held_overview(place, cards, view, under))
    }

    fn move_to(&self, place: &ViewerViewState, fitted: bool) {
        let (Some(surface), Some(layer)) = (html(&self.surface), html(&self.layer)) else {
            return;
        };
        let Some(next) = self.held(place) else {
            return;
        };
        self.place.set(next);
        self.fitted.set(fitted);
        let (x, y, zoom) = (next.x.get(), next.y.get(), next.zoom.get());
        let moved = format!("translate({x}px, {y}px) scale({zoom})");
        let dots = format!("{}px {}px", x - OVERVIEW_EDGE, y - OVERVIEW_EDGE);
        // None of these can fail: the names are known, and the values are numbers.
        let _ = layer.style().set_property("transform", &moved);
        let _ = surface.style().set_property("background-position", &dots);
        let _ = surface.set_attribute("data-zoom", &js::to_fixed(zoom, 3));
        let _ = surface.set_attribute("data-columns", &self.columns.get().to_string());
        let mut shown = self.shown;
        let now = Shown { zoom, fitted };
        if *shown.peek() != now {
            shown.set(now);
        }
    }

    fn arrange(&self, layout: &OverviewLayout, fitted: bool) {
        let Some(layer) = html(&self.layer) else {
            return;
        };
        self.columns.set(layout.columns);
        let style = layer.style();
        let columns = format!("repeat({}, minmax(0px, 1fr))", layout.columns);
        // Cannot fail, as above.
        let _ = style.set_property("width", &format!("{}px", layout.width));
        let _ = style.set_property("grid-template-columns", &columns);
        self.move_to(&place_at(OVERVIEW_EDGE, OVERVIEW_EDGE, layout.zoom), fitted);
    }

    /// Every card in the view, where they stay large enough.
    fn fit(&self) {
        let Some((_, view)) = self.sized_surface() else {
            return;
        };
        let Some(layer) = html(&self.layer) else {
            return;
        };
        let card = layer.first_element_child();
        if let Some(card) = card.and_then(|card| card.dyn_into::<HtmlElement>().ok()) {
            let layout = fit_layout(view, card_count(&layer), f64::from(card.offset_height()));
            self.arrange(&layout, true);
        }
    }

    /// The cards at 100%.
    fn reset(&self) {
        let width = html(&self.surface).map_or(0, |surface| surface.client_width());
        if width > 0 {
            self.arrange(&full_size_layout(f64::from(width)), false);
        }
    }

    /// Runs `change`, and shows each card on its way from where it was.
    fn glide(&self, change: impl FnOnce(&Self)) {
        let elements = html(&self.surface).zip(html(&self.layer));
        let Some((surface, layer)) = elements.filter(|_| !motion_reduced()) else {
            change(self);
            return;
        };
        let children = layer.children();
        let cards: Vec<_> = (0..children.length())
            .filter_map(|index| children.item(index))
            .collect();
        let before: Vec<DomRect> = cards
            .iter()
            .map(|card| card.get_bounding_client_rect())
            .collect();
        let dots_before = page::window()
            .and_then(|window| window.get_computed_style(&surface).ok().flatten())
            .and_then(|style| style.get_property_value("background-position").ok())
            .unwrap_or_default();
        for glide in self.glides.take() {
            glide.cancel();
        }
        change(self);
        let zoom = self.place.get().zoom.get();
        let mut glides = Vec::new();
        for (card, from) in cards.iter().zip(before) {
            let to = card.get_bounding_client_rect();
            if from.width() == 0.0 || to.width() == 0.0 || to.height() == 0.0 {
                continue;
            }
            let x = (from.left() + from.width() / 2.0 - to.left() - to.width() / 2.0) / zoom;
            let y = (from.top() + from.height() / 2.0 - to.top() - to.height() / 2.0) / zoom;
            let (wide, high) = (from.width() / to.width(), from.height() / to.height());
            let start = format!("translate({x}px, {y}px) scale({wide}, {high})");
            glides.push(glide_between(card, "transform", &start, "none"));
        }
        let dots_after = surface
            .style()
            .get_property_value("background-position")
            .unwrap_or_default();
        glides.push(glide_between(
            &surface,
            "backgroundPosition",
            &dots_before,
            &dots_after,
        ));
        self.glides.replace(glides);
    }

    /// After a new drawing or a new size.
    fn settle(&self) {
        if self.fitted.get() {
            self.fit();
        } else {
            self.move_to(&self.place.get(), false);
        }
    }

    fn pan_by(&self, x: f64, y: f64) {
        let place = self.place.get();
        let to = place_at(place.x.get() + x, place.y.get() + y, place.zoom.get());
        let next = self.held(&to);
        if let Some(next) = next.filter(|next| next.x != place.x || next.y != place.y) {
            self.move_to(&next, false);
        }
    }

    fn zoom_by(&self, factor: f64, x: f64, y: f64) {
        let place = self.place.get();
        let next = zoom_at(&place, place.zoom.get() * factor, x, y, MIN_ZOOM);
        self.move_to(&next, false);
    }

    fn zoom_around_center(&self, factor: f64) {
        if let Some(surface) = html(&self.surface) {
            let (width, height) = (surface.client_width(), surface.client_height());
            self.zoom_by(factor, f64::from(width) / 2.0, f64::from(height) / 2.0);
        }
    }

    /// Whether the cards can be moved at all.
    fn can_pan(&self) -> bool {
        let zoom = self.place.get().zoom.get();
        let far = |to: f64| self.held(&place_at(to, to, zoom));
        let ends = far(f64::INFINITY).zip(far(f64::NEG_INFINITY));
        ends.is_some_and(|(first, last)| first.x != last.x || first.y != last.y)
    }

    fn turn_wheel(&self, event: &WheelEvent) {
        event.prevent_default();
        let Some(surface) = html(&self.surface) else {
            return;
        };
        let turn = WheelTurn {
            delta_mode: event.delta_mode(),
            delta_x: event.delta_x(),
            delta_y: event.delta_y(),
            shift_key: event.shift_key(),
        };
        let height = f64::from(surface.client_height());
        if event.ctrl_key() || event.meta_key() {
            let bounds = surface.get_bounding_client_rect();
            let (x, y) = point(event);
            self.zoom_by(
                wheel_zoom(&turn, height),
                x - bounds.left(),
                y - bounds.top(),
            );
            return;
        }
        let pan = wheel_pan(&turn, height);
        self.pan_by(-pan.x.get(), -pan.y.get());
    }

    fn press(&self, event: &PointerEvent) {
        self.dragged.set(false);
        if !matches!(event.button(), 0 | 1) || !self.can_pan() {
            return;
        }
        if event.button() == 1 {
            event.prevent_default();
        }
        let at = point(event);
        self.drag.set(Some(Drag {
            pointer_id: event.pointer_id(),
            start: at,
            at,
            moving: false,
        }));
    }

    fn drag_to(&self, event: &PointerEvent) {
        let drag = self
            .drag
            .get()
            .filter(|drag| drag.pointer_id == event.pointer_id());
        let Some(mut drag) = drag else {
            return;
        };
        if event.buttons() == 0 {
            self.end_drag();
            return;
        }
        let at = point(event);
        if !drag.moving {
            if !moved_past_slop(drag.start.0, drag.start.1, at.0, at.1) {
                return;
            }
            drag.moving = true;
            self.dragged.set(true);
            if let Some(surface) = self.surface.get() {
                // The first fails only for a pointer that is gone.
                let _ = surface.set_pointer_capture(event.pointer_id());
                let _ = surface.set_attribute("data-panning", "true");
            }
        }
        self.pan_by(at.0 - drag.at.0, at.1 - drag.at.1);
        drag.at = at;
        self.drag.set(Some(drag));
    }

    fn end_drag(&self) {
        self.drag.set(None);
        if let Some(surface) = self.surface.get() {
            // Cannot fail.
            let _ = surface.remove_attribute("data-panning");
        }
    }

    /// Brings a card the keyboard reached into the view.
    fn show_focused(&self, event: &web_sys::Event) {
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<HtmlElement>().ok());
        let target = target.filter(|target| target.matches(":focus-visible") == Ok(true));
        let Some((target, surface)) = target.zip(self.surface.get()) else {
            return;
        };
        let (bounds, card) = (
            surface.get_bounding_client_rect(),
            target.get_bounding_client_rect(),
        );
        self.pan_by(
            shift_into_view(
                card.left() - bounds.left(),
                card.right() - bounds.left(),
                OVERVIEW_EDGE,
                bounds.width() - OVERVIEW_EDGE,
            ),
            shift_into_view(
                card.top() - bounds.top(),
                card.bottom() - bounds.top(),
                OVERVIEW_EDGE,
                bounds.height() - ZOOM_CONTROL_ROOM,
            ),
        );
    }
}

fn card_count(layer: &HtmlElement) -> usize {
    usize::try_from(layer.child_element_count()).unwrap_or(usize::MAX)
}

/// Listens with an event of one kind.
fn hear<Kind: JsCast>(
    target: &web_sys::Element,
    name: &'static str,
    canvas: &Rc<Canvas>,
    call: impl Fn(&Canvas, &Kind) + 'static,
) -> Listener {
    let canvas = Rc::clone(canvas);
    Listener::bubble(target, name, move |event| {
        if let Some(event) = event.dyn_ref::<Kind>() {
            call(&canvas, event);
        }
    })
}

/// The overview's cards on a canvas that can be dragged and zoomed.
#[component]
pub fn OverviewCanvas(
    /// The zoom keys are for this one.
    owns_keys: bool,
    /// Whether the Designer works. `None` while the view is hidden, where no sign is drawn.
    designer_sign: Option<bool>,
    children: Element,
) -> Element {
    let app = use_artifacts_app();
    let (frame, surface, layer) = (use_element_ref(), use_element_ref(), use_element_ref());
    let shown = use_signal(|| Shown {
        zoom: 1.0,
        fitted: true,
    });
    let canvas = use_hook(|| {
        Rc::new(Canvas {
            surface: surface.clone(),
            layer: layer.clone(),
            place: Cell::new(place_at(OVERVIEW_EDGE, OVERVIEW_EDGE, 1.0)),
            columns: Cell::new(1),
            fitted: Cell::new(true),
            glides: RefCell::default(),
            drag: Cell::new(None),
            dragged: Cell::new(false),
            shown,
        })
    });
    // After every drawing, because a card may have come or gone.
    queue_effect({
        let canvas = Rc::clone(&canvas);
        move || canvas.settle()
    });
    use_effect_on((), {
        let (canvas, frame) = (Rc::clone(&canvas), frame.clone());
        move |()| {
            let (frame, surface, layer) =
                (frame.get()?, canvas.surface.get()?, canvas.layer.get()?);
            let settles = Rc::clone(&canvas);
            let watch = SizeWatch::new(move || settles.settle());
            if let Some(watch) = &watch {
                watch.watch(&surface);
            }
            let ends = ["pointerup", "pointercancel", "lostpointercapture"];
            let ends = ends.map(|name| {
                hear(&surface, name, &canvas, |canvas, _: &web_sys::Event| {
                    canvas.end_drag()
                })
            });
            let clicked = Rc::clone(&canvas);
            let heard = [
                hear(&frame, "wheel", &canvas, Canvas::turn_wheel),
                hear(&surface, "pointerdown", &canvas, Canvas::press),
                hear(&surface, "pointermove", &canvas, Canvas::drag_to),
                Listener::capture(&surface, "click", move |event| {
                    let detail = event
                        .dyn_ref::<MouseEvent>()
                        .map_or(0, |click| click.detail());
                    // A press of Enter on a card is a click with no detail.
                    if detail != 0 && clicked.dragged.replace(false) {
                        event.prevent_default();
                        event.stop_propagation();
                    }
                }),
                hear(&layer, "focusin", &canvas, Canvas::show_focused),
            ];
            Some((watch, ends, heard))
        }
    });

    let when = {
        let app = app.clone();
        Rc::new(move |event: &dyn InputEvent| {
            let pressed = event
                .page_event()
                .filter(|event| event.is_instance_of::<web_sys::KeyboardEvent>());
            pressed.is_some_and(|event| !is_key_taken(&*app.elsewhere, event))
        })
    };
    let held = KeybindingOptions {
        enabled: owns_keys,
        when: Some(when.clone()),
        ..KeybindingOptions::default()
    };
    let pressed = KeybindingOptions {
        when: Some(Rc::new(move |event| when(event) && !event.is_repeat())),
        ..held.clone()
    };
    let glide_to_reset = use_callback({
        let canvas = Rc::clone(&canvas);
        move |()| canvas.glide(Canvas::reset)
    });
    let glide_to_fit = use_callback({
        let canvas = Rc::clone(&canvas);
        move |()| canvas.glide(Canvas::fit)
    });
    let glide_to_other = use_callback(move |()| {
        if shown.peek().fitted {
            glide_to_reset.call(());
        } else {
            glide_to_fit.call(());
        }
    });
    let zoom_by = use_callback({
        let canvas = Rc::clone(&canvas);
        move |factor| canvas.zoom_around_center(factor)
    });
    // A key comes from outside the screens.
    let screens = use_hook(Screens::here);
    let zooms = |factor: f64| {
        let screens = screens.clone();
        move |_: &dyn InputEvent| {
            let _screens = screens.enter();
            zoom_by.call(factor);
        }
    };
    let glides = |glide: Callback<()>| {
        let screens = screens.clone();
        move |_: &dyn InputEvent| {
            let _screens = screens.enter();
            glide.call(());
        }
    };
    use_keybinding("browser.zoomIn", zooms(KEYBOARD_ZOOM_STEP), held.clone());
    use_keybinding(
        "browser.zoomOut",
        zooms(1.0 / KEYBOARD_ZOOM_STEP),
        held.clone(),
    );
    use_keybinding("browser.zoomReset", glides(glide_to_reset), held);
    let Shown { zoom, fitted } = shown();
    use_keybinding(
        artifact_zoom_key(ViewerZoomKey::Reset),
        glides(glide_to_reset),
        pressed.clone(),
    );
    use_keybinding(
        artifact_zoom_key(ViewerZoomKey::View),
        glides(glide_to_other),
        pressed,
    );
    rsx! {
        div { onmounted: move |event| frame.keep(&event), class: "relative min-h-0 flex-1",
            div {
                onmounted: move |event| surface.keep(&event),
                class: "absolute inset-0 isolate select-none overflow-clip bg-surface data-[panning]:cursor-grabbing",
                style: CANVAS_DOTS,
                "data-testid": "artifacts-overview-canvas",
                "data-fitted": fitted.to_string(),
                "data-no-dismiss": "true",
                div {
                    onmounted: move |event| layer.keep(&event),
                    class: "absolute left-0 top-0 grid origin-top-left auto-rows-fr gap-3",
                    {children}
                }
                if let Some(working) = designer_sign {
                    DesignerDots { working }
                }
            }
            div { class: "pointer-events-none absolute bottom-3 right-3 z-20",
                ZoomControl {
                    zoom,
                    fit: fitted.then_some(ViewerFit::View),
                    onreset: glide_to_reset,
                    onfitview: glide_to_fit,
                }
            }
        }
    }
}
