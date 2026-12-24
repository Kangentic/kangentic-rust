//! The app's own part of dragging: its texts, and which cards the keyboard may pick up.

use dioxus::core::Runtime;
use dioxus::prelude::*;
use kangentic_ui_helpers_board::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text, drag_started_text,
    sortable_role_description,
};
use kangentic_ui_helpers_text::intent_keyboard_sensor::{
    FocusOrigin, FocusOriginEvent, moves_focus_by_default, next_focus_origin,
};
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over};
use wasm_bindgen::prelude::*;
use web_sys::{Element, KeyboardEvent};

/// Whether Tab or an arrow gave the focused element the keyboard. `intent-keyboard-sensor.ts` says why a press
/// of the mouse must not count.
static FOCUS: GlobalSignal<FocusOrigin<Element>> = Signal::global(FocusOrigin::default);

pub struct Help;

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
        FOCUS.peek().keyboard_focused.as_ref() == Some(element)
    }
}

fn hear(event: FocusOriginEvent<Element>) {
    let origin = std::mem::take(&mut *FOCUS.write());
    *FOCUS.write() = next_focus_origin(origin, event);
}

/// Hears where the keyboard goes for as long as the page is there.
pub fn watch_focus() {
    let Some(document) = super::drag::document() else {
        return;
    };
    let runtime = Runtime::current();
    let listen = |name: &str, act: fn(&web_sys::Event)| {
        let runtime = runtime.clone();
        let heard = Closure::<dyn FnMut(web_sys::Event)>::new(move |event| {
            runtime.in_scope(ScopeId::ROOT, || act(&event));
        });
        let hearing = heard.as_ref().unchecked_ref();
        // Before the card's own handler, which asks for the answer.
        let _ = document.add_event_listener_with_callback_and_bool(name, hearing, true);
        heard.forget();
    };
    listen("keydown", |event| {
        let Some(key) = event.dyn_ref::<KeyboardEvent>().map(KeyboardEvent::key) else {
            return;
        };
        let moves = moves_focus_by_default(&key);
        hear(FocusOriginEvent::KeyDown { key });
        if moves {
            // The browser moves the focus after every listener has run.
            let runtime = Runtime::current();
            super::drag::after(0, move || {
                runtime.in_scope(ScopeId::ROOT, || hear(FocusOriginEvent::PendingExpired));
            });
        }
    });
    listen("focusin", |event| {
        let target = event.target().and_then(|target| target.dyn_into().ok());
        hear(FocusOriginEvent::FocusIn { target });
    });
    listen("pointerdown", |_| hear(FocusOriginEvent::PointerDown));
}
