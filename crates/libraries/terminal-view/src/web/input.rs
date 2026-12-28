//! Hands the browser's events to the view.
//!
//! Follows the listeners in `CoreBrowserTerminal.ts`, `MouseService.ts`, `Clipboard.ts`, `Linkifier.ts` and
//! `abstractScrollbar.ts` of xterm.js.
//! Copyright (c) 2014, 2016, 2019 The xterm.js authors. MIT License.

use std::rc::Rc;

use js_sys::{Date, Reflect};
use wasm_bindgen::JsCast;
use web_sys::{
    ClipboardEvent, CompositionEvent, EventTarget, HtmlElement, InputEvent, KeyboardEvent, Node,
    PointerEvent, TouchEvent, TouchList, WheelEvent,
};

use super::Error;
use super::listen::{Listener, Order};
use super::terminal::{Clock, Inner, window_of};
use crate::input::keys::Key;
use crate::input::mouse::{Wheel, WheelUnit};
use crate::input::touch::Touch;
use crate::input::{Held, Platform};
use crate::view::{MouseEvent, Outcome};

fn apply(event: &web_sys::Event, outcome: Outcome) {
    if outcome.prevent {
        event.prevent_default();
    }
    if outcome.stop {
        event.stop_propagation();
    }
}

fn held_with_key(event: &KeyboardEvent) -> Held {
    Held {
        shift: event.shift_key(),
        alt: event.alt_key(),
        ctrl: event.ctrl_key(),
        meta: event.meta_key(),
        alt_graph: event.get_modifier_state("AltGraph"),
    }
}

fn held_with_mouse(event: &web_sys::MouseEvent) -> Held {
    Held {
        shift: event.shift_key(),
        alt: event.alt_key(),
        ctrl: event.ctrl_key(),
        meta: event.meta_key(),
        alt_graph: event.get_modifier_state("AltGraph"),
    }
}

fn is_inside(element: &HtmlElement, event: &web_sys::Event) -> bool {
    let target = event.target();
    let node = target.as_ref().and_then(|target| target.dyn_ref::<Node>());
    node.is_some() && element.contains(node)
}

/// Where the mouse is from an element's corner, in CSS pixels.
fn place(element: &HtmlElement, event: &web_sys::MouseEvent) -> (f64, f64) {
    let bounds = element.get_bounding_client_rect();
    (
        f64::from(event.client_x()) - bounds.left(),
        f64::from(event.client_y()) - bounds.top(),
    )
}

impl Inner {
    fn on<E: JsCast>(
        &self,
        target: &EventTarget,
        name: &'static str,
        order: Order,
        run: impl Fn(&Rc<Self>, &E) + 'static,
    ) -> Result<Listener, Error> {
        let inner = self.itself.clone();
        Listener::new(target, name, order, move |event: &E| {
            if let Some(inner) = inner.upgrade() {
                run(&inner, event);
            }
        })
    }

    fn allows(&self, event: &KeyboardEvent) -> bool {
        self.allows_key
            .borrow()
            .as_ref()
            .is_none_or(|allows| allows(event))
    }

    /// Reads the mouse, and keeps the event for the owner's link handlers.
    fn mouse(&self, event: &web_sys::MouseEvent) -> MouseEvent {
        *self.mouse.borrow_mut() = Some(event.clone());
        let (x, y) = place(&self.elements.screen, event);
        MouseEvent {
            x,
            y,
            button: event.button(),
            buttons: event.buttons(),
            clicks: event.detail(),
            held: held_with_mouse(event),
            time: event.time_stamp(),
        }
    }

    pub(super) fn listen(&self, platform: Platform) -> Result<(), Error> {
        let mut listeners = self.keyboard_listeners()?;
        listeners.extend(self.composition_listeners()?);
        listeners.extend(self.clipboard_listeners(platform)?);
        listeners.extend(self.mouse_listeners()?);
        listeners.extend(self.bar_listeners()?);
        listeners.extend(self.touch_listeners()?);
        *self.listeners.borrow_mut() = listeners;
        Ok(())
    }

    fn keyboard_listeners(&self) -> Result<Vec<Listener>, Error> {
        let text_box = &self.elements.text_box;
        let key_down = self.on(
            text_box,
            "keydown",
            Order::First,
            |inner, event: &KeyboardEvent| {
                let is_allowed = inner.allows(event);
                let text = inner.elements.text();
                let (name, code) = (event.key(), event.code());
                let key = Key {
                    name: &name,
                    code: &code,
                    number: event.key_code(),
                    held: held_with_key(event),
                };
                let was_composing = inner.view.borrow().composing().is_some();
                let outcome = inner.act(|view| view.key_down(&key, &text, is_allowed));
                // A key can end what an input method had not finished.
                if was_composing && inner.view.borrow().composing().is_none() {
                    inner.show_composition();
                }
                apply(event, outcome);
            },
        )?;
        let key_up = self.on(
            text_box,
            "keyup",
            Order::First,
            |inner, event: &KeyboardEvent| {
                let is_allowed = inner.allows(event);
                let (name, code) = (event.key(), event.code());
                let key = Key {
                    name: &name,
                    code: &code,
                    number: event.key_code(),
                    held: held_with_key(event),
                };
                inner.act(|view| view.key_up(&key, is_allowed));
            },
        )?;
        let key_press = self.on(
            text_box,
            "keypress",
            Order::First,
            |inner, event: &KeyboardEvent| {
                let is_allowed = inner.allows(event);
                inner.act(|view| {
                    view.key_press(event.char_code(), held_with_key(event), is_allowed)
                });
            },
        )?;
        let input = self.on(
            text_box,
            "input",
            Order::First,
            |inner, event: &InputEvent| {
                if event.input_type() == "insertText"
                    && let Some(text) = event.data()
                {
                    inner.act(|view| view.insert(&text, event.composed()));
                }
            },
        )?;
        let focus = self.on(
            text_box,
            "focus",
            Order::Usual,
            |inner, _: &web_sys::Event| {
                inner.set_focus(true);
            },
        )?;
        let blur = self.on(
            text_box,
            "blur",
            Order::Usual,
            |inner, _: &web_sys::Event| {
                inner.set_focus(false);
            },
        )?;
        Ok(vec![key_down, key_up, key_press, input, focus, blur])
    }

    fn set_focus(&self, is_focused: bool) {
        // Only a bad class name makes it fail.
        self.elements
            .root
            .class_list()
            .toggle_with_force("focus", is_focused)
            .ok();
        self.act(|view| view.set_focus(is_focused));
        self.follow_blink();
        self.draw_cursor();
    }

    fn composition_listeners(&self) -> Result<Vec<Listener>, Error> {
        let text_box = &self.elements.text_box;
        let start = self.on(
            text_box,
            "compositionstart",
            Order::Usual,
            |inner, _: &web_sys::Event| {
                // An input method keeps the place the box has now, so it has to be right.
                inner.place_text_box();
                let text = inner.elements.text();
                inner.act(|view| view.start_composing(&text));
                inner.show_composition();
            },
        )?;
        let update = self.on(
            text_box,
            "compositionupdate",
            Order::Usual,
            |inner, event: &CompositionEvent| {
                let text = event.data().unwrap_or_default();
                inner.act(|view| view.compose(&text));
                inner.show_composition();
            },
        )?;
        let end = self.on(
            text_box,
            "compositionend",
            Order::Usual,
            |inner, _: &web_sys::Event| {
                inner.act(crate::view::View::finish_composing);
                inner.show_composition();
            },
        )?;
        Ok(vec![start, update, end])
    }

    fn show_composition(&self) {
        let text = self.view.borrow().composing().map(str::to_owned);
        let element = &self.elements.composition;
        // Only a bad class name makes it fail.
        element
            .class_list()
            .toggle_with_force("active", text.is_some())
            .ok();
        if let Some(text) = text {
            element.set_text_content(Some(&text));
            self.place_composition();
            self.start(Clock::Compose, 0, false);
        }
    }

    fn clipboard_listeners(&self, platform: Platform) -> Result<Vec<Listener>, Error> {
        let root = &self.elements.root;
        let copy = self.on(
            root,
            "copy",
            Order::Usual,
            |inner, event: &ClipboardEvent| {
                let text = {
                    let view = inner.view.borrow();
                    if view.selection().is_none() {
                        return;
                    }
                    view.selected_text()
                };
                if let Some(data) = event.clipboard_data() {
                    // The browser refuses only outside a copy event.
                    data.set_data("text/plain", &text).ok();
                }
                event.prevent_default();
            },
        )?;
        let mut listeners = vec![copy];
        for target in [root, &self.elements.text_box] {
            listeners.push(self.on(
                target,
                "paste",
                Order::Usual,
                |inner, event: &ClipboardEvent| {
                    event.stop_propagation();
                    let text = event
                        .clipboard_data()
                        .and_then(|data| data.get_data("text/plain").ok());
                    if let Some(text) = text {
                        inner.act(|view| view.paste(&text));
                    }
                },
            )?);
        }
        listeners.push(self.on(
            root,
            "contextmenu",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| {
                let event = inner.mouse(event);
                inner.act(|view| view.open_menu(&event));
            },
        )?);
        if platform == Platform::Linux {
            listeners.push(self.on(
                root,
                "auxclick",
                Order::Usual,
                |inner, event: &web_sys::MouseEvent| {
                    if event.button() == 1 {
                        let (x, y) = place(&inner.elements.screen, event);
                        inner.act(|view| view.place_text_box(x, y));
                    }
                },
            )?);
        }
        Ok(listeners)
    }

    fn mouse_listeners(&self) -> Result<Vec<Listener>, Error> {
        let elements = &self.elements;
        let down = self.on(
            &elements.root,
            "mousedown",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| {
                let mouse = inner.mouse(event);
                let outcome = inner.act(|view| view.mouse_down(&mouse));
                apply(event, outcome);
                // It fails only without memory, and then the button's end is not seen outside the terminal.
                inner.follow_drag().ok();
            },
        )?;
        let moved = self.on(
            &elements.root,
            "mousemove",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| {
                if inner.drag_listeners.borrow().is_empty() {
                    inner.move_mouse(event);
                }
            },
        )?;
        let up = self.on(
            &elements.root,
            "mouseup",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| {
                if inner.drag_listeners.borrow().is_empty() {
                    inner.lift_mouse(event);
                }
            },
        )?;
        let over = self.on(
            &elements.scrollable,
            "mouseover",
            Order::Usual,
            |inner, _: &web_sys::Event| inner.act(crate::view::View::mouse_enter),
        )?;
        let left = self.on(
            &elements.scrollable,
            "mouseleave",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| {
                inner.mouse(event);
                inner.act(crate::view::View::mouse_leave);
            },
        )?;
        let left_text = self.on(
            &elements.screen,
            "mouseleave",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| {
                inner.mouse(event);
                inner.act(crate::view::View::leave_text);
            },
        )?;
        let click = self.on(
            &self.document,
            "mousedown",
            Order::Usual,
            |inner, _: &web_sys::Event| inner.restart_blink(),
        )?;
        let wheel = self.on(
            &elements.root,
            "wheel",
            Order::Holding,
            |inner, event: &WheelEvent| inner.turn_wheel(event),
        )?;
        Ok(vec![down, moved, up, over, left, left_text, click, wheel])
    }

    /// Follows the mouse over the whole page until no button is held.
    fn follow_drag(&self) -> Result<(), Error> {
        let moved = self.on(
            &self.document,
            "mousemove",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| inner.move_mouse(event),
        )?;
        let up = self.on(
            &self.document,
            "mouseup",
            Order::Usual,
            |inner, event: &web_sys::MouseEvent| {
                inner.lift_mouse(event);
                if event.buttons() == 0 {
                    // The listeners stay until this one has run.
                    let _ended = inner.drag_listeners.take();
                }
            },
        )?;
        *self.drag_listeners.borrow_mut() = vec![moved, up];
        Ok(())
    }

    fn move_mouse(&self, event: &web_sys::MouseEvent) {
        let mouse = self.mouse(event);
        let is_on_text = is_inside(&self.elements.screen, event);
        let outcome = self.act(|view| view.mouse_move(&mouse, is_on_text));
        if !is_on_text && is_inside(&self.elements.root, event) {
            self.act(|view| view.mouse_move_beside(&mouse));
        }
        apply(event, outcome);
    }

    fn lift_mouse(&self, event: &web_sys::MouseEvent) {
        let mouse = self.mouse(event);
        let is_on_text = is_inside(&self.elements.screen, event);
        self.act(|view| view.mouse_up(&mouse, is_on_text));
    }

    fn turn_wheel(&self, event: &WheelEvent) {
        let scrolls = {
            let view = self.view.borrow();
            !view.content().mouse().0.wants_wheel() && view.content().buffer().has_scrollback()
        };
        // The history scrolls only with the mouse over the text or its scrollbar.
        if scrolls && !is_inside(&self.elements.scrollable, event) {
            return;
        }
        // The owner of the page took it.
        if scrolls && event.default_prevented() {
            return;
        }
        let notches = |name: &str| {
            Reflect::get(event, &name.into())
                .ok()
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0)
        };
        let wheel = Wheel {
            delta: event.delta_y(),
            unit: match event.delta_mode() {
                WheelEvent::DOM_DELTA_LINE => WheelUnit::Lines,
                WheelEvent::DOM_DELTA_PAGE => WheelUnit::Pages,
                _ => WheelUnit::Pixels,
            },
            notches: notches("wheelDeltaY"),
            sideways: notches("wheelDeltaX"),
        };
        let (x, y) = place(&self.elements.screen, event);
        let outcome = self.act(|view| view.wheel(&wheel, x, y, held_with_mouse(event)));
        apply(event, outcome);
    }

    fn bar_listeners(&self) -> Result<Vec<Listener>, Error> {
        let bar = &self.elements.bar;
        let down = self.on(
            bar,
            "pointerdown",
            Order::Usual,
            |inner, event: &PointerEvent| {
                let (x, y) = place(&inner.elements.bar, event);
                let outcome = inner.act(|view| view.press_bar(x, y, event.button()));
                inner.bar_buttons.set(event.buttons());
                if outcome.prevent {
                    // Moves outside the bar come here too. It fails only when the button is up already.
                    inner
                        .elements
                        .bar
                        .set_pointer_capture(event.pointer_id())
                        .ok();
                }
                apply(event, outcome);
            },
        )?;
        let moved = self.on(
            bar,
            "pointermove",
            Order::Usual,
            |inner, event: &PointerEvent| {
                if !inner.view.borrow().is_bar_dragged() {
                    return;
                }
                if event.buttons() != inner.bar_buttons.get() {
                    inner.act(crate::view::View::release_bar);
                    return;
                }
                let (x, y) = place(&inner.elements.bar, event);
                let outcome = inner.act(|view| view.drag_bar(x, y));
                apply(event, outcome);
            },
        )?;
        let up = self.on(
            bar,
            "pointerup",
            Order::Usual,
            |inner, _: &web_sys::Event| inner.act(crate::view::View::release_bar),
        )?;
        Ok(vec![down, moved, up])
    }

    /// The whole page's, because a finger anywhere stops a glide.
    fn touch_listeners(&self) -> Result<Vec<Listener>, Error> {
        let window = window_of(&self.document)?;
        let has_touch = Reflect::has(&window, &"ontouchstart".into()).unwrap_or(false);
        if !has_touch && window.navigator().max_touch_points() <= 0 {
            return Ok(Vec::new());
        }
        let start = self.on(
            &self.document,
            "touchstart",
            Order::Holding,
            |inner, event: &TouchEvent| {
                let touches = inner.touches(&event.target_touches());
                let is_on_text = is_inside(&inner.elements.screen, event);
                let outcome = inner.act(|view| view.touch_start(&touches, Date::now(), is_on_text));
                apply(event, outcome);
            },
        )?;
        let moved = self.on(
            &self.document,
            "touchmove",
            Order::Holding,
            |inner, event: &TouchEvent| {
                let touches = inner.touches(&event.changed_touches());
                let outcome = inner.act(|view| view.touch_move(&touches, Date::now()));
                apply(event, outcome);
            },
        )?;
        let end = self.on(
            &self.document,
            "touchend",
            Order::Usual,
            |inner, event: &TouchEvent| {
                let ids: Vec<i32> = inner
                    .touches(&event.changed_touches())
                    .iter()
                    .map(|touch| touch.id)
                    .collect();
                let outcome = inner.act(|view| view.touch_end(&ids, Date::now()));
                apply(event, outcome);
            },
        )?;
        Ok(vec![start, moved, end])
    }

    fn touches(&self, list: &TouchList) -> Vec<Touch> {
        let bounds = self.elements.screen.get_bounding_client_rect();
        (0..list.length())
            .filter_map(|index| list.item(index))
            .map(|touch| Touch {
                id: touch.identifier(),
                x: f64::from(touch.client_x()) - bounds.left(),
                y: f64::from(touch.client_y()) - bounds.top(),
            })
            .collect()
    }
}
