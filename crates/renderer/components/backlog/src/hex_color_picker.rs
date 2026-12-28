//! A square and a bar to pick a color with: `HexColorPicker` of `react-colorful` 5.9.0, with the same markup, styles
//! and answers.
//!
//! Ported from `react-colorful`, under the MIT license in LICENSE-react-colorful.

mod color;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::Reflect;
use kangentic_shared_domain::js;
use kangentic_ui_common::page::{self, ElementRef, Listener, WebEvent, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::{JsCast, JsValue};

use self::color::{Hsva, hex_to_hsva, hsva_to_hex, hsva_to_hsl_text, is_same_hex};

/// The library's own, without those of the pickers the app does not use.
const STYLES: &str = include_str!("hex_color_picker/styles.css");
/// Marks the `<style>` element, so the page gets one.
const STYLE_MARK: &str = "data-react-colorful";
/// How far a key goes, as a part of the whole.
const KEY_STEP: f64 = 0.05;
/// A browser sends a press of the mouse after a touch, and that one says nothing new.
const AFTER_TOUCH_MS: f64 = 800.0;

fn add_styles() {
    let Some(document) = page::document() else {
        return;
    };
    if matches!(
        document.query_selector(&format!("style[{STYLE_MARK}]")),
        Ok(Some(_))
    ) {
        return;
    }
    let (Ok(Some(head)), Ok(style)) = (
        document.query_selector("head"),
        document.create_element("style"),
    ) else {
        return;
    };
    style.set_text_content(Some(STYLES));
    // Both fail only for a name or a place a page does not allow.
    let _ = style.set_attribute(STYLE_MARK, "");
    let _ = head.append_child(&style);
}

/// A place in a control, or a way to go in it. The whole control is 1.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    left: f64,
    top: f64,
}

/// What the picker compares with, and changes without being drawn again.
struct Picked {
    /// The last color it was given.
    given: String,
    /// The color it told or was given last, and what that was made of.
    color: String,
    from: Hsva,
    now: Hsva,
}

#[component]
pub fn HexColorPicker(
    #[props(into)] color: String,
    /// Hears a color as `#` and six small hex digits.
    onchange: EventHandler<String>,
    #[props(default)] class: String,
) -> Element {
    use_hook(add_styles);
    let mut shown = use_signal(|| hex_to_hsva(&color));
    let picked = use_hook(|| {
        let now = *shown.peek();
        Rc::new(RefCell::new(Picked {
            given: color.clone(),
            color: color.clone(),
            from: now,
            now,
        }))
    });
    use_effect_on(color, {
        let picked = Rc::clone(&picked);
        move |color| {
            let mut picked = picked.borrow_mut();
            let is_other = *color != picked.given && !is_same_hex(color, &picked.color);
            picked.given.clone_from(color);
            if is_other {
                let now = hex_to_hsva(color);
                picked.color.clone_from(color);
                (picked.from, picked.now) = (now, now);
                shown.set(now);
            }
        }
    });
    let change = use_callback(move |change: Hsva| {
        let told = {
            let mut picked = picked.borrow_mut();
            picked.now = change;
            let hex = hsva_to_hex(change);
            // Colors that differ by less than a step of the hex color are not told.
            let is_known = change == picked.from || is_same_hex(&hex, &picked.color);
            if !is_known {
                picked.from = change;
                picked.color.clone_from(&hex);
            }
            (!is_known).then_some(hex)
        };
        shown.set(change);
        if let Some(hex) = told {
            onchange.call(hex);
        }
    });
    let color = shown();
    rsx! {
        div { class: "react-colorful {class}",
            Saturation { color, onchange: change }
            Hue { color, onchange: change }
        }
    }
}

/// The hue at its brightest.
fn pure(hue: f64) -> String {
    hsva_to_hsl_text(Hsva {
        hue,
        saturation: 100.0,
        brightness: 100.0,
        opacity: 1.0,
    })
}

#[component]
fn Saturation(color: Hsva, onchange: EventHandler<Hsva>) -> Element {
    let (saturation, brightness) = (js::round(color.saturation), js::round(color.brightness));
    rsx! {
        div { class: "react-colorful__saturation", background_color: pure(color.hue),
            Interactive {
                label: "Color",
                value_text: "Saturation {saturation}%, Brightness {brightness}%",
                value_now: "{saturation}",
                onmove: move |to: Place| {
                    onchange.call(Hsva {
                        saturation: 100.0 * to.left,
                        brightness: 100.0 - 100.0 * to.top,
                        ..color
                    });
                },
                onkey: move |by: Place| {
                    onchange.call(Hsva {
                        saturation: (color.saturation + 100.0 * by.left).clamp(0.0, 100.0),
                        brightness: (color.brightness - 100.0 * by.top).clamp(0.0, 100.0),
                        ..color
                    });
                },
                Pointer {
                    class: "react-colorful__saturation-pointer",
                    top: 1.0 - color.brightness / 100.0,
                    left: color.saturation / 100.0,
                    color: hsva_to_hsl_text(color),
                }
            }
        }
    }
}

#[component]
fn Hue(color: Hsva, onchange: EventHandler<Hsva>) -> Element {
    let hue = color.hue;
    rsx! {
        div { class: "react-colorful__hue react-colorful__last-control",
            Interactive {
                label: "Hue",
                value_now: "{js::round(hue)}",
                value_max: "360",
                value_min: "0",
                onmove: move |to: Place| {
                    onchange.call(Hsva { hue: 360.0 * to.left, ..color });
                },
                onkey: move |by: Place| {
                    onchange.call(Hsva { hue: (hue + 360.0 * by.left).clamp(0.0, 360.0), ..color });
                },
                Pointer {
                    class: "react-colorful__hue-pointer",
                    top: 0.5,
                    left: hue / 360.0,
                    color: pure(hue),
                }
            }
        }
    }
}

#[component]
fn Pointer(class: &'static str, top: f64, left: f64, color: String) -> Element {
    rsx! {
        div {
            class: "react-colorful__pointer {class}",
            top: "{100.0 * top}%",
            left: "{100.0 * left}%",
            div { class: "react-colorful__pointer-fill", background_color: color }
        }
    }
}

/// A press on a control, for as long as it is held.
#[derive(Clone)]
struct Press {
    element: ElementRef,
    /// The finger, where a page is touched by several.
    finger: Rc<Cell<Option<i32>>>,
    touched_at: Rc<Cell<f64>>,
    listeners: Rc<RefCell<Vec<Listener>>>,
    onmove: EventHandler<Place>,
}

impl Press {
    /// Where the pointer is in the control, and at its edge when it is outside.
    fn place(&self, element: &web_sys::Element, event: &web_sys::Event) -> Option<Place> {
        // `web-sys` reads whole numbers, and a finger can be between two.
        let read = |from: &JsValue, name: &str| Reflect::get(from, &name.into()).ok()?.as_f64();
        let at = |from: &JsValue| Some((read(from, "pageX")?, read(from, "pageY")?));
        let (x, y) = if let Some(touch) = event.dyn_ref::<web_sys::TouchEvent>() {
            let fingers = touch.touches();
            let mut all = (0..fingers.length()).filter_map(|index| fingers.get(index));
            let finger = all.find(|finger| Some(finger.identifier()) == self.finger.get());
            let finger = finger.or_else(|| fingers.get(0))?;
            at(&finger)?
        } else {
            at(event)?
        };
        let window = page::window()?;
        let (scrolled_x, scrolled_y) = (window.page_x_offset().ok()?, window.page_y_offset().ok()?);
        let bounds = element.get_bounding_client_rect();
        Some(Place {
            left: ((x - (bounds.left() + scrolled_x)) / bounds.width()).clamp(0.0, 1.0),
            top: ((y - (bounds.top() + scrolled_y)) / bounds.height()).clamp(0.0, 1.0),
        })
    }

    fn go_to(&self, element: &web_sys::Element, event: &web_sys::Event) {
        if let Some(place) = self.place(element, event) {
            self.onmove.call(place);
        }
    }

    fn end(&self) {
        let ended = self.listeners.take();
        drop(ended);
    }

    fn start(&self, event: &web_sys::Event) {
        let Some(element) = self.element.get() else {
            return;
        };
        let touch = event.dyn_ref::<web_sys::TouchEvent>();
        if touch.is_none() {
            let button = event
                .dyn_ref::<web_sys::MouseEvent>()
                .map_or(0, web_sys::MouseEvent::button);
            if button != 0 || page::now() - self.touched_at.get() < AFTER_TOUCH_MS {
                return;
            }
            event.prevent_default();
        }
        self.end();
        if let Some(touch) = touch {
            self.touched_at.set(page::now());
            if let Some(finger) = touch.changed_touches().get(0) {
                self.finger.set(Some(finger.identifier()));
            }
        }
        page::focus(&element);
        self.listen(touch.is_some());
        self.go_to(&element, event);
    }

    fn listen(&self, is_touch: bool) {
        let Some(window) = page::window() else {
            return;
        };
        let names: &[_] = if is_touch {
            &["touchend", "touchcancel"]
        } else {
            &["mouseup"]
        };
        let ends = names.iter().map(|name| {
            let press = self.clone();
            Listener::bubble(&window, name, move |_| {
                if is_touch {
                    press.touched_at.set(page::now());
                }
                press.end();
            })
        });
        let press = self.clone();
        let moves = Listener::bubble(
            &window,
            if is_touch { "touchmove" } else { "mousemove" },
            move |event| press.moved(&event),
        );
        let listeners = ends.chain([moves]).collect();
        self.listeners.replace(listeners);
    }

    fn moved(&self, event: &web_sys::Event) {
        let is_held = if let Some(touch) = event.dyn_ref::<web_sys::TouchEvent>() {
            self.touched_at.set(page::now());
            touch.touches().length() > 0
        } else {
            event.prevent_default();
            let mouse = event.dyn_ref::<web_sys::MouseEvent>();
            mouse.is_some_and(|mouse| mouse.buttons() > 0)
        };
        match self.element.get().filter(|_| is_held) {
            Some(element) => self.go_to(&element, event),
            None => self.end(),
        }
    }
}

/// A control that is pressed, dragged and moved by the arrow keys.
#[component]
fn Interactive(
    label: &'static str,
    value_text: Option<String>,
    value_now: String,
    value_max: Option<&'static str>,
    value_min: Option<&'static str>,
    onmove: EventHandler<Place>,
    onkey: EventHandler<Place>,
    children: Element,
) -> Element {
    let element = use_element_ref();
    let press = use_hook(|| Press {
        element: element.clone(),
        finger: Rc::default(),
        touched_at: Rc::new(Cell::new(f64::NEG_INFINITY)),
        listeners: Rc::default(),
        onmove,
    });
    // Each listener holds the press, so they go by hand.
    use_drop({
        let press = press.clone();
        move || press.end()
    });
    let (pressed, touched) = (press.clone(), press);
    let key_pressed = move |event: KeyboardEvent| {
        let by = match event.key() {
            Key::ArrowLeft => (-KEY_STEP, 0.0),
            Key::ArrowUp => (0.0, -KEY_STEP),
            Key::ArrowRight => (KEY_STEP, 0.0),
            Key::ArrowDown => (0.0, KEY_STEP),
            _ => return,
        };
        event.prevent_default();
        onkey.call(Place {
            left: by.0,
            top: by.1,
        });
    };
    rsx! {
        div {
            "aria-label": label,
            "aria-valuetext": value_text,
            "aria-valuenow": value_now,
            "aria-valuemax": value_max,
            "aria-valuemin": value_min,
            ontouchstart: move |event| {
                if let Some(event) = event.data().downcast::<web_sys::TouchEvent>() {
                    touched.start(event);
                }
            },
            onmousedown: move |event| {
                if let Some(event) = event.web() {
                    pressed.start(&event);
                }
            },
            class: "react-colorful__interactive",
            onmounted: move |event| element.keep(&event),
            onkeydown: key_pressed,
            tabindex: "0",
            role: "slider",
            {children}
        }
    }
}
