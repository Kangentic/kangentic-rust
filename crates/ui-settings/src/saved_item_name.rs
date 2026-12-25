//! The field with the name of a saved item, which `ShortcutsTab.tsx` and `BoardPromptsTab.tsx` each write out.

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_stats_accounts::settings::shared::INPUT_CLASS;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;

#[component]
pub(crate) fn SavedItemName(
    label: String,
    value: String,
    /// A new item: the field has the keyboard from the start.
    is_new: bool,
    test_id: &'static str,
    onedit: EventHandler<String>,
    onleave: EventHandler<()>,
) -> Element {
    let field = use_element_ref();
    use_effect_on(is_new, {
        let field = field.clone();
        move |is_new| {
            if let Some(field) = field.get().filter(|_| *is_new) {
                page::focus(&field);
            }
        }
    });
    let entered = field.clone();
    rsx! {
        label { class: "block min-w-0 flex-1 text-xs text-fg-muted",
            {label}
            input {
                onmounted: move |event| field.keep(&event),
                r#type: "text",
                value,
                oninput: move |event| onedit.call(event.value()),
                onblur: move |_| onleave.call(()),
                onkeydown: move |event| {
                    let element = entered.get().filter(|_| event.key() == Key::Enter);
                    if let Some(element) = element.and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok()) {
                        // Fails only for an element that is not in a page.
                        let _ = element.blur();
                    }
                },
                class: "{INPUT_CLASS} mt-1",
                "data-testid": test_id,
            }
        }
    }
}
