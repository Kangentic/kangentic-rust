use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::viewer_protocol::{
    ViewerInsets, ViewerMarkPlace, ViewerMarkPlaces,
};
use kangentic_shared_types::Number;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;

use super::mark_note_place::{PlaceBox, place_note_field};
use crate::app::use_artifacts_app;
use crate::artifacts::view::floating_pill_classes::FLOAT_SURFACE_CLASS;
use crate::artifacts::view::overview::overview_layout::OverviewSize;

fn size_of(element: &web_sys::HtmlElement) -> OverviewSize {
    OverviewSize {
        width: f64::from(element.offset_width()),
        height: f64::from(element.offset_height()),
    }
}

/// The field for the note of one mark, beside that mark.
#[component]
pub fn MarkNoteField(
    number: Number,
    /// The mark is not a note yet.
    pending: bool,
    places: ViewerMarkPlaces,
    text: String,
    ontext: EventHandler<String>,
    /// The canvas moves, and the field stays out of sight until it stops.
    moving: bool,
    /// What floats over the canvas at its top and its bottom.
    clear: ViewerInsets,
    /// Another number puts the keyboard in the field. 0 does not.
    focus_key: u32,
    onsubmit: EventHandler<()>,
    onsendall: EventHandler<()>,
    oncancel: EventHandler<()>,
) -> Element {
    let app = use_artifacts_app();
    let root = use_element_ref();
    let area = use_element_ref();
    let is_place = |mark: &ViewerMarkPlace| mark.number == number && mark.pending == pending;
    let place = places.marks.iter().position(is_place);
    let placed = place.is_some();
    // Once drawn it stays, so what is typed keeps its caret while the mark is out of the page.
    let mut drawn = use_hook(|| CopyValue::new(false));
    if placed && !drawn() {
        drawn.set(true);
    }
    let mut focused_key = use_hook(|| CopyValue::new(0));
    use_effect_on((focus_key, placed), {
        let area = area.clone();
        move |(focus_key, placed)| {
            if *placed && *focus_key != 0 && focused_key() != *focus_key {
                focused_key.set(*focus_key);
                if let Some(area) = area.get() {
                    page::focus(&area);
                }
            }
            None::<()>
        }
    });
    // All that a new place can come from.
    let of = (place, places, text.clone(), clear, moving);
    use_effect_on(of, {
        let (root, area) = (root.clone(), area.clone());
        move |(place, places, _, clear, _)| {
            let root = root.get()?.dyn_into::<web_sys::HtmlElement>().ok()?;
            let area = area
                .get()?
                .dyn_into::<web_sys::HtmlTextAreaElement>()
                .ok()?;
            let host = root.offset_parent()?;
            let place = (*place)?;
            app.elsewhere.fit_textarea(&area);
            let view = OverviewSize {
                width: f64::from(host.client_width()),
                height: f64::from(host.client_height()),
            };
            let width = places.width.get();
            let scale = if width > 0.0 { view.width / width } else { 1.0 };
            let scaled = |mark: &ViewerMarkPlace| PlaceBox {
                x: mark.x.get() * scale,
                y: mark.y.get() * scale,
                width: mark.width.get() * scale,
                height: mark.height.get() * scale,
            };
            let others = places.marks.iter().enumerate();
            let others: Vec<PlaceBox> = others
                .filter(|(at, _)| *at != place)
                .map(|(_, mark)| scaled(mark))
                .collect();
            let spot = place_note_field(
                &scaled(&places.marks[place]),
                size_of(&root),
                view,
                *clear,
                &others,
            );
            let style = root.style();
            // Neither can fail: both are known properties.
            let _ = style.set_property("left", &format!("{}px", spot.x));
            let _ = style.set_property("top", &format!("{}px", spot.y));
            None::<()>
        }
    });
    if !drawn() {
        return VNode::empty();
    }
    let hidden = if moving || !placed {
        "pointer-events-none opacity-0"
    } else {
        ""
    };
    rsx! {
        div {
            onmounted: move |event| root.keep(&event),
            class: "absolute z-10 flex w-[280px] max-w-[calc(100%-16px)] items-end gap-2 rounded-lg border border-transparent {FLOAT_SURFACE_CLASS} px-2.5 py-1.5 {hidden}",
            "data-testid": "artifact-mark-note",
            span {
                class: "mb-[3px] flex h-[18px] w-[18px] flex-shrink-0 items-center justify-center rounded-full bg-accent-emphasis text-[11px] font-bold text-accent-on",
                "aria-hidden": "true",
                "{number}"
            }
            textarea {
                onmounted: move |event| area.keep_text_area(&event),
                rows: "1",
                value: text,
                oninput: move |event| ontext.call(event.value()),
                onkeydown: move |event: KeyboardEvent| {
                    if event.is_composing() {
                        return;
                    }
                    let modifiers = event.modifiers();
                    if event.key() == Key::Enter && !modifiers.shift() {
                        event.prevent_default();
                        if event.is_auto_repeating() {
                            return;
                        }
                        if modifiers.ctrl() || modifiers.meta() {
                            onsendall.call(());
                        } else {
                            onsubmit.call(());
                        }
                    } else if event.key() == Key::Escape {
                        event.prevent_default();
                        page::stop(&event);
                        oncancel.call(());
                    }
                },
                placeholder: t!("What should change here?"),
                "aria-label": t!("Note {number}", number = number.to_string()),
                class: "max-h-[120px] min-w-0 flex-1 resize-none bg-transparent py-[2px] text-xs leading-5 text-fg outline-none placeholder:text-fg-faint",
                "data-testid": "artifact-mark-note-input",
            }
        }
    }
}
