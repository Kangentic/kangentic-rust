use dioxus::prelude::*;
use kangentic_shared_domain::js;
use kangentic_ui_common::page::{focus, stop, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

/// The field that takes the place of a project's or a group's name. It opens with the whole name selected.
/// Enter or leaving it saves, unless the name is empty or the same.
#[component]
pub(super) fn RenameField(
    name: String,
    class: &'static str,
    onrename: EventHandler<String>,
    oncancel: EventHandler<()>,
) -> Element {
    let mut typed = use_signal(|| name.clone());
    let field = use_element_ref();
    use_effect_on(name.clone(), {
        let field = field.clone();
        move |name: &String| {
            if let Some(field) = field.get() {
                typed.set(name.clone());
                focus(&field);
                if let Some(field) = field.dyn_ref::<HtmlInputElement>() {
                    field.select();
                }
            }
        }
    });
    let submit = {
        let name = name.clone();
        use_callback(move |()| {
            let new_name = js::trim(&typed.peek()).to_owned();
            if new_name.is_empty() || new_name == name {
                oncancel.call(());
            } else {
                onrename.call(new_name);
            }
        })
    };
    rsx! {
        input {
            onmounted: move |event| field.keep(&event),
            value: "{typed}",
            oninput: move |event| typed.set(event.value()),
            onfocusout: move |_| submit.call(()),
            onclick: move |event| stop(&event),
            onkeydown: move |event| {
                stop(&event);
                match event.key() {
                    Key::Enter => submit.call(()),
                    Key::Escape => {
                        typed.set(name.clone());
                        oncancel.call(());
                    }
                    _ => {}
                }
            },
            class,
        }
    }
}
