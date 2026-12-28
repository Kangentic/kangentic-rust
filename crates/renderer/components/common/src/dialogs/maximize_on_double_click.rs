use dioxus::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Element as WebElement;

use crate::page::{self, WebEvent, use_element_ref};

/// Two clicks this close together are a double click.
const DOUBLE_CLICK_WINDOW_MS: f64 = 400.0;

const INTERACTIVE_SELECTOR: &str =
    "button, a, input, textarea, select, [role=\"button\"], [contenteditable=\"true\"]";

/// A dialog's header, which maximizes the dialog on a double click. It counts the clicks itself, because
/// the first one can put another element under the pointer. Then the browser sends no double click.
#[component]
pub fn MaximizeOnDoubleClick(
    ontoggle: Option<EventHandler<()>>,
    #[props(into, default)] class: String,
    children: Element,
) -> Element {
    let header = use_element_ref();
    let kept = header.clone();
    let mut last_click = use_signal(|| None::<f64>);
    let click = move |event: MouseEvent| {
        let (Some(ontoggle), Some(event)) = (ontoggle, event.web()) else {
            return;
        };
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<WebElement>().ok());
        let interactive =
            target.and_then(|target| target.closest(INTERACTIVE_SELECTOR).ok().flatten());
        if interactive.is_some_and(|interactive| header.contains(Some(&interactive))) {
            last_click.set(None);
            return;
        }
        let now = event.time_stamp();
        let previous = *last_click.peek();
        if previous.is_some_and(|previous| now - previous <= DOUBLE_CLICK_WINDOW_MS) {
            last_click.set(None);
            ontoggle.call(());
        } else {
            last_click.set(Some(now));
        }
    };
    let select = if ontoggle.is_some() {
        "select-none "
    } else {
        ""
    };
    rsx! {
        div {
            class: "{select}{class}",
            onmounted: move |event| kept.set(page::mounted(&event)),
            onclick: click,
            {children}
        }
    }
}
