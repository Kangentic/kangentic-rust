//! What the drags of the page need of the keyboard: whether it moved the focus to where it is, which is
//! `KeyboardIntent` on the page's events, and what a screen reader says of a drag. `ui-kit`'s drag ends a drag by
//! itself, so only the way the focus came is asked of the intent.

use std::rc::Rc;

use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over};
use kangentic_ui_utils_board::input::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text,
    drag_started_text, sortable_role_description,
};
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

    fn was_by_keyboard(&self, element: &Element) -> bool {
        let element = PageElement(element.clone());
        self.intent.activation(&element, Some(&element), "") == KeyboardActivation::AskLibrary
    }
}

pub struct Help(pub FocusWay);

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, element: &Element) -> bool {
        self.0.was_by_keyboard(element)
    }
}
