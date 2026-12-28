//! The field a terminal is renamed in.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::command_terminal::COMMAND_TERMINAL_NAME_MAX_LENGTH;
use kangentic_ui_common::page::{self, stop, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

#[component]
pub fn CommandTerminalNameField(
    initial_name: String,
    placeholder: String,
    /// The typed name, and whether Enter ended it.
    oncommit: EventHandler<(String, bool)>,
    oncancel: EventHandler<()>,
    class: &'static str,
    test_id: Option<&'static str>,
) -> Element {
    let mut value = use_signal(|| initial_name);
    let input = use_element_ref();
    // Enter takes the field away, and that blurs it.
    let is_done = use_hook(|| Rc::new(Cell::new(false)));
    use_effect_on((), {
        let input = input.clone();
        move |()| {
            if let Some(input) = input.get() {
                page::focus(&input);
                if let Some(input) = input.dyn_ref::<HtmlInputElement>() {
                    input.select();
                }
            }
        }
    });
    // Not a callback: saving on Enter can move the focus, and then the field blurs while Enter still saves. A
    // callback cannot be called again before it is over.
    let commit: Rc<dyn Fn(bool)> = Rc::new({
        let is_done = Rc::clone(&is_done);
        move |by_key| {
            if !is_done.replace(true) {
                let name = value.peek().clone();
                oncommit.call((name, by_key));
            }
        }
    });
    rsx! {
        input {
            onmounted: move |event| input.keep(&event),
            value: value(),
            maxlength: COMMAND_TERMINAL_NAME_MAX_LENGTH as i64,
            placeholder,
            "aria-label": t!("Terminal name"),
            spellcheck: "false",
            oninput: move |event| value.set(event.value()),
            onfocusout: {
                let commit = Rc::clone(&commit);
                move |_| commit(false)
            },
            onpointerdown: move |event| stop(&event),
            onclick: move |event| stop(&event),
            onkeydown: move |event| {
                stop(&event);
                if event.is_composing() {
                    return;
                }
                match event.key() {
                    Key::Enter => {
                        event.prevent_default();
                        commit(true);
                    }
                    Key::Escape => {
                        event.prevent_default();
                        if !is_done.replace(true) {
                            oncancel.call(());
                        }
                    }
                    _ => {}
                }
            },
            class: "-mx-0.5 min-w-0 flex-1 border-b border-accent bg-transparent px-0.5 text-fg outline-none select-text {class}",
            "data-testid": test_id,
        }
    }
}
