//! Whether the keyboard moved the focus to where it is, for the drags: `KeyboardIntent` on the page's events.
//! `ui-kit`'s drag ends a drag by itself, so only the way the focus came is asked of it.

use std::rc::Rc;

use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_utils_text::input::intent_keyboard_sensor::{
    FocusTarget, KeyboardActivation, KeyboardIntent,
};
use kangentic_ui_utils_text::registration::Registration;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, KeyboardEvent};

#[derive(Clone, PartialEq)]
struct PageElement(Element);

impl FocusTarget for PageElement {
    fn contains(&self, other: &Self) -> bool {
        self.0.contains(Some(&other.0))
    }

    fn is_body(&self) -> bool {
        self.0.tag_name() == "BODY"
    }
}

fn target(event: &Event) -> Option<PageElement> {
    event.target()?.dyn_into().ok().map(PageElement)
}

/// Follows the page for as long as it is kept.
pub struct FocusWay {
    intent: Rc<KeyboardIntent<PageElement>>,
    _connected: Registration,
    _listeners: Vec<Listener>,
}

impl FocusWay {
    pub fn follow() -> Self {
        let intent = KeyboardIntent::new(Rc::new(PageTimers::default()));
        let connected = intent.connect();
        let mut listeners = Vec::new();
        if let Some(document) = page::document() {
            let keys = Rc::clone(&intent);
            listeners.push(Listener::capture(&document, "keydown", move |event| {
                if let Some(key) = event.dyn_ref::<KeyboardEvent>() {
                    let _no_drag_to_end =
                        keys.key_down(&key.key(), &key.code(), target(&event).as_ref());
                }
            }));
            let focus = Rc::clone(&intent);
            listeners.push(Listener::capture(&document, "focusin", move |event| {
                focus.focus_in(target(&event));
            }));
            let presses = Rc::clone(&intent);
            listeners.push(Listener::capture(&document, "pointerdown", move |_| {
                presses.pointer_down();
            }));
        }
        Self {
            intent,
            _connected: connected,
            _listeners: listeners,
        }
    }

    pub fn was_by_keyboard(&self, element: &Element) -> bool {
        let element = PageElement(element.clone());
        self.intent.activation(&element, Some(&element), "") == KeyboardActivation::AskLibrary
    }
}
