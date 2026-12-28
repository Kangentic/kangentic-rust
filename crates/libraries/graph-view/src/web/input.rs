//! The pointer and the wheel on a canvas, for [`Controls`](crate::controls::Controls).
//!
//! Follows `connect` and the listeners in the constructor of camera-controls 3.1.2.
//! Copyright (c) 2017 Akihiro Oyamada (@yomotsu). MIT License.

use std::cell::RefCell;
use std::rc::Rc;

use web_sys::{Element, Event, HtmlCanvasElement, MouseEvent, PointerEvent, WheelEvent};

use super::listener::Listener;
use crate::controls::{Area, Pointer, PointerKind, Wheel};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Down(Pointer, Area),
    Move(Pointer),
    Up(Pointer),
    Wheel(Wheel, Area),
}

/// Listens until it is dropped.
pub struct InputListener {
    canvas: HtmlCanvasElement,
    _on_canvas: Vec<Listener>,
    on_page: Rc<RefCell<Vec<Listener>>>,
}

const STYLES: [&str; 3] = ["touch-action", "user-select", "-webkit-user-select"];

impl InputListener {
    /// `handle` answers whether a pointer is down after what it was told. The page's moves and releases are heard
    /// only then.
    pub fn new(canvas: &HtmlCanvasElement, handle: impl Fn(Input) -> bool + 'static) -> Self {
        for name in STYLES {
            canvas.style().set_property(name, "none").ok();
        }
        let handle: Rc<dyn Fn(Input) -> bool> = Rc::new(handle);
        let on_page: Rc<RefCell<Vec<Listener>>> = Rc::default();

        let released = {
            let (handle, on_page) = (Rc::clone(&handle), Rc::downgrade(&on_page));
            move |event: PointerEvent| {
                if !handle(Input::Up(pointer_of(&event)))
                    && let Some(on_page) = on_page.upgrade()
                {
                    // This one too. Its closure stays until the call is over.
                    on_page.take();
                }
            }
        };
        let pressed = {
            let (handle, on_page) = (Rc::clone(&handle), Rc::downgrade(&on_page));
            let (canvas, released) = (canvas.clone(), released.clone());
            move |event: PointerEvent| {
                let is_down = handle(Input::Down(pointer_of(&event), area_of(&canvas)));
                let (Some(on_page), Some(document)) = (on_page.upgrade(), canvas.owner_document())
                else {
                    return;
                };
                if is_down && on_page.borrow().is_empty() {
                    let handle = Rc::clone(&handle);
                    let moved = move |event: PointerEvent| {
                        if event.cancelable() {
                            event.prevent_default();
                        }
                        handle(Input::Move(pointer_of(&event)));
                    };
                    *on_page.borrow_mut() = vec![
                        Listener::new(&document, "pointermove", false, moved),
                        Listener::new(&document, "pointerup", true, released.clone()),
                    ];
                }
            }
        };
        let rolled = {
            let canvas = canvas.clone();
            move |event: WheelEvent| {
                event.prevent_default();
                let (x, y) = client_point(&event).unwrap_or_default();
                handle(Input::Wheel(
                    Wheel {
                        delta_y: event.delta_y(),
                        by_line: event.delta_mode() == WheelEvent::DOM_DELTA_LINE,
                        ctrl: event.ctrl_key(),
                        x,
                        y,
                    },
                    area_of(&canvas),
                ));
            }
        };
        Self {
            canvas: canvas.clone(),
            _on_canvas: vec![
                Listener::new(canvas, "pointerdown", true, pressed),
                Listener::new(canvas, "pointercancel", true, released),
                Listener::new(canvas, "wheel", false, rolled),
                // The right button moves the view, so its menu stays away.
                Listener::new(canvas, "contextmenu", false, |event: MouseEvent| {
                    event.prevent_default();
                }),
            ],
            on_page,
        }
    }
}

impl Drop for InputListener {
    fn drop(&mut self) {
        self.on_page.take();
        for name in STYLES {
            self.canvas.style().remove_property(name).ok();
        }
    }
}

/// `clientX` and `clientY` of a mouse or a pointer, with the fraction that `web-sys` cuts off.
#[must_use]
pub fn client_point(event: &Event) -> Option<(f64, f64)> {
    let read = |name: &str| js_sys::Reflect::get(event, &name.into()).ok()?.as_f64();
    Some((read("clientX")?, read("clientY")?))
}

fn pointer_of(event: &PointerEvent) -> Pointer {
    let (x, y) = client_point(event).unwrap_or_default();
    Pointer {
        id: event.pointer_id(),
        kind: match event.pointer_type().as_str() {
            "mouse" => PointerKind::Mouse,
            "touch" => PointerKind::Touch,
            _ => PointerKind::Pen,
        },
        buttons: event.buttons(),
        x,
        y,
    }
}

fn area_of(canvas: &Element) -> Area {
    let rect = canvas.get_bounding_client_rect();
    Area {
        x: rect.left(),
        y: rect.top(),
        width: rect.width(),
        height: rect.height(),
    }
}

/// Whether the wheel counts as a Mac's does.
#[must_use]
pub fn is_mac() -> bool {
    web_sys::window()
        .and_then(|window| window.navigator().platform().ok())
        .is_some_and(|platform| platform.contains("Mac"))
}
