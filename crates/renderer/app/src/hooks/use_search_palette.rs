//! Quick find: whether it is open, and the shortcuts that open and close it.

use std::rc::Rc;

use dioxus::prelude::{Callback, use_callback};
use kangentic_artifact_viewer::bridge::messages::analytics::TrackFeatureUsed;
use kangentic_ui_hooks::input::InputEvent;
use kangentic_ui_hooks::reactive::use_live;
use kangentic_ui_hooks::use_keybinding::{KeybindingOptions, use_keybinding};
use wasm_bindgen::JsCast;

use crate::frame::{Frame, use_frame};

#[derive(Clone, PartialEq)]
pub struct SearchPalette {
    pub is_open: bool,
    pub open: Callback<()>,
    pub close: Callback<()>,
}

fn open_palette(frame: &Frame) {
    frame
        .memory
        .search_palette_is_open
        .set(|is_open| is_open.0 = true);
    drop(frame.ask(TrackFeatureUsed {
        feature: "quick_find".to_owned(),
    }));
}

fn close_palette(frame: &Frame) {
    frame
        .memory
        .search_palette_is_open
        .set(|is_open| is_open.0 = false);
}

fn toggle_palette(frame: &Frame) {
    if frame.memory.search_palette_is_open.get().0 {
        close_palette(frame);
    } else {
        open_palette(frame);
    }
}

/// Whether the person types where the key was pressed.
fn is_editable_target(event: &dyn InputEvent) -> bool {
    let target = event.page_event().and_then(web_sys::Event::target);
    let element = target.and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok());
    element.is_some_and(|element| {
        element.is_content_editable()
            || matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
    })
}

/// `on_plain_find_key` is asked first when the plain find shortcut is pressed, and says whether it took the key.
#[must_use]
pub fn use_search_palette(on_plain_find_key: Option<Rc<dyn Fn() -> bool>>) -> SearchPalette {
    let frame = use_frame();
    let is_open = use_live(&frame.memory.search_palette_is_open);
    let (opens, closes) = (frame.clone(), frame.clone());
    let open = use_callback(move |()| open_palette(&opens));
    let close = use_callback(move |()| close_palette(&closes));
    let toggles = frame.clone();
    use_keybinding(
        "search.togglePalette",
        move |_| {
            // The settings cover it. When it is open below them, the key shows it.
            if toggles.host.leave_settings() && toggles.memory.search_palette_is_open.get().0 {
                return;
            }
            toggle_palette(&toggles);
        },
        KeybindingOptions::default(),
    );
    use_keybinding(
        "search.plainFind",
        move |_| {
            if !on_plain_find_key.as_ref().is_some_and(|takes| takes()) {
                toggle_palette(&frame);
            }
        },
        KeybindingOptions {
            when: Some(Rc::new(|event| !is_editable_target(event))),
            ..KeybindingOptions::default()
        },
    );
    SearchPalette {
        is_open,
        open,
        close,
    }
}
