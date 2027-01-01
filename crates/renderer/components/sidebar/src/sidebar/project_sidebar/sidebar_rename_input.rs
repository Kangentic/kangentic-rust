use dioxus::prelude::*;
use kangentic_shared_domain::js;
use kangentic_ui_common::page::{focus, stop, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

/// The field that a name turns into when it is renamed in place. It opens with the whole name selected. Enter or
/// leaving it saves, unless the name is empty or the same.
#[component]
pub fn SidebarRenameInput(
    name: String,
    /// The row's own text style, so that the name does not move as it turns into a field.
    text_class: &'static str,
    onrename: EventHandler<String>,
    oncancel: EventHandler<()>,
) -> Element {
    let mut typed = use_signal(|| name.clone());
    let field = use_element_ref();
    use_effect_on((), {
        let field = field.clone();
        move |(): &()| {
            if let Some(field) = field.get() {
                focus(&field);
                if let Some(field) = field.dyn_ref::<HtmlInputElement>() {
                    field.select();
                }
            }
        }
    });
    let submit = use_callback(move |()| {
        let new_name = js::trim(&typed.peek()).to_owned();
        if new_name.is_empty() || new_name == name {
            oncancel.call(());
        } else {
            onrename.call(new_name);
        }
    });
    rsx! {
        input {
            onmounted: move |event| field.keep(&event),
            value: "{typed}",
            oninput: move |event| typed.set(event.value()),
            onfocusout: move |_| submit.call(()),
            onclick: move |event| stop(&event),
            onpointerdown: move |event| stop(&event),
            onkeydown: move |event| {
                stop(&event);
                // The key that ends the writing of a word with an input method is that word's.
                if event.is_composing() {
                    return;
                }
                match event.key() {
                    Key::Enter => submit.call(()),
                    Key::Escape => oncancel.call(()),
                    _ => {}
                }
            },
            class: "flex-1 min-w-0 bg-transparent border-b border-accent text-fg outline-none px-0.5 {text_class}",
        }
    }
}
