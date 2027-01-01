//! An attached picture over the whole page: `ImagePreviewOverlay.tsx`, as the desktop app has it after 0.74.0.

use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

use crate::backdrop_press::use_backdrop_press;

/// A click anywhere but on the picture closes it. One on a toast does not.
#[component]
pub fn ImagePreviewOverlay(url: String, filename: String, onclose: EventHandler<()>) -> Element {
    let press = use_backdrop_press(move || onclose.call(()));
    rsx! {
        div {
            onmounted: move |event| press.backdrop.keep(&event),
            class: "fixed inset-0 bg-black/80 flex flex-col items-center justify-center z-[60] overlay-backdrop-in",
            "data-testid": "attachment-preview-overlay",
            onmousedown: press.onmousedown,
            onmouseup: press.onmouseup,
            button {
                r#type: "button",
                class: "absolute top-4 right-4 p-2 text-fg-muted hover:text-fg-secondary transition-colors",
                onclick: move |_| onclose.call(()),
                Icon { icon: X, size: 24.0 }
            }
            img {
                src: url,
                alt: filename.clone(),
                class: "max-w-[90vw] max-h-[85vh] object-contain",
            }
            // It lets a click through, so one on the name lands on the backdrop and closes too.
            p { class: "pointer-events-none mt-2 text-sm text-fg-muted", {filename.clone()} }
        }
    }
}
